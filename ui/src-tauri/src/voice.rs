mod asr;
mod audio;
mod background;
mod echo;
mod library;
mod playback;
mod sherpa;
mod supertonic;
#[cfg(feature = "desktop-smoke")]
mod wave;

use crate::backend::{Job, Launch};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    io::{BufRead, BufReader, BufWriter, Read, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender},
        Arc, Condvar, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use vera_core::{Kernel, Request, SpeechPhase, SpeechReply, VoiceDevice as Device, VoicePhase};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

const MODEL: &str = "sherpa-onnx-streaming-zipformer-small-ru-vosk-2025-08-16";
const EN_MODEL: &str = "sherpa-onnx-streaming-zipformer-en-20M-2023-02-17";
const WORKER_ARG: &str = "--rust-voice-worker";
const PREFIX: &str = "VERA_VOICE\t";
const MAX_LINE: u64 = 64 * 1024;
const MAX_TEXT: usize = 4096;
const CAPTURE_TIME: Duration = Duration::from_secs(30);
const AUDIO_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Clone, Deserialize, Serialize)]
struct Model {
    encoder: PathBuf,
    decoder: PathBuf,
    joiner: PathBuf,
    tokens: PathBuf,
    sample_rate: i32,
    feature_dim: i32,
    threads: i32,
    beam_search: bool,
    endpoint: bool,
    rule1: f32,
    rule2: f32,
    rule3: f32,
}

#[derive(Clone, Deserialize, Serialize)]
enum Source {
    Live,
    Devices,
    Probe,
    ValidateInput,
    Speech(playback::Settings),
    Preload(playback::Settings),
    #[cfg(feature = "desktop-smoke")]
    Wave(PathBuf),
    #[cfg(feature = "desktop-smoke")]
    WakeWave(PathBuf),
    #[cfg(feature = "desktop-smoke")]
    Missing,
    #[cfg(feature = "desktop-smoke")]
    Disconnect,
}

#[derive(Clone, Deserialize, Serialize)]
struct Settings {
    // The local experimental adapter is a development-only provenance boundary.
    // A public build ignores serialized pilot paths, even if a worker is invoked
    // directly with a stale development settings payload.
    #[serde(default)]
    #[cfg_attr(not(any(debug_assertions,feature="desktop-smoke",feature="tinyasr-package",test)),serde(skip))]
    experiment: Option<asr::Experiment>,
    model: Model,
    sherpa: PathBuf,
    portaudio: PathBuf,
    device: Option<Device>,
    output_device: Option<Device>,
    activation: String,
    silence: Duration,
    source: Source,
    #[serde(default)]
    background: bool,
    #[serde(default)]
    #[cfg_attr(not(any(debug_assertions,feature="desktop-smoke",feature="tinyasr-package",test)),serde(skip))]
    echo: Option<String>,
    #[serde(default)]
    #[cfg_attr(not(any(debug_assertions,feature="desktop-smoke",feature="tinyasr-package",test)),serde(skip))]
    speech_epoch: u64,
}

fn use_tinyasr(packaged: bool) -> bool {
    if packaged {
        cfg!(feature = "tinyasr-package")
    } else {
        cfg!(any(debug_assertions, feature = "desktop-smoke", test))
            && std::env::var("VERA_EXPERIMENTAL_ASR").as_deref() == Ok("tinyasr")
    }
}

impl Settings {
    fn new(install: Launch, config: &Value, profile: &Path) -> Result<Self, String> {
        let Launch { root, packaged } = install;
        let sherpa_lib = "sherpa_onnx/lib/sherpa-onnx-c-api.dll";
        let audio_lib = "_sounddevice_data/portaudio-binaries/libportaudio64bit.dll";
        // Only one recognizer is loaded per selected language. Existing Russian
        // installations/custom model settings remain unchanged.
        let english = vera_core::Language::from_config(config).is_en();
        let cfg = if english {
            &config["sherpa_onnx_en"]
        } else {
            &config["sherpa_onnx"]
        };
        let model_dir = root.join(
            cfg["model_dir"]
                .as_str()
                .filter(|value| !value.is_empty())
                .unwrap_or(if english { EN_MODEL } else { MODEL }),
        );
        let model_file = |key: &str, name: &str| {
            let Some(value) = cfg[key].as_str().filter(|value| !value.is_empty()) else {
                return model_dir.join(name);
            };
            let path = Path::new(value);
            if path.components().count() == 1 && model_dir.join(path).is_file() {
                model_dir.join(path)
            } else {
                root.join(path)
            }
        };
        let model = Model {
            encoder: model_file("encoder", "encoder.onnx"),
            decoder: model_file("decoder", "decoder.onnx"),
            joiner: model_file("joiner", "joiner.onnx"),
            tokens: model_file("tokens", "tokens.txt"),
            sample_rate: cfg["samplerate"]
                .as_i64()
                .filter(|rate| (8000..=48000).contains(rate))
                .unwrap_or(16000) as i32,
            feature_dim: cfg["feature_dim"]
                .as_i64()
                .filter(|dim| (1..=256).contains(dim))
                .unwrap_or(80) as i32,
            threads: cfg["num_threads"].as_i64().unwrap_or(1).clamp(1, 16) as i32,
            beam_search: cfg["decoding_method"].as_str() == Some("modified_beam_search"),
            endpoint: cfg["enable_endpoint_detection"].as_bool().unwrap_or(true),
            rule1: cfg["rule1_min_trailing_silence"]
                .as_f64()
                .unwrap_or(2.4)
                .clamp(0.1, 300.0) as f32,
            rule2: cfg["rule2_min_trailing_silence"]
                .as_f64()
                .unwrap_or(1.2)
                .clamp(0.1, 300.0) as f32,
            rule3: cfg["rule3_min_utterance_length"]
                .as_f64()
                .unwrap_or(300.0)
                .clamp(0.1, 300.0) as f32,
        };
        let source = Source::Live;
        #[cfg(not(feature = "desktop-smoke"))]
        let _ = profile;
        #[cfg(feature = "desktop-smoke")]
        let source = if crate::smoke_dir().as_deref() == profile.parent() {
            match std::env::var("VERA_SMOKE_VOICE_SOURCE").as_deref() {
                Ok("wav") => {
                    let path = profile
                        .join("voice-fixture.wav")
                        .canonicalize()
                        .map_err(crate::err)?;
                    if !path.starts_with(profile.canonicalize().map_err(crate::err)?) {
                        return Err("Аудиофайл проверки находится вне временного профиля.".into());
                    }
                    Source::Wave(path)
                }
                Ok("missing") => Source::Missing,
                Ok("disconnect") => Source::Disconnect,
                _ => source,
            }
        } else {
            source
        };
        Ok(Self {
            experiment: use_tinyasr(packaged)
            .then(|| {
                let chosen = config
                    .pointer("/audio/asr_language")
                    .and_then(Value::as_str);
                let fixed = matches!(chosen, Some("ru" | "en"));
                asr::Experiment {
                    dir: if packaged { PathBuf::new() } else { root.join("build/tinyasr-lab") },
                    lang: if fixed {
                        chosen.unwrap()
                    } else if english {
                        "en"
                    } else {
                        "ru"
                    }
                    .into(),
                    fixed,
                }
            }),
            model,
            sherpa: local_library(&root, packaged, sherpa_lib),
            portaudio: local_library(&root, packaged, audio_lib),
            device: serde_json::from_value(config["audio"]["input_device"].clone()).ok(),
            output_device: serde_json::from_value(config["audio"]["output_device"].clone()).ok(),
            activation: activation_word(config, english),
            silence: Duration::from_secs_f64(
                config["silence_timeout"]
                    .as_f64()
                    .unwrap_or(2.0)
                    .clamp(0.0, CAPTURE_TIME.as_secs_f64()),
            ),
            source,
            background: false,
            echo: None,
            speech_epoch: 0,
        })
    }
}

