use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

const MAX_CONFIG: usize = 256 * 1024;
const MAX_PROMPT: usize = 16_000;
const DEFAULT_PROMPT: &str = include_str!("default_prompt.md");

#[derive(Clone, Copy, Default, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThinkingLevel {
    #[default]
    Auto,
    Low,
    Medium,
    High,
}

impl ThinkingLevel {
    pub(crate) fn tokens(self) -> usize {
        match self {
            Self::Auto => 0,
            Self::Low => 768,
            Self::Medium => 1024,
            Self::High => 2048,
        }
    }

    pub(crate) fn effort(self) -> &'static str {
        match self {
            Self::Auto => "none",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct ModelSettings {
    pub path: Option<PathBuf>,
    pub vision_support: String,
    pub vision_projector_path: Option<PathBuf>,
    pub vision_projector_offload: String,
    pub ctx_size: usize,
    pub context_mode: String,
    pub auto_compact: bool,
    pub server_port: u16,
    pub device: String,
    pub kv_cache: String,
    pub threads: usize,
    pub threads_batch: usize,
    pub use_external_server: bool,
    pub external_api_url: String,
    pub external_model: String,
    pub external_api_key: Option<String>,
    pub temperature: f32,
    pub top_p: f32,
    pub top_k: u32,
    pub min_p: f32,
    pub repeat_penalty: f32,
    pub max_tokens: usize,
    #[serde(skip)]
    pub thinking_level: ThinkingLevel,
    pub seed: Option<i64>,
}

impl Default for ModelSettings {
    fn default() -> Self {
        Self {
            path: None,
            vision_support: "auto".into(),
            vision_projector_path: None,
            vision_projector_offload: "cpu".into(),
            ctx_size: 8192,
            // Legacy profiles with any explicit value remain manual.
            context_mode: "manual".into(),
            auto_compact: false,
            server_port: 29741,
            device: "auto".into(),
            kv_cache: "f16".into(),
            threads: 0,
            threads_batch: 0,
            use_external_server: false,
            external_api_url: "http://127.0.0.1:1234/v1".into(),
            external_model: String::new(),
            external_api_key: None,
            temperature: 0.3,
            top_p: 0.8,
            top_k: 20,
            min_p: 0.0,
            repeat_penalty: 1.1,
            max_tokens: 0,
            thinking_level: ThinkingLevel::Auto,
            seed: Some(42),
        }
    }
}

impl ModelSettings {
    pub fn from_config(config: &Value) -> Result<Self, String> {
        let model: Self =
            serde_json::from_value(config.get("model").cloned().unwrap_or_else(|| json!({})))
                .map_err(|error| format!("Некорректные настройки модели: {error}"))?;
        if !(1024..=262_144).contains(&model.ctx_size)
            || !matches!(model.context_mode.as_str(), "manual" | "auto")
            || model.max_tokens > crate::context::MAX_REPLY_TOKENS
            || model.device.len() > 128
            || model.device.chars().any(char::is_control)
            || !matches!(model.kv_cache.as_str(), "f16" | "q8_0")
            || !matches!(
                model.vision_support.as_str(),
                "auto" | "enabled" | "disabled"
            )
            || !matches!(model.vision_projector_offload.as_str(), "cpu" | "gpu")
        {
            return Err(
                "Проверьте размер контекста, лимит ответа (0–16384), устройство и тип KV-кэша в настройках модели".into(),
            );
        }
        Ok(model)
    }

    pub(crate) fn same_server(&self, other: &Self) -> bool {
        self.path == other.path
            && self.ctx_size == other.ctx_size
            && self.context_mode == other.context_mode
            && self.server_port == other.server_port
            && self.device == other.device
            && self.kv_cache == other.kv_cache
            && self.threads == other.threads
            && self.threads_batch == other.threads_batch
            && self.use_external_server == other.use_external_server
            && self.external_api_url == other.external_api_url
            && self.external_model == other.external_model
            && self.external_api_key == other.external_api_key
            && (self.use_external_server
                || (self.vision_support == other.vision_support
                    && self.vision_projector_path == other.vision_projector_path
                    && self.vision_projector_offload == other.vision_projector_offload))
    }
}

pub struct Profile {
    path: PathBuf,
    _lock: File,
}

impl Profile {
    pub fn open(path: &Path) -> Result<Self, String> {
        fs::create_dir_all(path).map_err(|error| error.to_string())?;
        let profile = Self::lock_existing(path)?;
        if !profile
            .path
            .join("config.json")
            .try_exists()
            .map_err(|error| error.to_string())?
        {
            profile.write_config(&json!({"model": ModelSettings::default()}))?;
        }
        Ok(profile)
    }

    pub(crate) fn lock_existing(path: &Path) -> Result<Self, String> {
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.join(".profile.lock"))
            .map_err(|error| error.to_string())?;
        lock.try_lock()
            .map_err(|_| "Этот профиль Vera уже открыт другим бэкендом")?;
        Ok(Self {
            path: path.into(),
            _lock: lock,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn config(&self) -> Result<Value, String> {
        Self::read_config(&self.path)
    }

    pub(crate) fn read_config(directory: &Path) -> Result<Value, String> {
        let mut config: Value = serde_json::from_slice(
            &read(&directory.join("config.json"), MAX_CONFIG).map_err(|error| error.to_string())?,
        )
        .map_err(|error| format!("Не удалось прочитать config.json: {error}"))?;
        if config.is_object() {
            if let Some(tts) = config.get_mut("tts").and_then(Value::as_object_mut) {
                if let Some(voice) = tts.get("voice_name").and_then(Value::as_str) {
                    tts.insert("voice_name".into(), json!(female_voice_name(voice)));
                }
            }
            Ok(config)
        } else {
            Err("Ожидается объект в config.json".into())
        }
    }

    pub(crate) fn update_model(
        &self,
        patch: serde_json::Map<String, Value>,
        voice: VoicePreferences,
        image_mode: Option<crate::ImageMode>,
    ) -> Result<(Value, ModelSettings), String> {
        let mut config = self.config()?;
        let model = config
            .as_object_mut()
            .unwrap()
            .entry("model")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .ok_or("Ожидается объект настроек модели")?;
        model.extend(patch);
        let settings = ModelSettings::from_config(&config)?;
        voice.apply(&mut config)?;
        if let Some(mode) = image_mode {
            let attachments = config
                .as_object_mut()
                .unwrap()
                .entry("attachments")
                .or_insert_with(|| json!({}))
                .as_object_mut()
                .ok_or("Ожидаются настройки вложений.")?;
            attachments.insert("image_mode".into(), json!(mode));
        }
        self.write_config(&config)?;
        Ok((config, settings))
    }

    pub(crate) fn set_language(&self, language: crate::Language) -> Result<(), String> {
        let mut config = self.config()?;
        let interface = config.as_object_mut().ok_or("Invalid Vera configuration")?
            .entry("interface").or_insert_with(|| json!({}))
            .as_object_mut().ok_or("Invalid interface preferences")?;
        interface.insert("language".into(), json!(language));
        self.write_config(&config)
    }

    pub(crate) fn update_audio_device(
        &self,
        device: Option<VoiceDevice>,
        output: bool,
    ) -> Result<Value, String> {
        if let Some(device) = &device {
            if !(1..=512).contains(&device.name.len())
                || !(1..=128).contains(&device.host_api.len())
            {
                return Err("Некорректное имя аудиоустройства.".into());
            }
        }
        let mut config = self.config()?;
        let key = if output {
            "output_device"
        } else {
            "input_device"
        };
        audio_config(&mut config)?.insert(key.into(), json!(device));
        self.write_config(&config)?;
        Ok(json!({"active": device}))
    }

    fn write_config(&self, value: &Value) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(value).map_err(|error| error.to_string())?;
        if bytes.len() > MAX_CONFIG {
            return Err("Слишком большой файл config.json".into());
        }
        atomic_write(&self.path.join("config.json"), &bytes).map_err(|error| error.to_string())
    }

    pub(crate) fn prompt(&self) -> Result<PromptSettings, String> {
        let language = crate::Language::from_config(&self.config()?);
        let custom = self.path.join("system_prompt.txt");
        let default_path = self.path.join("CORE.md");
        let default = read_prompt(&default_path)?
            .map_or_else(|| language.pick(DEFAULT_PROMPT, include_str!("default_prompt_en.md")).trim().into(), |text| markdown_body(&text));
        Ok(PromptSettings {
            custom: read_prompt(&custom)?,
            default,
        })
    }

    pub(crate) fn save_prompt(&self, content: Option<&str>) -> Result<(), String> {
        let path = self.path.join("system_prompt.txt");
        match content.map(str::trim).filter(|text| !text.is_empty()) {
            Some(text) if text.chars().count() > MAX_PROMPT => {
                Err("Системный промпт длиннее 16000 знаков".into())
            }
            Some(text) => atomic_write(&path, text.as_bytes()).map_err(|error| error.to_string()),
            None => match fs::remove_file(path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error.to_string()),
            },
        }
    }
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct VoiceDevice {
    pub name: String,
    pub host_api: String,
}

#[derive(Default, Deserialize)]
pub struct VoicePreferences {
    pub performance_mode: Option<String>,
    pub enabled: Option<bool>,
    pub wake_enabled: Option<bool>,
    pub activation_word: Option<String>,
    pub silence_timeout: Option<f64>,
    pub tts: Option<TtsPreferences>,
}

fn female_voice_name(voice: &str) -> &str {
    match voice {
        "F1" | "F2" | "F3" | "F4" | "F5" | "Lily" => voice,
        _ => "Lily",
    }
}

#[derive(Deserialize)]
pub struct TtsPreferences {
    speak_responses: Option<String>,
    voice_name: Option<String>,
    volume: Option<f64>,
    volume_scale: Option<String>,
    speed: Option<f64>,
    total_steps: Option<u32>,
}

impl TtsPreferences {
    pub fn turns_off(&self) -> bool {
        self.speak_responses.as_deref() == Some("off") || self.volume == Some(0.0)
    }

    fn apply(self, config: &mut Value) -> Result<(), String> {
        let tts = config
            .as_object_mut()
            .unwrap()
            .entry("tts")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .ok_or("Ожидается объект настроек синтеза речи.")?;
        if let Some(mode) = self.speak_responses {
            if !matches!(mode.as_str(), "voice_only" | "all" | "off") {
                return Err("Неизвестный режим озвучивания.".into());
            }
            tts.insert("speak_responses".into(), json!(mode));
        }
        if let Some(voice) = self.voice_name {
            tts.insert("voice_name".into(), json!(female_voice_name(&voice)));
        }
        if let Some(volume) = self.volume {
            tts.insert("volume".into(), json!(volume.clamp(0.0, 100.0)));
        }
        if let Some(scale) = self.volume_scale {
            tts.insert("volume_scale".into(), json!(scale));
        }
        if let Some(speed) = self.speed {
            tts.insert("speed".into(), json!(speed.clamp(0.7, 2.0)));
        }
        if let Some(steps) = self.total_steps {
            tts.insert("total_steps".into(), json!(steps.clamp(1, 10)));
        }
        Ok(())
    }
}

impl VoicePreferences {
    fn apply(self, config: &mut Value) -> Result<(), String> {
        if let Some(mode) = self.performance_mode {
            let mode = match mode.as_str() {
                "balanced" => "balanced",
                "eco" | "economy" | "battery" | "low" => "economy",
                _ => return Err("Неизвестный профиль ресурсов.".into()),
            };
            if config["ui"].is_null() {
                config["ui"] = json!({});
            }
            config["ui"].as_object_mut().ok_or("Некорректные настройки интерфейса.")?
                .insert("performance_mode".into(), json!(mode));
        }
        if let Some(enabled) = self.enabled {
            audio_config(config)?.insert("voice_enabled".into(), json!(enabled));
        }
        if let Some(enabled) = self.wake_enabled {
            audio_config(config)?.insert("wake_enabled".into(), json!(enabled));
        }
        if let Some(word) = self.activation_word {
            if word.chars().count() > 64 || word.chars().any(|ch| ch.is_control()) {
                return Err("Имя для активации должно содержать до 64 символов.".into());
            }
            config["activation_word"] = word.trim().into();
        }
        if let Some(timeout) = self.silence_timeout {
            if !timeout.is_finite() || timeout < 0.0 {
                return Err("Пауза после обращения должна быть неотрицательной.".into());
            }
            config["silence_timeout"] = json!(timeout);
        }
        if let Some(tts) = self.tts {
            tts.apply(config)?;
        }
        Ok(())
    }
}

fn audio_config(config: &mut Value) -> Result<&mut serde_json::Map<String, Value>, String> {
    config
        .as_object_mut()
        .unwrap()
        .entry("audio")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| "Ожидается объект настроек аудио.".into())
}

pub(crate) struct PromptSettings {
    custom: Option<String>,
    default: String,
}

impl PromptSettings {
    pub fn content(&self) -> &str {
        self.custom.as_deref().unwrap_or(&self.default)
    }
    pub fn json(&self) -> Value {
        json!({"content":self.content(),"default_content":self.default,"is_custom":self.custom.is_some(),"max_chars":MAX_PROMPT})
    }
}

fn markdown_body(text: &str) -> String {
    let text = text.trim_start_matches('\u{feff}').trim();
    if let Some((heading, body)) = text.split_once('\n') {
        if heading.starts_with("# ") {
            return body.trim().into();
        }
    }
    text.into()
}

fn read_prompt(path: &Path) -> Result<Option<String>, String> {
    match read(path, MAX_PROMPT * 4 + 3) {
        Ok(bytes) => String::from_utf8(bytes)
            .map(|text| Some(text.trim_start_matches('\u{feff}').trim().into()))
            .map_err(|error| error.to_string()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

pub(crate) fn read(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take((limit + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(io::Error::other("Файл настроек слишком большой"));
    }
    Ok(bytes)
}

pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_context_migrates_as_manual_and_mode_requires_restart() {
        for n in [1024,2048,4096,8192,16384,32768,65536,131072,262144] {
            let manual=ModelSettings::from_config(&json!({"model":{"ctx_size":n}})).unwrap();
            assert_eq!(manual.context_mode,"manual");
            assert_eq!(manual.ctx_size,n);
            let auto=ModelSettings::from_config(&json!({"model":{"ctx_size":n,"context_mode":"auto"}})).unwrap();
            assert_eq!(auto.ctx_size,n);
            assert!(!manual.same_server(&auto));
        }
        assert!(ModelSettings::from_config(&json!({"model":{"context_mode":"bad"}})).is_err());
    }

    #[test]
    fn resource_mode_preserves_other_ui_settings() {
        let mut config = json!({"ui": {"theme": "dark"}});
        for mode in ["economy", "balanced"] {
            let preferences: VoicePreferences =
                serde_json::from_value(json!({"performance_mode": mode})).unwrap();
            preferences.apply(&mut config).unwrap();
            assert_eq!(config["ui"], json!({"theme": "dark", "performance_mode": mode}));
        }
        let invalid: VoicePreferences =
            serde_json::from_value(json!({"performance_mode": "unknown"})).unwrap();
        assert!(invalid.apply(&mut config).is_err());
        assert_eq!(config["ui"]["performance_mode"], "balanced");
    }

    #[test]
    fn only_female_tts_voices_and_quality_are_selectable() {
        let mut config = json!({"tts":{"voice_name":"F2","volume":50}});
        let preferences: TtsPreferences = serde_json::from_value(json!({"voice_name":"F4","total_steps":7})).unwrap();
        preferences.apply(&mut config).unwrap();
        assert_eq!(config["tts"]["voice_name"], "F4");
        assert_eq!(config["tts"]["total_steps"], 7);
        let preferences: TtsPreferences = serde_json::from_value(json!({"voice_name":"M5"})).unwrap();
        preferences.apply(&mut config).unwrap();
        assert_eq!(config["tts"]["voice_name"], "Lily");
        assert_eq!(config["tts"]["volume"], 50);
    }

    #[test]
    fn prompt_uses_embedded_default_and_preserves_existing_profile_overrides() {
        let directory = tempfile::tempdir().unwrap();
        let profile = Profile::open(directory.path()).unwrap();
        let initial = profile.prompt().unwrap();
        assert_eq!(initial.content(), DEFAULT_PROMPT.trim());
        assert!(initial
            .content()
            .contains("Ты Вера, локальный персональный помощник."));
        assert_eq!(initial.json()["is_custom"], false);
        assert!(!directory.path().join("CORE.md").exists());
        assert!(ModelSettings::from_config(&profile.config().unwrap()).is_ok());

        fs::write(
            directory.path().join("CORE.md"),
            "# Ядро\n\nСуществующее ядро",
        )
        .unwrap();
        assert_eq!(profile.prompt().unwrap().content(), "Существующее ядро");
        profile.save_prompt(Some("Мои инструкции")).unwrap();
        let custom = profile.prompt().unwrap();
        assert_eq!(custom.content(), "Мои инструкции");
        assert_eq!(custom.json()["default_content"], "Существующее ядро");
        assert_eq!(custom.json()["is_custom"], true);
        profile.save_prompt(None).unwrap();
        assert_eq!(profile.prompt().unwrap().content(), "Существующее ядро");

        fs::remove_file(directory.path().join("CORE.md")).unwrap();
        assert_eq!(profile.prompt().unwrap().content(), DEFAULT_PROMPT.trim());
    }
}
