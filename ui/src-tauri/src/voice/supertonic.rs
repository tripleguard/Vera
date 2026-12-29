use ort::{
    session::Session,
    value::{DynValue, Tensor},
};
use rand::Rng;
use serde::Deserialize;
use std::{ffi::CStr, fs::File, io::Read, path::Path};
use unicode_normalization::UnicodeNormalization;

const CHUNK_CHARS: usize = 240;
const MAX_SPOKEN_CHARS: usize = 3000;
const MAX_CHUNK_SECONDS: f32 = 40.0;

#[derive(Deserialize)]
struct ModelConfig {
    ae: AudioConfig,
    ttl: LatentConfig,
}

#[derive(Deserialize)]
struct AudioConfig {
    sample_rate: u32,
    base_chunk_size: usize,
}

#[derive(Deserialize)]
struct LatentConfig {
    chunk_compress_factor: usize,
    latent_dim: usize,
}

#[derive(Deserialize)]
struct VoiceStyle {
    style_ttl: StyleTensor,
    style_dp: StyleTensor,
}

#[derive(Deserialize)]
struct StyleTensor {
    dims: [usize; 3],
    data: Vec<Vec<Vec<f32>>>,
}

impl StyleTensor {
    fn into_tensor(self, shape: [usize; 3]) -> Result<Tensor<f32>, String> {
        if self.dims != shape
            || self.data.len() != shape[0]
            || self.data.iter().any(|rows| {
                rows.len() != shape[1]
                    || rows
                        .iter()
                        .any(|row| row.len() != shape[2] || row.iter().any(|x| !x.is_finite()))
            })
        {
            return Err("Повреждён стиль голоса Supertonic.".into());
        }
        let data: Vec<_> = self.data.into_iter().flatten().flatten().collect();
        Tensor::from_array((shape, data)).map_err(crate::err)
    }
}

fn open_session(file: &Path, threads: usize) -> Result<Session, String> {
    Session::builder()
        .map_err(crate::err)?
        .with_intra_threads(threads)
        .map_err(crate::err)?
        .with_intra_op_spinning(false)
        .map_err(crate::err)?
        .with_memory_pattern(false)
        .map_err(crate::err)?
        .commit_from_file(file)
        .map_err(crate::err)
}

pub(super) struct Engine {
    duration: Session,
    encoder: Session,
    estimator: Session,
    vocoder: Option<Session>,
    vocoder_path: std::path::PathBuf,
    threads: usize,
    style_ttl: Tensor<f32>,
    style_dp: Tensor<f32>,
    index: Vec<i64>,
    chunk_size: usize,
    channels: usize,
    pub rate: u32,
}

pub(super) fn init_runtime(library: &Path) -> Result<(), String> {
    let runtime_error =
        |detail: &str| format!("Не удалось загрузить ONNX Runtime для Supertonic. {detail}");
    // ort can reenter its own loader while constructing an error before the API is initialized.
    let dll = super::library::Library::open(library).map_err(|error| runtime_error(&error))?;
    let get_base = unsafe {
        dll.symbol::<unsafe extern "C" fn() -> *const ort::sys::OrtApiBase>(c"OrtGetApiBase")
    }
    .map_err(|error| runtime_error(&error))?;
    let api = unsafe { get_base().as_ref() }
        .ok_or_else(|| runtime_error("OrtGetApiBase вернул пустой указатель."))?;
    let version = unsafe { (api.GetVersionString)() };
    let version =
        (!version.is_null()).then(|| unsafe { CStr::from_ptr(version) }.to_string_lossy());
    let minor = version
        .as_deref()
        .and_then(|version| version.split('.').nth(1))
        .and_then(|minor| minor.parse::<u32>().ok());
    if minor.is_none_or(|minor| minor < ort::MINOR_VERSION)
        || unsafe { (api.GetApi)(ort::MINOR_VERSION) }.is_null()
    {
        return Err(runtime_error(&format!(
            "Требуется API {}, установлена версия {}.",
            ort::MINOR_VERSION,
            version.as_deref().unwrap_or("неизвестна")
        )));
    }
    ort::init_from(library)
        .map_err(|error| runtime_error(&error.to_string()))?
        .with_name("Vera Supertonic")
        .commit();
    Ok(())
}