fn local_library(root: &Path, packaged: bool, name: &str) -> PathBuf {
    if packaged {
        return root.join("_internal").join(name);
    }
    let directory = std::env::var_os("VERA_VOICE_NATIVE_SOURCE")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| root.join("build/native-voice"));
    directory.join(Path::new(name).file_name().expect("voice DLL filename"))
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
enum Phase {
    Audio,
    Model,
    FirstPacket,
    Capture,
    WakeIdle,
    WakeCommand,
    Synthesizing,
    Playing,
}

impl From<Phase> for VoicePhase {
    fn from(phase: Phase) -> Self {
        match phase {
            Phase::Audio => Self::OpeningAudio,
            Phase::Model => Self::LoadingModel,
            Phase::FirstPacket => Self::WaitingForAudio,
            Phase::Capture | Phase::WakeCommand => Self::Listening,
            Phase::WakeIdle => Self::WaitingForName,
            Phase::Synthesizing | Phase::Playing => Self::Idle,
        }
    }
}

#[derive(Deserialize, Serialize)]
enum Report {
    PrepareSpeech,
    Phase(Phase),
    Transcript(String),
    SilenceAlarm,
    Partial(String),
    Interrupt {
        epoch: u64,
    },
    Heard {
        text: String,
        addressed: bool,
    },
    Notice(String),
    Devices {
        inputs: Vec<audio::AudioDevice>,
        active: Option<Device>,
        outputs: Vec<audio::AudioDevice>,
        active_output: Option<Device>,
    },
    Signal {
        rate: i32,
        peak: f32,
    },
    Error(Phase, String),
    Spoken,
    InputValidated,
}

enum RecognitionUpdate {
    PrepareSpeech,
    SilenceAlarm,
    Partial(String),
    Interrupt { epoch: u64 },
    Heard { text: String, addressed: bool },
}

struct Capture {
    owner: u32,
    stop: Arc<AtomicBool>,
}

struct Speech {
    epoch: u64,
    unload: Arc<AtomicBool>,
    owner: Option<u32>,
    session_id: String,
    stop: Arc<AtomicBool>,
}

pub(super) struct ReplyStream {
    pub sender: SyncSender<String>,
    pub stop: Arc<AtomicBool>,
}

struct Worker {
    job: Job,
    child: std::process::Child,
}

fn always_speak(config: &Value) -> bool {
    config.pointer("/tts/speak_responses").and_then(Value::as_str) == Some("all")
}

fn speech_idle_timeout(config: &Value) -> Option<Duration> {
    if playback::economy(config) {
        Some(Duration::from_secs(60))
    } else if always_speak(config) {
        None
    } else {
        Some(Duration::from_secs(180))
    }
}

fn speech_disabled(config: &Value) -> bool {
    config.pointer("/audio/voice_enabled") == Some(&Value::Bool(false))
        || config
            .pointer("/tts/speak_responses")
            .and_then(Value::as_str)
            == Some("off")
        || config.pointer("/tts/volume").and_then(Value::as_f64) == Some(0.0)
}

