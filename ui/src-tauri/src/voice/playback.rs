use super::{audio, local_library, phase, supertonic, Device, Launch, Phase, Report};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    io::{BufRead, Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{sync_channel, Receiver, SyncSender},
        Arc,
    },
};

// Each reply owns its cancellation state. A terminated RunOptions is never reused.
struct Turn {
    stopped: AtomicBool,
    options: ort::session::RunOptions,
}

impl Turn {
    fn cancel(&self) -> Result<(), String> {
        if !self.stopped.swap(true, Ordering::AcqRel) {
            self.options.terminate().map_err(crate::err)?;
        }
        Ok(())
    }
    fn listen(
        &self,
        streaming: bool,
        persistent: bool,
        tx: SyncSender<String>,
    ) -> Result<(), String> {
        let mut input = std::io::stdin().lock();
        let mut line = Vec::new();
        let mut fragments = streaming.then_some(tx);
        let mut count = 0;
        while persistent || fragments.is_some() {
            line.clear();
            let size = (&mut input)
                .take(super::MAX_LINE)
                .read_until(b'\n', &mut line)
                .map_err(crate::err)?;
            if size == 0 && !persistent {
                return Ok(());
            }
            if size == 0 || size as u64 >= super::MAX_LINE {
                return Err("Неверная длина команды озвучивания.".into());
            }
            match serde_json::from_slice::<Value>(&line).map_err(crate::err)? {
                Value::String(text) if fragments.is_some() && count < 2 => {
                    count += 1;
                    fragments.as_ref().unwrap().send(text).map_err(crate::err)?;
                }
                Value::Null if fragments.is_some() => {
                    fragments = None;
                }
                Value::Bool(false) if persistent => {
                    self.cancel()?;
                    return Ok(());
                }
                Value::Bool(true) if persistent && fragments.is_none() => return Ok(()),
                _ => return Err("Неожиданная команда озвучивания.".into()),
            }
        }
        Ok(())
    }
}

struct CancelWatcher {
    done: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}
impl Drop for CancelWatcher {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            h.thread().unpark();
            let _ = h.join();
        }
    }
}

pub(super) type Listener = std::thread::JoinHandle<Result<(), String>>;

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Settings {
    models: PathBuf,
    library: PathBuf,
    text: String,
    #[serde(default)]
    pub streaming: bool,
    #[serde(default)]
    language: vera_core::Language,
    voice: String,
    rate: f32,
    volume: f32,
    steps: usize,
    threads: usize,
    #[cfg(feature = "desktop-smoke")]
    record: Option<PathBuf>,
    #[cfg(feature = "desktop-smoke")]
    #[serde(default)]
    record_only: bool,
}

pub(super) fn economy(config: &Value) -> bool {
    matches!(
        config
            .pointer("/ui/performance_mode")
            .and_then(Value::as_str)
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("eco" | "economy" | "battery" | "low")
    )
}

#[derive(PartialEq)]
pub(super) struct EngineKey(PathBuf, PathBuf, String, usize);

impl Settings {
    pub(super) fn key(&self) -> EngineKey {
        EngineKey(
            self.models.clone(),
            self.library.clone(),
            self.voice.clone(),
            self.threads,
        )
    }