impl Engine {
    pub fn open(root: &Path, style_name: &str, threads: usize) -> Result<Self, String> {
        let onnx = root.join("onnx");
        let config: ModelConfig = read_json(&onnx.join("tts.json"), 256 * 1024)?;
        let index: Vec<i64> = read_json(&onnx.join("unicode_indexer.json"), 4 * 1024 * 1024)?;
        let chunk_size = config
            .ae
            .base_chunk_size
            .saturating_mul(config.ttl.chunk_compress_factor);
        let channels = config
            .ttl
            .latent_dim
            .saturating_mul(config.ttl.chunk_compress_factor);
        let rate = config.ae.sample_rate;
        if !(8000..=96000).contains(&rate)
            || !(512..=8192).contains(&chunk_size)
            || !(1..=512).contains(&channels)
            || index.len() < 128
        {
            return Err("Некорректная конфигурация модели Supertonic.".into());
        }
        let name = match style_name.to_ascii_uppercase().as_str() {
            name @ ("F1" | "F2" | "F3" | "F4" | "F5") => name.to_owned(),
            _ => "F2".into(),
        };
        let styles = root.join("voice_styles");
        let style: VoiceStyle = read_json(&styles.join(format!("{name}.json")), 2 * 1024 * 1024)
            .or_else(|_| read_json(&styles.join("F2.json"), 2 * 1024 * 1024))?;
        let session = |name| open_session(&onnx.join(name), threads);
        let vocoder_path = onnx.join("vocoder.onnx");
        if !vocoder_path.is_file() {
            return Err("Missing Supertonic vocoder".into());
        }
        let smaller = || -> Result<_, String> {
            Ok((
                session("duration_predictor.onnx")?,
                session("text_encoder.onnx")?,
            ))
        };
        let (estimator, (duration, encoder)) = if threads >= 4 {
            std::thread::scope(|scope| -> Result<_, String> {
                let other = scope.spawn(smaller);
                let estimator = session("vector_estimator.onnx")?;
                Ok((
                    estimator,
                    other.join().map_err(|_| "Supertonic load failed")??,
                ))
            })?
        } else {
            (session("vector_estimator.onnx")?, smaller()?)
        };
        Ok(Self {
            duration,
            encoder,
            estimator,
            vocoder: None,
            vocoder_path,
            threads,
            style_ttl: style.style_ttl.into_tensor([1, 50, 256])?,
            style_dp: style.style_dp.into_tensor([1, 8, 16])?,
            index,
            chunk_size,
            channels,
            rate,
        })
    }

    #[cfg(any(test, feature = "desktop-smoke"))]
    pub fn synthesize(&mut self, text: &str, speed: f32, steps: usize, language: vera_core::Language) -> Result<Vec<f32>, String> {
        self.run(
            text,
            speed,
            steps,
            language,
            &ort::session::RunOptions::new().map_err(crate::err)?,
        )
    }

    pub fn run(
        &mut self,
        text: &str,
        speed: f32,
        steps: usize,
        fallback_language: vera_core::Language,
        options: &ort::session::RunOptions,
    ) -> Result<Vec<f32>, String> {
        // Load once per utterance, overlapping the first chunk's encoder and denoising.
        let (latent, frames) = if self.vocoder.is_none() {
            let path = self.vocoder_path.clone();
            let threads = self.threads;
            std::thread::scope(|scope| -> Result<_, String> {
                let loading = scope.spawn(move || open_session(&path, threads));
                let result = self.encode(text, speed, steps, fallback_language, options);
                self.vocoder = Some(loading.join().map_err(|_| "Supertonic load failed")??);
                result
            })?
        } else {
            self.encode(text, speed, steps, fallback_language, options)?
        };
        let output = first(self.vocoder.as_mut().ok_or("Missing vocoder")?
            .run_with_options(ort::inputs! {"latent" => latent}, options))?;
        let (_, samples) = output.try_extract_tensor::<f32>().map_err(crate::err)?;
        if samples.is_empty()
            || samples.len() > self.rate as usize * (MAX_CHUNK_SECONDS as usize + 1)
        {
            return Err("Supertonic вернул некорректный звуковой блок.".into());
        }
        Ok(samples[..samples.len().min(frames)].to_vec())
    }