// The receiver owns the child once it is ready. Dropping it during startup
// also cancels the supervisor, so a disabled voice cannot repopulate the cache.
struct Preload {
    ready: Receiver<(playback::EngineKey, Worker)>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Preload {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

enum Cached {
    Loading(Preload),
    Ready(playback::EngineKey, Worker),
}

impl Cached {
    fn take_for(self, requested: &playback::EngineKey, stop: &AtomicBool) -> Option<Worker> {
        let (key, worker) = match self {
            Self::Ready(key, worker) => (key, worker),
            Self::Loading(load) => loop {
                match load.ready.recv_timeout(Duration::from_millis(20)) {
                    Ok(ready) => break ready,
                    Err(RecvTimeoutError::Timeout) if !stop.load(Ordering::Acquire) => {}
                    _ => return None,
                }
            },
        };
        (key == *requested).then_some(worker)
    }
}

struct WarmSpeech {
    worker: Cached,
    since: Instant,
    timer: Option<(Duration, SyncSender<()>)>,
}

pub struct Voice {
    warm: Mutex<Option<WarmSpeech>>,
    echo: Option<echo::Bridge>,
    profile: PathBuf,
    active: Mutex<Option<Capture>>,
    speech: Mutex<Option<Speech>>,
    speech_idle: Condvar,
    probe: Mutex<()>,
    background: Mutex<Option<background::Listener>>,
    target: Mutex<Option<background::Target>>,
}

impl WarmSpeech {
    fn startup(profile: &Path, config: Value) -> Option<Self> {
        if playback::economy(&config) || speech_disabled(&config) {
            return None;
        }
        let profile = profile.to_owned();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let (send, ready) = sync_channel(1);
        thread::Builder::new()
            .name("vera-tts-preload".into())
            .spawn(move || {
                // Optional startup work. If it fails, normal playback still tries on demand.
                let Ok(install) = Launch::detect() else {
                    return;
                };
                let playback = playback::Settings::new(&install, &profile, &config, String::new());
                let Ok(mut settings) = Settings::new(install, &config, &profile) else {
                    return;
                };
                let key = playback.key();
                settings.source = Source::Preload(playback);
                let mut worker = None;
                let _ = supervise_worker(
                    &settings,
                    &stop,
                    Duration::from_secs(30),
                    |_| {},
                    |_| {},
                    None,
                    Some((&mut worker, &stop)),
                );
                if let Some(worker) = worker {
                    let _ = send.send((key, worker));
                }
            })
            .ok()?;
        Some(Self {
            worker: Cached::Loading(Preload { ready, cancel }),
            since: Instant::now(),
            timer: None,
        })
    }
}

impl Voice {
    pub fn new(profile: PathBuf, config: Value) -> Self {
        // Only users who explicitly request speech on every reply need a hot
        // engine before the first microphone interaction.
        let warm = if always_speak(&config) {
            WarmSpeech::startup(&profile, config)
        } else {
            None
        };
        let echo = Launch::detect().is_ok_and(|i| use_tinyasr(i.packaged))
        .then(|| echo::Bridge::create().ok())
        .flatten();
        Self {
            echo,
            profile,
            warm: Mutex::new(warm),
            active: Mutex::new(None),
            speech: Mutex::new(None),
            speech_idle: Condvar::new(),
            probe: Mutex::new(()),
            background: Mutex::new(None),
            target: Mutex::new(None),
        }
    }

    pub fn start(
        self: &Arc<Self>,
        kernel: Arc<Kernel>,
        owner: u32,
        session_id: String,
        workspace: Option<PathBuf>,
    ) -> Result<(), String> {
        let background = self.background.lock().unwrap();
        if background
            .as_ref()
            .is_some_and(|listener| listener.running())
        {
            return Err("Фоновое распознавание уже слушает микрофон.".into());
        }
        let session = kernel.session(vera_core::SessionAction::Get {
            session_id: session_id.clone(),
        })?;
        if session["session"]["archived"].as_bool() == Some(true) {
            return Err("Сначала восстановите чат из архива.".into());
        }
        let _probe = self
            .probe
            .try_lock()
            .map_err(|_| "Проверка микрофона ещё выполняется.")?;
        let mut active = self.active.lock().unwrap();
        if active.is_some() {
            return Err("Предыдущий голосовой ввод ещё завершает работу.".into());
        }
        let config = kernel.profile(vera_core::ProfileAction::Config)?;
        if config
            .pointer("/audio/voice_enabled")
            .and_then(Value::as_bool)
            == Some(false)
        {
            return Err("Голосовой ввод выключен в настройках Vera.".into());
        }
        let install = Launch::detect().map_err(crate::err)?;
        let settings = Settings::new(install, &config, &self.profile)?;
        self.stop_speech(None);
        let stop = Arc::new(AtomicBool::new(false));
        *active = Some(Capture {
            owner,
            stop: stop.clone(),
        });
        kernel.set_voice_status(VoicePhase::OpeningAudio, None);
        let voice = self.clone();
        let status = kernel.clone();
        if let Err(error) = thread::Builder::new()
            .name("vera-voice".into())
            .spawn(move || {
                let result = if voice.wait_for_speaker() {
                    voice.prepare_voice_input(config);
                    supervise_worker(
                        &settings,
                        &stop,
                        Duration::from_secs(55),
                        |phase| kernel.set_voice_status(phase.into(), None),
                        |update| {
                            if let RecognitionUpdate::Partial(text) = update {
                                kernel.voice_partial(owner, &session_id, text);
                            }
                        },
                        None,
                        None,
                    )
                } else {
                    Err((
                        Phase::Audio,
                        "Устройство вывода ещё завершает воспроизведение.".into(),
                    ))
                };
                let mut active = voice.active.lock().unwrap();
                kernel.voice_partial(owner, &session_id, String::new());
                *active = None;
                match result {
                    Err((phase, error)) if !stop.load(Ordering::Acquire) => {
                        kernel.set_voice_status(phase.into(), Some(error));
                        return;
                    }
                    _ => kernel.set_voice_status(VoicePhase::Idle, None),
                }
                if stop.load(Ordering::Acquire) {
                    return;
                }
                match result {
                    Ok(Some(Report::Transcript(text)))
                        if alarm_command(&text) && kernel.stop_timer_alarm() => {}
                    Ok(Some(Report::Transcript(text))) if stop_phrase(&text) => {
                        let notice = if kernel.cancel_session_turn(&session_id) {
                            "Голосовая команда остановила ответ."
                        } else {
                            "В этом чате нет выполняемого запроса."
                        };
                        kernel.voice_notice(session_id, notice.into());
                    }
                    Ok(Some(Report::Transcript(text))) => {
                        let request = Request {
                            task_id: format!("voice-{:016x}", rand::random::<u64>()),
                            session_id: session_id.clone(),
                            text,
                            workspace,
                            attachment_id: None,
                            thinking_level: Default::default(),
                            voice_input: true,
                            background_voice: false,
                        };
                        if let Err(error) = kernel.submit(request) {
                            kernel.voice_notice(session_id, error);
                        }
                    }
                    Ok(Some(Report::Notice(text))) => kernel.voice_notice(session_id, text),
                    _ => {}
                }
            })
        {
            *active = None;
            status.set_voice_status(
                VoicePhase::OpeningAudio,
                Some("Не удалось запустить голосовой ввод.".into()),
            );
            return Err(crate::err(error));
        }
        Ok(())
    }

    pub fn stop(&self, owner: Option<u32>) {
        self.stop_speech(owner);
        if let Some(active) = self.active.lock().unwrap().as_ref() {
            if owner.is_none_or(|id| id == active.owner) {
                active.stop.store(true, Ordering::Release);
            }
        }
    }

    pub fn stop_speech(&self, owner: Option<u32>) {
        if let Some(active) = self.speech.lock().unwrap().as_ref() {
            if owner.is_none() || owner == active.owner {
                active.stop.store(true, Ordering::Release);
                if let Some(bridge) = &self.echo {
                    bridge.cancel(active.epoch);
                }
            }
        }
    }

    // Serialize policy changes with checkout and return of the idle process.
    fn prepare_voice_input(self: &Arc<Self>, config: Value) {
        if playback::economy(&config) || speech_disabled(&config) {
            return;
        }
        let speech = self.speech.lock().unwrap();
        if speech.is_some() {
            return;
        }
        let mut slot = self.warm.lock().unwrap();
        if let Some(idle) = slot.as_mut() {
            // A capture near the expiry boundary must keep the existing worker.
            idle.since = Instant::now();
            idle.timer = None;
        } else {
            *slot = WarmSpeech::startup(&self.profile, config.clone());
        }
        drop(slot);
        self.apply_cache_policy(&config);
    }

    pub fn update_speech_cache(self: &Arc<Self>, config: &Value) {
        let _speech = self.speech.lock().unwrap();
        self.apply_cache_policy(config);
    }

    fn apply_cache_policy(self: &Arc<Self>, config: &Value) {
        let mut slot = self.warm.lock().unwrap();
        let Some(idle) = slot.as_mut() else { return };
        if speech_disabled(config) {
            *slot = None;
            return;
        }
        let Some(timeout) = speech_idle_timeout(config) else {
            idle.timer = None;
            return;
        };
        if idle.timer.as_ref().is_some_and(|(limit, _)| *limit == timeout) {
            return;
        }
        let since = idle.since;
        let remaining = timeout.saturating_sub(since.elapsed());
        let (cancel, wait) = sync_channel(0);
        idle.timer = Some((timeout, cancel));
        let voice = Arc::downgrade(self);
        if remaining.is_zero()
            || thread::Builder::new()
                .name("vera-tts-idle".into())
                .spawn(move || {
                    if matches!(wait.recv_timeout(remaining), Err(RecvTimeoutError::Timeout)) {
                        if let Some(voice) = voice.upgrade() {
                            let mut slot = voice.warm.lock().unwrap();
                            if slot
                                .as_ref()
                                .is_some_and(|w| w.since == since && w.timer.as_ref().is_some_and(|(limit, _)| *limit == timeout))
                            {
                                *slot = None;
                            }
                        }
                    }
                })
                .is_err()
        {
            *slot = None;
        }
    }

    pub fn unload_speech(&self) {
        let active = self.speech.lock().unwrap();
        if let Some(active) = active.as_ref() {
            active.unload.store(true, Ordering::Release);
            active.stop.store(true, Ordering::Release);
            if let Some(bridge) = &self.echo {
                bridge.cancel(active.epoch);
            }
        }
        self.warm.lock().unwrap().take();
    }

    fn wait_for_speaker(&self) -> bool {
        let (speech, _) = self
            .speech_idle
            .wait_timeout_while(
                self.speech.lock().unwrap(),
                Duration::from_secs(2),
                |speech| speech.is_some(),
            )
            .unwrap();
        speech.is_none()
    }

    pub fn play(
        self: &Arc<Self>,
        kernel: Arc<Kernel>,
        owner: Option<u32>,
        reply: SpeechReply,
    ) -> Result<(), String> {
        self.start_playback(
            kernel,
            owner,
            reply.session_id,
            reply.text,
            reply.voice_input,
            None,
        )?;
        Ok(())
    }

    pub(super) fn prepare_reply(
        self: &Arc<Self>,
        kernel: Arc<Kernel>,
        owner: Option<u32>,
        session: String,
        task: String,
    ) -> Result<Option<ReplyStream>, String> {
        self.start_playback(kernel, owner, session, String::new(), true, Some(task))
    }

    fn start_playback(
        self: &Arc<Self>,
        kernel: Arc<Kernel>,
        owner: Option<u32>,
        session_id: String,
        text: String,
        voice_input: bool,
        task: Option<String>,
    ) -> Result<Option<ReplyStream>, String> {
        let config = kernel.profile(vera_core::ProfileAction::Config)?;
        let mode = config
            .pointer("/tts/speak_responses")
            .and_then(Value::as_str);
        if config
            .pointer("/audio/voice_enabled")
            .and_then(Value::as_bool)
            == Some(false)
            || mode == Some("off")
            || (mode != Some("all") && !voice_input)
        {
            return Ok(None);
        }
        let Ok(_probe) = self.probe.try_lock() else {
            return Ok(None);
        };
        let capture = self.active.lock().unwrap();
        let mut speech = self.speech.lock().unwrap();
        if capture.is_some() || speech.is_some() {
            return Ok(None);
        }
        let install = Launch::detect().map_err(crate::err)?;
        let mut playback = playback::Settings::new(&install, &self.profile, &config, text);
        if playback.muted() {
            return Ok(None);
        }
        let (sender, input) = if task.is_some() {
            let (sender, input) = sync_channel(2);
            (Some(sender), Some(input))
        } else {
            (None, None)
        };
        playback.streaming = input.is_some();
        let mut settings = Settings::new(install, &config, &self.profile)?;
        let key = playback.key();
        let cached = self.warm.lock().unwrap().take().map(|idle| idle.worker);
        settings.source = Source::Speech(playback);
        let stop = Arc::new(AtomicBool::new(false));
        let unload = Arc::new(AtomicBool::new(false));
        let epoch = rand::random::<u64>().max(1);
        if let Some(bridge) = &self.echo {
            settings.echo = Some(bridge.name().into());
            settings.speech_epoch = epoch;
            bridge.begin(epoch);
        }
        *speech = Some(Speech {
            epoch,
            unload: unload.clone(),
            owner,
            session_id,
            stop: stop.clone(),
        });
        kernel.set_speech_status(SpeechPhase::Synthesizing);
        let voice = self.clone();
        let worker_stop = stop.clone();
        if let Err(error) = thread::Builder::new()
            .name("vera-speech".into())
            .spawn(move || {
                let mut reusable = cached.and_then(|worker| worker.take_for(&key, &worker_stop));
                let mut pending = task;
                let result = supervise_worker(
                    &settings,
                    &worker_stop,
                    Duration::from_secs(150),
                    |phase| {
                        if matches!(phase, Phase::Playing) {
                            kernel.set_speech_status(SpeechPhase::Playing);
                            if let Some(task) = pending.take() {
                                kernel.release_speech_text(task);
                            }
                        }
                    },
                    |_| {},
                    input,
                    Some((&mut reusable, &unload)),
                );
                let mut active = voice.speech.lock().unwrap();
                if !unload.load(Ordering::Acquire) {
                    if let (Some(worker), Ok(config)) =
                        (reusable, kernel.profile(vera_core::ProfileAction::Config))
                    {
                        *voice.warm.lock().unwrap() = Some(WarmSpeech {
                            worker: Cached::Ready(key, worker),
                            since: Instant::now(),
                            timer: None,
                        });
                        voice.apply_cache_policy(&config);
                    }
                }
                if let Some(bridge) = &voice.echo {
                    bridge.end(epoch);
                }
                *active = None;
                voice.speech_idle.notify_all();
                let status = match result {
                    Err((_, error)) if !worker_stop.load(Ordering::Acquire) => {
                        SpeechPhase::Error(error)
                    }
                    _ => SpeechPhase::Idle,
                };
                kernel.set_speech_status(status);
                if let Some(task) = pending {
                    kernel.release_speech_text(task);
                }
            })
        {
            if let Some(bridge) = &self.echo {
                bridge.end(epoch);
            }
            *speech = None;
            self.speech_idle.notify_all();
            return Err(crate::err(error));
        }
        Ok(sender.map(|sender| ReplyStream { sender, stop }))
    }

    pub fn select_input(
        self: &Arc<Self>,
        kernel: Arc<Kernel>,
        device: Option<Device>,
    ) -> Result<Value, String> {
        let _probe = self
            .probe
            .try_lock()
            .map_err(|_| "Проверка аудиоустройства уже выполняется.")?;
        let config = kernel.profile(vera_core::ProfileAction::Config)?;
        let previous =
            serde_json::from_value::<Device>(config["audio"]["input_device"].clone()).ok();
        if device == previous {
            return Ok(serde_json::json!({"active": device}));
        }
        if self.active.lock().unwrap().is_some() {
            return Err("Остановите голосовой ввод перед сменой микрофона.".into());
        }
        if let Some(selected) = &device {
            let install = Launch::detect().map_err(crate::err)?;
            let mut settings = Settings::new(install, &config, &self.profile)?;
            settings.source = Source::ValidateInput;
            settings.device = Some(selected.clone());
            let result = supervise(
                &settings,
                &AtomicBool::new(false),
                Duration::from_secs(8),
                |_| {},
            )
            .map_err(|(_, error)| error)?;
            if !matches!(result, Some(Report::InputValidated)) {
                return Err("Не удалось запустить выбранный микрофон.".into());
            }
        }
        let result = kernel.profile(vera_core::ProfileAction::UpdateAudioDevice {
            device,
            output: false,
        })?;
        if let Err(message) = self.configure_background(kernel.clone()) {
            kernel.set_background_voice_status(VoicePhase::OpeningAudio, Some(message));
        }
        Ok(result)
    }

    pub fn inspect(&self, kernel: &Kernel, probe: bool, output: bool) -> Result<Value, String> {
        let _probe = if probe {
            if !output
                && self
                    .background
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|listener| listener.running())
            {
                return Err("Сначала выключите фоновую активацию для проверки микрофона.".into());
            }
            let guard = self
                .probe
                .try_lock()
                .map_err(|_| "Проверка микрофона ещё выполняется.")?;
            if self.active.lock().unwrap().is_some() || self.speech.lock().unwrap().is_some() {
                return Err(
                    "Остановите голосовой ввод или озвучивание и повторите проверку.".into(),
                );
            }
            Some(guard)
        } else {
            None
        };
        let config = kernel.profile(vera_core::ProfileAction::Config)?;
        let install = Launch::detect().map_err(crate::err)?;
        let test_audio = (probe && output).then(|| {
            playback::Settings::new(
                &install,
                &self.profile,
                &config,
                "Проверка звука. Я Вера.".into(),
            )
        });
        let mut settings = Settings::new(install, &config, &self.profile)?;
        settings.source = if let Some(playback) = test_audio {
            if playback.muted() {
                return Err("Громкость синтеза установлена на 0%.".into());
            }
            // The one-shot device check must not load a second copy of the models.
            self.warm.lock().unwrap().take();
            Source::Speech(playback)
        } else if probe {
            Source::Probe
        } else {
            Source::Devices
        };
        match supervise(
            &settings,
            &AtomicBool::new(false),
            Duration::from_secs(if output { 40 } else { 8 }),
            |_| {},
        )
        .map_err(|(_, error)| error)?
        {
            Some(Report::Devices {
                inputs,
                active,
                outputs,
                active_output,
            }) => {
                let active_device = |selected: Option<Device>, active: Option<Device>| {
                    let fallback =
                        selected
                            .as_ref()
                            .zip(active.as_ref())
                            .and_then(|(selected, active)| {
                                (selected.name.to_lowercase() != active.name.to_lowercase()
                                    || selected.host_api.to_lowercase()
                                        != active.host_api.to_lowercase())
                                .then_some(
                                    "Выбранное устройство недоступно. Используется системное.",
                                )
                            });
                    active.map(|active| serde_json::json!({
                        "name": active.name, "host_api": active.host_api, "fallback_reason": fallback,
                    }))
                };
                Ok(serde_json::json!({
                    "inputs": inputs, "outputs": outputs, "active": {
                        "input": active_device(settings.device, active),
                        "output": active_device(settings.output_device, active_output),
                    }
                }))
            }
            Some(Report::Signal { rate, peak }) => Ok(serde_json::json!({
                "sample_rate": rate, "peak": peak, "signal_detected": peak >= 0.01,
            })),
            Some(Report::Spoken) => Ok(serde_json::json!({"played": true})),
            _ => Err("Не удалось проверить аудиоустройство.".into()),
        }
    }
}

fn activation_word(config: &Value, english: bool) -> String {
    let name = config["activation_word"]
        .as_str()
        .unwrap_or("Вера")
        .trim()
        .to_lowercase();
    if english && name == "вера" {
        "vera".into()
    } else {
        name
    }
}

fn alarm_command(text: &str) -> bool {
    let normalized = text.split(voice_separator).filter(|s| !s.is_empty())
        .collect::<Vec<_>>().join(" ").to_lowercase();
    matches!(normalized.as_str(), "стоп" | "стоп таймер" | "stop" | "stop timer" | "stop the timer")
}

fn stop_phrase(text: &str) -> bool {
    let text = text
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();
    matches!(
        text.as_str(),
        "стоп"
            | "хватит"
            | "стой"
            | "подожди"
            | "погоди"
            | "останови речь"
            | "остановись"
            | "останови"
            | "тихо"
            | "замолчи"
            | "выключи"
            | "отключи"
            | "stop"
            | "stop talking"
            | "wait"
            | "hold on"
            | "be quiet"
            | "enough"
    )
}

fn supervise(
    settings: &Settings,
    stop: &AtomicBool,
    timeout: Duration,
    status: impl FnMut(Phase),
) -> Result<Option<Report>, (Phase, String)> {
    supervise_worker(settings, stop, timeout, status, |_| {}, None, None)
}

fn supervise_worker(
    settings: &Settings,
    stop: &AtomicBool,
    timeout: Duration,
    mut status: impl FnMut(Phase),
    mut speech_event: impl FnMut(RecognitionUpdate),
    input: Option<Receiver<String>>,
    reuse: Option<(&mut Option<Worker>, &AtomicBool)>,
) -> Result<Option<Report>, (Phase, String)> {
    let fail = |error| (Phase::Audio, error);
    if stop.load(Ordering::Acquire) {
        return Ok(None);
    }
    let bytes = serde_json::to_vec(settings).map_err(|error| fail(crate::err(error)))?;
    if bytes.len() as u64 >= MAX_LINE {
        return Err(fail("Настройки голосового ввода слишком длинные.".into()));
    }
    let persistent = reuse.is_some();
    let (mut slot, unload) = match reuse {
        Some((slot, unload)) => (Some(slot), Some(unload)),
        None => (None, None),
    };
    let previous = slot.as_mut().and_then(|slot| slot.take());
    let Worker { job, mut child } = if let Some(worker) =
        previous.and_then(|mut w| matches!(w.child.try_wait(), Ok(None)).then_some(w))
    {
        worker
    } else {
        let job = Job::new().map_err(|error| fail(crate::err(error)))?;
        let mut child =
            Command::new(std::env::current_exe().map_err(|error| fail(crate::err(error)))?)
                .arg(WORKER_ARG)
                .args(persistent.then_some("--keep-tts"))
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|error| fail(crate::err(error)))?;
        if let Err(error) = job.assign(&child) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(fail(crate::err(error)));
        }
        Worker { job, child }
    };
    let mut job = Some(job);
    let mut pipe_in = child.stdin.take().unwrap();
    let mut pipe_out = child.stdout.take().unwrap();
    let result = (|| {
        let stdin = &mut pipe_in;
        let mut stdout = BufReader::new(&mut pipe_out);
        let (send, receive) = sync_channel(8);
        stdin
            .write_all(&bytes)
            .and_then(|()| stdin.write_all(b"\n"))
            .map_err(|error| fail(crate::err(error)))?;
        let (finish, command) = sync_channel(1);
        let interested = std::thread::scope(|scope| {
            let writer =
                (persistent && !matches!(settings.source, Source::Preload(_))).then(|| {
                    scope.spawn(move || -> std::io::Result<()> {
                        let mut stdin = BufWriter::new(stdin);
                        if let Some(input) = input {
                            loop {
                                if let Ok(done) = command.try_recv() {
                                    return stdin
                                        .write_all(if done { b"true\n" } else { b"false\n" })
                                        .and_then(|_| stdin.flush());
                                }
                                match input.recv_timeout(Duration::from_millis(8)) {
                                    Ok(text) => {
                                        serde_json::to_writer(&mut stdin, &text)?;
                                        stdin.write_all(b"\n")?;
                                        stdin.flush()?;
                                    }
                                    Err(RecvTimeoutError::Timeout) => {}
                                    Err(RecvTimeoutError::Disconnected) => {
                                        stdin.write_all(b"null\n")?;
                                        stdin.flush()?;
                                        break;
                                    }
                                }
                            }
                        }
                        if let Ok(done) = command.recv() {
                            stdin.write_all(if done { b"true\n" } else { b"false\n" })?;
                            stdin.flush()?;
                        }
                        Ok(())
                    })
                });
            let reader = scope.spawn(move || {
                let mut line = Vec::new();
                loop {
                    line.clear();
                    match (&mut stdout).take(MAX_LINE).read_until(b'\n', &mut line) {
                        Ok(n) if n != 0 && (n as u64) < MAX_LINE => {}
                        _ => return,
                    }
                    if let Some(report) = line
                        .strip_prefix(PREFIX.as_bytes())
                        .and_then(|json| serde_json::from_slice::<Report>(json).ok())
                    {
                        let finished = matches!(report, Report::Spoken);
                        if send.send(report).is_err() || finished {
                            return;
                        }
                    }
                }
            });
            let mut deadline = Instant::now() + timeout;
            let mut cancelling = false;
            let poll = Duration::from_millis(if persistent { 8 } else { 80 });
            let mut phase = Phase::Audio;
            let result = loop {
                if stop.load(Ordering::Acquire) {
                    if !persistent || unload.is_some_and(|flag| flag.load(Ordering::Acquire)) {
                        break Ok(None);
                    }
                    if !cancelling {
                        cancelling = true;
                        deadline = Instant::now() + Duration::from_millis(1500);
                        let _ = finish.send(false);
                    }
                }
                let listening =
                    settings.background && matches!(phase, Phase::WakeIdle | Phase::WakeCommand);
                if !listening && Instant::now() >= deadline {
                    break Err((phase, "Голосовая операция превысила время ожидания.".into()));
                }
                match receive.recv_timeout(poll) {
                    Ok(Report::Phase(next)) => {
                        phase = next;
                        if !stop.load(Ordering::Acquire) {
                            status(phase);
                        }
                    }
                    Ok(Report::Partial(text)) => {
                        if !settings.background
                            && matches!(phase, Phase::Capture)
                            && text.len() <= MAX_TEXT
                            && !stop.load(Ordering::Acquire)
                        {
                            speech_event(RecognitionUpdate::Partial(text));
                        }
                    }
                    Ok(Report::PrepareSpeech) if settings.background => {
                        if !stop.load(Ordering::Acquire) {
                            speech_event(RecognitionUpdate::PrepareSpeech);
                        }
                    }
                    Ok(Report::SilenceAlarm) if settings.background => {
                        if !stop.load(Ordering::Acquire) {
                            speech_event(RecognitionUpdate::SilenceAlarm);
                        }
                    }
                    Ok(Report::Interrupt { epoch }) if settings.background => {
                        if !stop.load(Ordering::Acquire) {
                            speech_event(RecognitionUpdate::Interrupt { epoch });
                        }
                    }
                    Ok(Report::Heard { text, addressed }) if settings.background => {
                        if !stop.load(Ordering::Acquire) {
                            speech_event(RecognitionUpdate::Heard { text, addressed });
                        }
                    }
                    Ok(Report::Error(phase, error)) => break Err((phase, error)),
                    Ok(report) => break Ok(Some(report)),
                    Err(RecvTimeoutError::Disconnected) => {
                        let code = child
                            .try_wait()
                            .ok()
                            .flatten()
                            .and_then(|status| status.code());
                        let message = code.map_or_else(
                            || "Голосовой процесс аварийно завершился.".to_owned(),
                            |code| {
                                format!(
                                    "Голосовой процесс завершился с кодом 0x{:08X}.",
                                    code as u32
                                )
                            },
                        );
                        break Err((phase, message));
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                }
            };
            if persistent && !cancelling {
                let _ = finish.send(matches!(result, Ok(Some(Report::Spoken))));
            }
            drop(finish);
            drop(receive);
            if !persistent || !matches!(result, Ok(Some(Report::Spoken))) {
                drop(job.take());
            }
            let _ = reader.join();
            if let Some(writer) = writer {
                if !matches!(writer.join(), Ok(Ok(())))
                    && matches!(result, Ok(Some(Report::Spoken)))
                {
                    return Ok(None);
                }
            }
            result
        });
        interested
    })();
    if let (Some(slot), Ok(Some(Report::Spoken))) = (slot, &result) {
        child.stdin = Some(pipe_in);
        child.stdout = Some(pipe_out);
        *slot = Some(Worker {
            job: job.take().unwrap(),
            child,
        });
    } else {
        drop(job);
        let _ = child.wait();
    }
    result
}