    pub fn new(install: &Launch, profile: &Path, config: &Value, text: String) -> Self {
        let tts = &config["tts"];
        let mut volume = tts["volume"].as_f64().unwrap_or(50.0);
        if tts["volume"].is_number() && tts["volume_scale"].as_str() != Some("percent_v2") {
            if volume > 0.0 && volume <= 1.0 {
                volume *= 100.0;
            } else if volume > 1.0 && volume <= 15.0 {
                volume *= 100.0 / 15.0;
            }
        }
        let installed = |key| {
            std::env::var_os(key)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
        };
        let built = install.root.join("build/supertonic3");
        let models = [
            installed("SUPERTONIC_CACHE_DIR"),
            install.packaged.then(|| install.root.join("supertonic3")),
            (!install.packaged).then(|| built.clone()),
            installed("LOCALAPPDATA").map(|dir| dir.join("Vera/models/supertonic3")),
            installed("USERPROFILE").map(|dir| dir.join(".cache/supertonic3")),
        ]
        .into_iter()
        .flatten()
        .find(|path| {
            path.join("onnx/tts.json").is_file() && path.join("voice_styles/F2.json").is_file()
        })
        .unwrap_or_else(|| profile.join("supertonic3"));
        #[cfg(feature = "desktop-smoke")]
        let (models, record) = if crate::smoke_dir().as_deref() == profile.parent() {
            match std::env::var("VERA_SMOKE_TTS").as_deref() {
                Ok("record") => (models, Some(profile.join("spoken.wav"))),
                Ok("wrong-runtime") => (built, None),
                Ok("missing") => (profile.join("missing-supertonic"), None),
                _ => (models, None),
            }
        } else {
            (models, None)
        };
        let library = local_library(
            &install.root,
            install.packaged,
            "sherpa_onnx/lib/onnxruntime.dll",
        );
        #[cfg(feature = "desktop-smoke")]
        let library = if crate::smoke_dir().as_deref() == profile.parent()
            && std::env::var("VERA_SMOKE_TTS").as_deref() == Ok("wrong-runtime")
        {
            local_library(
                &install.root,
                install.packaged,
                "_sounddevice_data/portaudio-binaries/libportaudio64bit.dll",
            )
        } else {
            library
        };
        Self {
            models,
            library,
            text,
            streaming: false,
            language: vera_core::Language::from_config(config),
            voice: tts["voice_name"].as_str().unwrap_or("Lily").to_owned(),
            rate: tts["speed"].as_f64().unwrap_or(1.15).clamp(0.7, 2.0) as f32,
            volume: volume.clamp(0.0, 100.0) as f32,
            steps: tts["total_steps"].as_u64().unwrap_or(5).clamp(1, 10) as usize,
            threads: if economy(config) {
                1
            } else {
                std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(1, 4))
            },
            #[cfg(feature = "desktop-smoke")]
            record,
            #[cfg(feature = "desktop-smoke")]
            record_only: false,
        }
    }

    pub(super) fn preload(&self) -> Result<supertonic::Engine, String> {
        supertonic::init_runtime(&self.library)?;
        let engine = supertonic::Engine::open(&self.models, &self.voice, self.threads.clamp(1, 4))?;
        #[cfg(feature = "desktop-smoke")]
        if let Some(path) = &self.record {
            std::fs::write(path.with_extension("ready"), std::process::id().to_string())
                .map_err(crate::err)?;
        }
        Ok(engine)
    }

    pub fn speak(
        &self,
        portaudio: &Path,
        device: Option<&Device>,
        out: &mut impl Write,
        cached: &mut Option<supertonic::Engine>,
        persistent: bool,
        listener: &mut Option<Listener>,
        echo: Option<&str>,
        epoch: u64,
    ) -> Result<Report, String> {
        let chunks = supertonic::chunks_with_language(&self.text, self.language);
        if !persistent && ((chunks.is_empty() && !self.streaming) || self.volume == 0.0) {
            return Ok(Report::Spoken);
        }
        if !self.models.join("onnx/tts.json").is_file() {
            return Err("Модель Supertonic 3 не установлена.".into());
        }
        if cached.is_none() {
            supertonic::init_runtime(&self.library)?;
        }
        #[cfg(feature = "desktop-smoke")]
        if self.record_only {
            let path = self.record.as_ref().ok_or("Укажите тестовый WAV.")?;
            let mut engine =
                supertonic::Engine::open(&self.models, &self.voice, self.threads.clamp(1, 4))?;
            let mut pcm = engine.synthesize(&chunks[0], self.rate, self.steps, self.language)?;
            supertonic::apply_volume(&mut pcm, self.volume);
            super::wave::record(path, engine.rate, &pcm)?;
            return Ok(Report::Spoken);
        }
        let turn = Arc::new(Turn {
            stopped: AtomicBool::new(false),
            options: ort::session::RunOptions::new().map_err(crate::err)?,
        });
        let (send, input) = sync_channel(2);
        if persistent || self.streaming {
            let control = turn.clone();
            let streaming = self.streaming;
            *listener = Some(std::thread::spawn(move || {
                control.listen(streaming, persistent, send)
            }));
        } else {
            drop(send);
        }
        let mut render = echo.and_then(|name| super::echo::Render::open(name, epoch).ok());
        #[cfg(feature = "desktop-smoke")]
        if std::env::var("VERA_SMOKE_ASR_ECHO").as_deref() == Ok("1") {
            if let Some(render) = render.as_mut() {
                render.test_volume(self.volume);
            }
        }
        // Direct generation-scoped cancellation: don't wait for a streaming text
        // writer that might be blocked by synthesis backpressure.
        let watchdog = echo
            .and_then(|name| super::echo::Bridge::open(name).ok())
            .map(|bridge| {
                let tx = turn.clone();
                let done = Arc::new(AtomicBool::new(false));
                let finished = done.clone();
                let handle = std::thread::spawn(move || {
                    while !finished.load(Ordering::Acquire) {
                        if bridge.canceled(epoch) {
                            let _ = tx.cancel();
                            break;
                        }
                        std::thread::park_timeout(std::time::Duration::from_millis(8));
                    }
                });
                CancelWatcher {
                    done,
                    handle: Some(handle),
                }
            });
        let speaker = audio::Speaker::open(portaudio, device)?;
        // Rendezvous keeps only the playing buffer and one upcoming fragment.
        let (tx, rx) = std::sync::mpsc::sync_channel(0);
        let settings = self.clone();
        #[cfg(feature = "desktop-smoke")]
        let engine_reused = cached.is_some();
        let engine = cached.take();
        let synth = turn.clone();
        let producer =
            std::thread::spawn(move || settings.generate(chunks, engine, tx, synth, input));
        let mut announced = false;
        for (rate, pcm) in rx {
            if turn.stopped.load(Ordering::Acquire) {
                continue;
            }
            #[cfg(feature = "desktop-smoke")]
            if !announced {
                if let Some(path) = &self.record {
                    super::wave::record(path, rate, &pcm)?;
                    std::fs::write(
                        path.with_extension("json"),
                        serde_json::json!({
                            "pid": std::process::id(), "reused": engine_reused,
                        })
                        .to_string(),
                    )
                    .map_err(crate::err)?;
                }
            }
            speaker.play(
                &pcm,
                rate,
                &turn.stopped,
                || {
                    if !announced {
                        phase(out, Phase::Playing).map_err(|(_, message)| message)?;
                        announced = true;
                    }
                    Ok(())
                },
                render.as_mut(),
            )?;
            #[cfg(feature = "desktop-smoke")]
            if turn.stopped.load(Ordering::Acquire) {
                if let Some(path) = &self.record {
                    let stopped = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis();
                    std::fs::write(path.with_extension("stopped"), stopped.to_string())
                        .map_err(crate::err)?;
                }
            }
        }
        drop(watchdog);
        *cached = Some(
            producer
                .join()
                .map_err(|_| "Supertonic synthesis failed")??,
        );
        Ok(Report::Spoken)
    }

    fn generate(
        &self,
        chunks: Vec<String>,
        engine: Option<supertonic::Engine>,
        tx: SyncSender<(u32, Vec<f32>)>,
        turn: Arc<Turn>,
        input: Receiver<String>,
    ) -> Result<supertonic::Engine, String> {
        let mut engine = match engine {
            Some(engine) => engine,
            None => supertonic::Engine::open(&self.models, &self.voice, self.threads.clamp(1, 4))?,
        };
        let mut enqueue = |parts: Vec<String>| -> Result<(), String> {
            for text in parts {
                if turn.stopped.load(Ordering::Acquire) {
                    break;
                }
                let result = engine.run(&text, self.rate, self.steps, self.language, &turn.options);
                if turn.stopped.load(Ordering::Acquire) {
                    break;
                }
                let mut pcm = result?;
                supertonic::apply_volume(&mut pcm, self.volume);
                tx.send((engine.rate, pcm)).map_err(crate::err)?;
            }
            Ok(())
        };
        enqueue(chunks)?;
        for text in input {
            enqueue(supertonic::chunks_with_language(&text, self.language))?;
        }
        engine.release_vocoder();
        Ok(engine)
    }

    pub fn muted(&self) -> bool {
        self.volume == 0.0
    }
}