    pub(super) fn release_vocoder(&mut self) {
        self.vocoder = None;
    }

    fn encode(
        &mut self,
        text: &str,
        speed: f32,
        steps: usize,
        fallback_language: vera_core::Language,
        options: &ort::session::RunOptions,
    ) -> Result<(DynValue, usize), String> {
        let mut text = text.to_owned();
        if !text.ends_with(['.', '!', '?', ';', ':', ',', '\'', '"', ')', '…', '»']) {
            text.push('.');
        }
        let tag = speech_language(&text, fallback_language).as_str();
        let ids: Vec<_> = format!("<{tag}>{text}</{tag}>")
            .nfkd()
            .filter_map(|ch| {
                self.index
                    .get(ch as usize)
                    .copied()
                    .filter(|value| *value >= 0)
            })
            .collect();
        let length = ids.len();
        let ids = Tensor::from_array(([1, length], ids)).map_err(crate::err)?;
        let text_mask =
            Tensor::from_array(([1, 1, length], vec![1.0_f32; length])).map_err(crate::err)?;
        let duration = first(self.duration.run_with_options(
            ort::inputs! {
                "text_ids" => &ids, "style_dp" => &self.style_dp, "text_mask" => &text_mask,
            },
            options,
        ))?;
        let duration = duration
            .try_extract_tensor::<f32>()
            .map_err(crate::err)?
            .1
            .first()
            .copied()
            .ok_or("Supertonic не вернул длительность.")?
            / speed;
        if !duration.is_finite() || !(0.02..=MAX_CHUNK_SECONDS).contains(&duration) {
            return Err("Supertonic вернул неподдерживаемую длительность фразы.".into());
        }
        let embedding = first(self.encoder.run_with_options(
            ort::inputs! {
                "text_ids" => &ids, "style_ttl" => &self.style_ttl, "text_mask" => &text_mask,
            },
            options,
        ))?;
        let frames = (duration * self.rate as f32) as usize;
        let latent_length = frames.div_ceil(self.chunk_size);
        let latent_mask = Tensor::from_array(([1, 1, latent_length], vec![1.0_f32; latent_length]))
            .map_err(crate::err)?;
        let mut rng = rand::rng();
        let shape = [1, self.channels, latent_length];
        let count = self.channels * latent_length;
        let mut noise = Vec::with_capacity(count);
        while noise.len() < count {
            let radius = (-2.0 * (1.0 - rng.random::<f32>()).ln()).sqrt();
            let angle = std::f32::consts::TAU * rng.random::<f32>();
            let (sin, cos) = angle.sin_cos();
            noise.push(radius * cos);
            if noise.len() < count {
                noise.push(radius * sin);
            }
        }
        let mut latent = Tensor::from_array((shape, noise))
            .map_err(crate::err)?
            .into_dyn();
        let total = Tensor::from_array(([1], vec![steps as f32])).map_err(crate::err)?;
        for step in 0..steps {
            let current = Tensor::from_array(([1], vec![step as f32])).map_err(crate::err)?;
            latent = first(self.estimator.run_with_options(ort::inputs! {
                "noisy_latent" => &latent, "text_emb" => &embedding, "style_ttl" => &self.style_ttl,
                "text_mask" => &text_mask, "latent_mask" => &latent_mask,
                "current_step" => current, "total_step" => &total,
            }, options))?;
        }
        Ok((latent, frames))
    }
}