fn route_phrase<'a>(text: &'a str, activation: &str) -> (&'a str, bool) {
    let text = text.trim();
    if !activation.is_empty() {
        for (index, _) in text
            .char_indices()
            .filter(|(_, c)| voice_separator(*c))
            .chain(std::iter::once((text.len(), '\0')))
        {
            let prefix = text[..index].to_lowercase();
            // The default name has two spellings; never create aliases for custom names.
            if prefix == activation
                || (matches!(activation, "вера" | "vera")
                    && matches!(prefix.as_str(), "вера" | "vera"))
            {
                return (text[index..].trim_start_matches(voice_separator), true);
            }
        }
    }
    (text, false)
}

fn voice_separator(c: char) -> bool {
    c.is_whitespace() || matches!(c, ',' | '!' | '.' | '?' | ':' | ';' | '-' | '–' | '—')
}

fn utterance(text: String, activation: &str) -> Report {
    let (text, _) = route_phrase(&text, activation);
    if text.is_empty() {
        Report::Notice("Речь не распознана. Попробуйте ещё раз.".into())
    } else if text.len() > MAX_TEXT {
        Report::Notice("Фраза слишком длинная. Скажите её по частям.".into())
    } else {
        Report::Transcript(text.to_owned())
    }
}

#[derive(Default)]
struct Partial {
    last: String,
    at: Option<Instant>,
}
impl Partial {
    // Replace the visible draft only on change. Never report ambient background speech.
    fn show(
        &mut self,
        decoder: &asr::Decoder,
        out: &mut impl Write,
    ) -> Result<(), (Phase, String)> {
        if self
            .at
            .is_some_and(|t| t.elapsed() < Duration::from_millis(100))
        {
            return Ok(());
        }
        self.at = Some(Instant::now());
        let text = decoder.text();
        if self.last != text && text.len() <= MAX_TEXT {
            report(out, &Report::Partial(text.clone()))
                .map_err(|e| (Phase::Capture, crate::err(e)))?;
            self.last = text;
        }
        Ok(())
    }
}
fn capture(settings: &Settings, out: &mut impl Write) -> Result<Report, (Phase, String)> {
    if matches!(settings.source, Source::Devices) {
        let [(inputs, active), (outputs, active_output)] = audio::devices(
            &settings.portaudio,
            settings.device.as_ref(),
            settings.output_device.as_ref(),
        )
        .map_err(|error| (Phase::Audio, error))?;
        return Ok(Report::Devices {
            inputs,
            active,
            outputs,
            active_output,
        });
    }
    #[cfg(feature = "desktop-smoke")]
    {
        match &settings.source {
            Source::Missing => {
                return Err((Phase::Audio, "Windows не нашла доступный микрофон.".into()))
            }
            Source::Wave(path) => return wave::transcribe(settings, path, out),
            Source::WakeWave(path) => return wave::listen(settings, path, out),
            _ => {}
        }
    }
    let validate = matches!(settings.source, Source::ValidateInput);
    let mic = audio::Microphone::open(
        &settings.portaudio,
        settings.device.as_ref(),
        validate,
        settings.experiment.is_some() && !validate && !matches!(settings.source, Source::Probe),
    )
    .map_err(|error| (Phase::Audio, error))?;
    if validate {
        mic.start().map_err(|error| (Phase::Audio, error))?;
        return Ok(Report::InputValidated);
    }
    if matches!(settings.source, Source::Probe) {
        mic.start().map_err(|error| (Phase::Audio, error))?;
        let first = first_packet(&mic).map_err(|error| (Phase::Audio, error))?;
        let peak = |block: &audio::Block| {
            block
                .samples()
                .iter()
                .fold(0.0_f32, |peak, sample| peak.max(sample.abs()))
        };
        let mut maximum = peak(&first);
        let until = Instant::now() + Duration::from_secs(2);
        while Instant::now() < until {
            if let Some(block) = mic.receive().map_err(|error| (Phase::Audio, error))? {
                maximum = maximum.max(peak(&block));
            }
        }
        return Ok(Report::Signal {
            rate: mic.rate,
            peak: maximum.min(1.0),
        });
    }
    phase(out, Phase::Model)?;
    let mut decoder = asr::Decoder::open(settings).map_err(|error| (Phase::Model, error))?;
    phase(out, Phase::FirstPacket)?;
    mic.start().map_err(|error| (Phase::FirstPacket, error))?;
    let packet = first_packet(&mic).map_err(|error| (Phase::FirstPacket, error))?;
    #[cfg(feature = "desktop-smoke")]
    if matches!(settings.source, Source::Disconnect) {
        phase(out, Phase::Capture)?;
        return Err((Phase::Capture, "Микрофон отключён или остановился.".into()));
    }
    if settings.background {
        return background::listen(settings, &mic, &mut decoder, packet, out);
    }
    decoder
        .push(mic.rate, packet.samples())
        .map_err(|e| (Phase::Capture, e))?;
    phase(out, Phase::Capture)?;
    let deadline = Instant::now() + CAPTURE_TIME;
    let mut last_packet = Instant::now();
    let mut after_wake = None;
    let mut partial = Partial::default();
    while Instant::now() < deadline {
        if after_wake.is_some_and(|until| Instant::now() >= until) {
            if decoder.text().is_empty() {
                return Ok(Report::Notice(
                    "После обращения фраза не прозвучала.".into(),
                ));
            }
            after_wake = None;
        }
        let packet = mic.receive().map_err(|error| (Phase::Capture, error))?;
        if let Some(packet) = packet {
            last_packet = Instant::now();
            decoder
                .push(mic.rate, packet.samples())
                .map_err(|e| (Phase::Capture, e))?;
            partial.show(&decoder, out)?;
            if decoder.endpoint() {
                let text = decoder.text();
                let (phrase, woke) = route_phrase(&text, &settings.activation);
                if !phrase.is_empty() {
                    return Ok(utterance(text, &settings.activation));
                }
                if woke {
                    after_wake = Some(Instant::now() + settings.silence);
                }
                decoder.reset().map_err(|e| (Phase::Capture, e))?;
            }
        } else if last_packet.elapsed() >= AUDIO_TIMEOUT {
            return Err((
                Phase::Capture,
                "Микрофон перестал передавать звуковые данные.".into(),
            ));
        }
    }
    if settings.model.endpoint && !decoder.text().is_empty() {
        return Ok(Report::Notice(
            "Фраза не завершилась за 30 секунд. Повторите её по частям.".into(),
        ));
    }
    decoder
        .push(mic.rate, &vec![0.0; mic.rate as usize / 4])
        .map_err(|e| (Phase::Capture, e))?;
    decoder.finish().map_err(|e| (Phase::Capture, e))?;
    Ok(utterance(decoder.text(), &settings.activation))
}