fn first(outputs: ort::Result<ort::session::SessionOutputs<'_>>) -> Result<DynValue, String> {
    outputs
        .map_err(crate::err)?
        .into_iter()
        .next()
        .map(|(_, value)| value)
        .ok_or_else(|| "Supertonic не вернул результат модели.".into())
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path, limit: u64) -> Result<T, String> {
    let file = File::open(path).map_err(|error| {
        format!(
            "Не удалось открыть «{}» в Supertonic ({error}).",
            path.file_name().unwrap_or_default().to_string_lossy()
        )
    })?;
    let mut buffer = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut buffer)
        .map_err(crate::err)?;
    if buffer.len() as u64 > limit {
        return Err("Файл настроек Supertonic превышает допустимый размер.".into());
    }
    serde_json::from_slice(&buffer).map_err(crate::err)
}

// Decide once per spoken fragment. A short Latin product name does not override Russian prose.
fn speech_language(text: &str, fallback: vera_core::Language) -> vera_core::Language {
    let (mut ru, mut en) = (0, 0);
    for word in text.split(|c: char| !c.is_alphabetic()) {
        if word.chars().any(|c| matches!(c, 'А'..='я' | 'ё' | 'Ё')) { ru += 1 }
        else if !word.is_empty() && word.chars().all(|c| c.is_ascii_alphabetic()) { en += 1 }
    }
    match ru.cmp(&en) { std::cmp::Ordering::Greater => vera_core::Language::Ru, std::cmp::Ordering::Less => vera_core::Language::En, _ => fallback }
}

#[cfg(test)]
fn chunks(text: &str) -> Vec<String> { chunks_with_language(text, vera_core::Language::Ru) }

pub(super) fn chunks_with_language(text: &str, fallback: vera_core::Language) -> Vec<String> {
    let language = speech_language(text, fallback);
    let mut buffer = String::new();
    let mut chars = 0;
    for outside_code in text.split("```").step_by(2) {
        for line in outside_code.lines() {
            let line = line
                .trim()
                .trim_start_matches(['#', '>', ' ', '-', '*', '+']);
            let label = line.to_lowercase();
            if ["источник:", "источники:", "source:", "sources:"].iter().any(|prefix| label.starts_with(prefix)) {
                continue;
            }
            for word in line.split_whitespace() {
                if word.starts_with("https://")
                    || word.starts_with("http://")
                    || word.starts_with("](http")
                {
                    continue;
                }
                let word = word.split("](http").next().unwrap_or(word);
                for ch in word.chars().chain([' ']) {
                    if chars == MAX_SPOKEN_CHARS {
                        break;
                    }
                    match ch {
                        '*'
                        | '`'
                        | '_'
                        | '~'
                        | '#'
                        | '['
                        | ']'
                        | '©'
                        | '\\'
                        | '\u{2600}'..='\u{27ff}'
                        | '\u{1f1e6}'..='\u{1faff}'
                        | '\u{200d}'
                        | '\u{fe0f}' => continue,
                        '–' | '—' | '‑' => buffer.push('-'),
                        '«' | '»' | '“' | '”' => buffer.push('"'),
                        '‘' | '’' => buffer.push('\''),
                        '@' => buffer.push_str(language.pick(" собака ", " at ")),
                        _ => buffer.push(ch),
                    }
                    chars += 1;
                }
                if chars == MAX_SPOKEN_CHARS {
                    break;
                }
            }
            if chars == MAX_SPOKEN_CHARS {
                break;
            }
        }
        if chars == MAX_SPOKEN_CHARS {
            break;
        }
    }
    let clean = buffer.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean = if language.is_en() { clean } else { normalize_years(&clean) };
    let mut chunks = Vec::new();
    let mut rest = clean.as_str();
    while !rest.is_empty() {
        let Some((limit, _)) = rest.char_indices().nth(CHUNK_CHARS) else {
            if rest.chars().any(char::is_alphanumeric) {
                chunks.push(rest.to_owned());
            }
            break;
        };
        let prefix = &rest[..limit];
        let split = prefix
            .rfind(|ch| matches!(ch, '.' | '!' | '?'))
            .map(|mid| mid + 1)
            .filter(|mid| *mid >= limit / 3)
            .or_else(|| prefix.rfind(' '))
            .filter(|offset| *offset != 0)
            .unwrap_or(limit);
        let phrase = prefix[..split].trim();
        if phrase.chars().any(char::is_alphanumeric) {
            chunks.push(phrase.to_owned());
        }
        rest = rest[split..].trim_start();
    }
    chunks
}