fn first_packet(mic: &audio::Microphone) -> Result<audio::Block, String> {
    let start = Instant::now();
    while start.elapsed() < AUDIO_TIMEOUT {
        if let Some(packet) = mic.receive()? {
            return Ok(packet);
        }
    }
    Err("Микрофон не передал звуковые данные.".into())
}

fn phase(out: &mut impl Write, phase: Phase) -> Result<(), (Phase, String)> {
    report(out, &Report::Phase(phase)).map_err(|error| (phase, crate::err(error)))
}

fn report(output: &mut impl Write, report: &Report) -> std::io::Result<()> {
    // The DLL may write diagnostics to stdout. Only framed lines belong to Vera.
    let payload = serde_json::to_string(report)?;
    writeln!(output, "{PREFIX}{payload}")?;
    output.flush()
}

pub fn worker_requested() -> bool {
    std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == WORKER_ARG)
}

pub fn worker() -> i32 {
    let mut out = BufWriter::new(std::io::stdout());
    let persistent = std::env::args_os()
        .nth(2)
        .is_some_and(|arg| arg == "--keep-tts");
    let mut engine = None;
    loop {
        let mut input = Vec::new();
        let read = std::io::stdin()
            .lock()
            .take(MAX_LINE)
            .read_until(b'\n', &mut input);
        if matches!(read, Ok(0)) {
            return 0;
        }
        let mut listener = None;
        let result = read
            .map_err(|error| (Phase::Audio, crate::err(error)))
            .and_then(|_| {
                serde_json::from_slice::<Settings>(&input)
                    .map_err(|error| (Phase::Audio, crate::err(error)))
            })
            .and_then(|settings| match &settings.source {
                Source::Preload(playback) if persistent && engine.is_none() => {
                    engine = Some(
                        playback
                            .preload()
                            .map_err(|error| (Phase::Synthesizing, error))?,
                    );
                    Ok(Report::Spoken)
                }
                Source::Speech(playback) => {
                    phase(&mut out, Phase::Synthesizing)?;
                    playback
                        .speak(
                            &settings.portaudio,
                            settings.output_device.as_ref(),
                            &mut out,
                            &mut engine,
                            persistent,
                            &mut listener,
                            settings.echo.as_deref(),
                            settings.speech_epoch,
                        )
                        .map_err(|error| (Phase::Synthesizing, error))
                }
                _ if persistent => Err((Phase::Audio, "Ожидался запрос озвучивания.".into())),
                _ => capture(&settings, &mut out),
            });
        let result = result.unwrap_or_else(|(phase, error)| Report::Error(phase, error));
        if report(&mut out, &result).is_err() {
            return 1;
        }
        if !persistent || !matches!(result, Report::Spoken) {
            return 0;
        }
        if let Some(listener) = listener {
            if !matches!(listener.join(), Ok(Ok(()))) {
                return 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speech_cache_tracks_usage_and_mode() {
        let config = serde_json::json!({});
        assert!(!always_speak(&config));
        assert_eq!(speech_idle_timeout(&config), Some(Duration::from_secs(180)));
        let mut all = serde_json::json!({"tts":{"speak_responses":"all"}});
        assert!(always_speak(&all));
        assert_eq!(speech_idle_timeout(&all), None);
        all["ui"] = serde_json::json!({"performance_mode":"economy"});
        assert_eq!(speech_idle_timeout(&all), Some(Duration::from_secs(60)));
    }

    #[test]
    fn startup_skips_disabled_muted_and_economy_profiles() {
        for config in [
            serde_json::json!({"audio":{"voice_enabled":false}}),
            serde_json::json!({"tts":{"speak_responses":"off"}}),
            serde_json::json!({"tts":{"volume":0}}),
            serde_json::json!({"ui":{"performance_mode":"economy"}}),
        ] {
            assert!(WarmSpeech::startup(Path::new(""), config).is_none());
        }
    }

    #[test]
    fn profile_language_selects_one_recognizer_without_changing_russian_model() {
        let root = PathBuf::from("fixture");
        let make = |config: Value| {
            Settings::new(
                Launch {
                    root: root.clone(),
                    packaged: true,
                },
                &config,
                &root,
            )
            .unwrap()
        };
        let ru = make(serde_json::json!({}));
        let en = make(serde_json::json!({"interface":{"language":"en"}}));
        assert_eq!(ru.model.encoder, root.join(MODEL).join("encoder.onnx"));
        assert_eq!(en.model.encoder, root.join(EN_MODEL).join("encoder.onnx"));
        assert_eq!(en.activation, "vera");
        assert_eq!(ru.activation, "вера");
        let configured = make(serde_json::json!({
            "interface":{"language":"en"}, "sherpa_onnx":{"model_dir":"ru-custom"},
            "sherpa_onnx_en":{"model_dir":"en-custom"}
        }));
        assert_eq!(
            configured.model.encoder,
            root.join("en-custom").join("encoder.onnx")
        );
    }

    #[test]
    fn recognizes_only_a_complete_activation_prefix_or_stop_command() {
        assert_eq!(
            route_phrase("ВЕРА, открой заметки", "вера"),
            ("открой заметки", true)
        );
        assert_eq!(route_phrase("вера", "вера"), ("", true));
        assert_eq!(
            route_phrase("веранду покрасили", "вера"),
            ("веранду покрасили", false)
        );
        assert!(stop_phrase(" Стоп! "));
        assert!(stop_phrase(" Stop! "));
        for command in ["Вера, стоп!", "Вера стоп таймер", "Вера, стоп, таймер!", "Vera stop timer"] {
            let (tail, addressed) = route_phrase(command, "вера");
            assert!(addressed && alarm_command(tail));
        }
        assert!(!alarm_command("напиши стоп таймер"));
        assert!(!alarm_command("стоп таймер на пять минут"));
        assert_eq!(
            route_phrase("Vera, open notes", "vera"),
            ("open notes", true)
        );
        assert_eq!(route_phrase("Vera, stop!", "вера"), ("stop!", true));
        assert_eq!(route_phrase("Вера, стоп!", "vera"), ("стоп!", true));
        assert_eq!(route_phrase("Vera, stop!", "нова"), ("Vera, stop!", false));
        assert_eq!(route_phrase("Veranda", "вера"), ("Veranda", false));
        assert_eq!(activation_word(&serde_json::json!({}), true), "vera");
        assert_eq!(
            activation_word(&serde_json::json!({"activation_word":"Nova"}), true),
            "nova"
        );
        assert_eq!(activation_word(&serde_json::json!({}), false), "вера");
        assert!(!stop_phrase("write the word stop"));
        assert!(!stop_phrase("Напиши слово стоп"));
    }
}