#[derive(Clone, Copy)]
enum YearCase {
    Nominative,
    Genitive,
    Prepositional,
}

fn normalize_years(text: &str) -> String {
    use std::sync::LazyLock;
    static YEARS: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"(?i)\b(?:(в) ((?:19|20)[0-9]{2})(?: году)?|((?:19|20)[0-9]{2}) (год|года|году))\b",
        )
        .unwrap()
    });
    YEARS
        .replace_all(text, |span: &regex::Captures<'_>| {
            if let (Some(prefix), Some(year)) = (span.get(1), span.get(2)) {
                return format!(
                    "{} {}",
                    prefix.as_str(),
                    pronounce_year(year.as_str(), YearCase::Prepositional)
                );
            }
            let case = match span[4].to_lowercase().as_str() {
                "года" => YearCase::Genitive,
                "году" => YearCase::Prepositional,
                _ => YearCase::Nominative,
            };
            pronounce_year(&span[3], case)
        })
        .into_owned()
}

fn pronounce_year(year: &str, case: YearCase) -> String {
    const TENS: [&str; 10] = [
        "",
        "",
        "двадцать",
        "тридцать",
        "сорок",
        "пятьдесят",
        "шестьдесят",
        "семьдесят",
        "восемьдесят",
        "девяносто",
    ];
    const ORDINALS: [(&str, &str); 20] = [
        ("", ""),
        ("перв", "ый"),
        ("втор", "ой"),
        ("трет", "ий"),
        ("четвёрт", "ый"),
        ("пят", "ый"),
        ("шест", "ой"),
        ("седьм", "ой"),
        ("восьм", "ой"),
        ("девят", "ый"),
        ("десят", "ый"),
        ("одиннадцат", "ый"),
        ("двенадцат", "ый"),
        ("тринадцат", "ый"),
        ("четырнадцат", "ый"),
        ("пятнадцат", "ый"),
        ("шестнадцат", "ый"),
        ("семнадцат", "ый"),
        ("восемнадцат", "ый"),
        ("девятнадцат", "ый"),
    ];
    const TENS_STEMS: [&str; 10] = [
        "",
        "десят",
        "двадцат",
        "тридцат",
        "сороков",
        "пятидесят",
        "шестидесят",
        "семидесят",
        "восьмидесят",
        "девяност",
    ];
    let year: usize = year.parse().expect("year was matched as four ASCII digits");
    let century = if year < 2000 {
        "тысяча девятьсот"
    } else {
        "две тысячи"
    };
    let remainder = year % 100;
    let (prefix, stem, nominative) = if remainder == 0 {
        if year < 2000 {
            ("тысяча".to_owned(), "девятисот", "ый")
        } else {
            (String::new(), "двухтысячн", "ый")
        }
    } else if remainder < 20 {
        let (stem, ending) = ORDINALS[remainder];
        (century.to_owned(), stem, ending)
    } else if remainder % 10 == 0 {
        (
            century.to_owned(),
            TENS_STEMS[remainder / 10],
            if remainder == 40 || remainder == 90 {
                "ой"
            } else {
                "ый"
            },
        )
    } else {
        let (stem, ending) = ORDINALS[remainder % 10];
        (format!("{century} {}", TENS[remainder / 10]), stem, ending)
    };
    let ending = match (case, stem) {
        (YearCase::Nominative, _) => format!("{nominative} год"),
        (YearCase::Genitive, "трет") => "ьего года".into(),
        (YearCase::Prepositional, "трет") => "ьем году".into(),
        (YearCase::Genitive, _) => "ого года".into(),
        (YearCase::Prepositional, _) => "ом году".into(),
    };
    let ordinal = format!("{stem}{ending}");
    if prefix.is_empty() {
        ordinal
    } else {
        format!("{prefix} {ordinal}")
    }
}

pub(super) fn apply_volume(samples: &mut [f32], volume: f32) {
    for sample in samples.iter_mut() {
        if !sample.is_finite() {
            *sample = 0.0;
        }
    }
    let mean = (samples.iter().map(|&x| f64::from(x)).sum::<f64>() / samples.len() as f64) as f32;
    let peak = samples
        .iter()
        .map(|sample| (sample - mean).abs())
        .fold(0.0_f32, f32::max);
    let target = 0.72 * (volume / 100.0).powf(1.35);
    let gain = (target / peak.max(1e-7)).min(10.0);
    for sample in samples {
        *sample = ((*sample - mean) * gain).clamp(-0.72, 0.72);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires staged Supertonic models and native runtime"]
    fn benchmark_supertonic_cpu() {
        use std::time::Instant;
        let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../build");
        init_runtime(
            &build
                .join("native-voice/onnxruntime.dll")
                .canonicalize()
                .unwrap(),
        )
        .unwrap();
        for n in [2, 4, 6, 2, 4, 6] {
            let start = Instant::now();
            let mut engine = Engine::open(&build.join("supertonic3"), "F2", n).unwrap();
            eprintln!("{n} threads, load {:?}", start.elapsed());
            for _ in 0..3 {
                let start = Instant::now();
                let pcm = engine
                    .synthesize(
                        "Привет, друг! Я подготовила отчёт и сохранила его в папке с документами.",
                        1.15,
                        5,
                        vera_core::Language::Ru,
                    )
                    .unwrap();
                eprintln!("PCM {} in {:?}", pcm.len(), start.elapsed());
                engine.release_vocoder();
                assert!(!pcm.is_empty() && pcm.iter().all(|x| x.is_finite()));
            }
        }
    }

    #[test]
    fn tags_script_and_neutral_fragments_without_changing_the_voice() {
        use vera_core::Language::{En,Ru};
        assert_eq!(speech_language("Hello, Felix! The timer is ready.",Ru), En);
        assert_eq!(speech_language("Привет, Felix! Таймер готов.",En), Ru);
        assert_eq!(speech_language("123",En), En);
        assert_eq!(speech_language("123",Ru), Ru);
        assert_eq!(chunks_with_language("Please email me@home.\nSources: ignored",En), ["Please email me at home."]);
    }

    #[test]
    fn cleans_text_and_bounds_each_inference() {
        assert_eq!(chunks("## Вера 👋\nСм. [справку](https://example.com).\n```code```\nИсточники: https://example.com"),
            ["Вера См. справку"]);
        let text = "п".repeat(900);
        assert!(chunks(&text)
            .iter()
            .all(|chunk| chunk.chars().count() <= CHUNK_CHARS));
        let mut samples = [-3.0, f32::NAN, 1.0];
        apply_volume(&mut samples, 100.0);
        assert!(samples.iter().all(|sample| sample.abs() <= 0.72));
    }

    #[test]
    fn vocalizes_years_with_case_and_preserves_numbers_in_identifiers() {
        assert_eq!(
            chunks("В 1990 году. До 2003 года. 2026 год. Код 2026, файл X-2026."),
            ["В тысяча девятьсот девяностом году. До две тысячи третьего года. две тысячи двадцать шестой год. Код 2026, файл X-2026."]
        );
        assert_eq!(
            normalize_years("в 2000 году, 2040 год"),
            "в двухтысячном году, две тысячи сороковой год"
        );
    }

    #[test]
    fn reports_missing_ort_symbol_before_initializing_the_runtime() {
        let system = std::env::var_os("SystemRoot").unwrap();
        let library = Path::new(&system).join("System32/kernel32.dll");
        assert!(init_runtime(&library)
            .unwrap_err()
            .contains("OrtGetApiBase"));
    }
}
