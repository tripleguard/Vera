use super::{
    audio::Microphone, phase, report, route_phrase, sherpa::Decoder, stop_phrase, supervise_worker,
    AtomicBool, Duration, Instant, Kernel, Launch, Ordering, PathBuf, Phase, Report, Request,
    Settings, Voice, VoicePhase, AUDIO_TIMEOUT, CAPTURE_TIME, MAX_TEXT,
};
use std::{
    io::Write,
    sync::Arc,
    thread::{self, JoinHandle},
};

pub(super) struct Listener {
    settings: Vec<u8>,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

impl Listener {
    pub fn running(&self) -> bool {
        !self.thread.is_finished()
    }

    fn stop(self) {
        self.stop.store(true, Ordering::Release);
        self.thread.thread().unpark();
        let _ = self.thread.join();
    }
}

#[derive(Clone)]
pub(super) struct Target {
    session: String,
    workspace: Option<PathBuf>,
}

impl Voice {
    pub fn set_target(&self, session: Option<String>, workspace: Option<PathBuf>) {
        *self.target.lock().unwrap() = session.map(|session| Target { session, workspace });
    }

    pub fn shutdown_background(&self) {
        if let Some(listener) = self.background.lock().unwrap().take() {
            listener.stop();
        }
    }

    pub fn configure_background(self: &Arc<Self>, kernel: Arc<Kernel>) -> Result<(), String> {
        let mut current = self.background.lock().unwrap();
        let config = kernel.profile(vera_core::ProfileAction::Config)?;
        let enabled = config["audio"]["wake_enabled"].as_bool() == Some(true)
            && config["audio"]["voice_enabled"].as_bool() != Some(false);
        if !enabled {
            if let Some(listener) = current.take() {
                listener.stop();
            }
            return Ok(());
        }
        let install = Launch::detect().map_err(crate::err)?;
        let mut settings = Settings::new(install, &config, &self.profile)?;
        settings.background = true;
        settings.model.endpoint = true;
        if settings.activation.is_empty() {
            if let Some(listener) = current.take() {
                listener.stop();
            }
            return Err("Укажите имя для фоновой активации.".into());
        }
        #[cfg(feature = "desktop-smoke")]
        if crate::smoke_dir().as_deref() == self.profile.parent()
            && std::env::var("VERA_SMOKE_VOICE_SOURCE").as_deref() == Ok("wake-wave")
        {
            settings.source = super::Source::WakeWave(self.profile.clone());
        }
        // A change to the output device does not reopen the input stream.
        settings.output_device = None;
        let key = serde_json::to_vec(&settings).map_err(crate::err)?;
        if current
            .as_ref()
            .is_some_and(|listener| listener.settings == key && listener.running())
        {
            return Ok(());
        }
        if let Some(listener) = current.take() {
            listener.stop();
        }
        let stop = Arc::new(AtomicBool::new(false));
        let running = stop.clone();
        let voice = self.clone();
        let thread = thread::Builder::new()
            .name("vera-wake".into())
            .spawn(move || {
                if let Some(capture) = voice.active.lock().unwrap().as_ref() {
                    capture.stop.store(true, Ordering::Release);
                }
                while voice.active.lock().unwrap().is_some() && !running.load(Ordering::Acquire) {
                    thread::park_timeout(Duration::from_millis(30));
                }
                let mut first_attempt = true;
                while !running.load(Ordering::Acquire) {
                    if first_attempt {
                        kernel.set_background_voice_status(VoicePhase::OpeningAudio, None);
                    }
                    let result = supervise_worker(
                        &settings,
                        &running,
                        Duration::from_secs(30),
                        |step| {
                            if first_attempt || matches!(step, Phase::WakeIdle | Phase::WakeCommand)
                            {
                                kernel.set_background_voice_status(step.into(), None);
                            }
                        },
                        |text, addressed| voice.heard(&kernel, text, addressed),
                        None,
                        None,
                    );
                    if running.load(Ordering::Acquire) {
                        break;
                    }
                    let (phase, message) = result.err().unwrap_or_else(|| {
                        (Phase::Audio, "Фоновое распознавание остановилось.".into())
                    });
                    kernel.set_background_voice_status(phase.into(), Some(message));
                    first_attempt = false;
                    thread::park_timeout(Duration::from_secs(30));
                }
                kernel.set_voice_status(VoicePhase::Idle, None);
            })
            .map_err(crate::err)?;
        *current = Some(Listener {
            settings: key,
            stop,
            thread,
        });
        Ok(())
    }

    fn heard(&self, kernel: &Kernel, text: String, addressed: bool) {
        let target = self.target.lock().unwrap().clone();
        let preferred = target.as_ref().map(|target| target.session.as_str());
        // An isolated wake word interrupts the current turn and leaves the
        // recognizer listening for the next phrase. Never submit an empty turn.
        if (addressed && text.is_empty()) || stop_phrase(&text) {
            let speech = self.speech.lock().unwrap();
            // While the loudspeaker is active, only a stop addressed by name is accepted.
            if speech
                .as_ref()
                .is_some_and(|speech| !speech.stop.load(Ordering::Acquire))
                && !addressed
            {
                return;
            }
            let playing_session = speech.as_ref().map(|speech| speech.session_id.clone());
            if let Some(speech) = speech.as_ref() {
                speech.stop.store(true, Ordering::Release);
            }
            drop(speech);
            let session = playing_session
                .clone()
                .or_else(|| kernel.voice_session(preferred, false).ok().flatten());
            if let Some(session_id) = session {
                if kernel.cancel_session_turn(&session_id) || playing_session.is_some() {
                    kernel.voice_notice(session_id, "Голосовая команда остановила ответ.".into());
                }
            }
            return;
        }
        if self.speech.lock().unwrap().is_some() {
            return;
        }
        let session_id = match kernel.voice_session(preferred, true) {
            Ok(Some(id)) => id,
            Err(error) if preferred.is_some() => {
                kernel.voice_notice(preferred.unwrap().into(), error);
                return;
            }
            _ => return,
        };
        let workspace = target
            .filter(|target| target.session == session_id)
            .and_then(|target| target.workspace);
        let request = Request {
            task_id: format!("voice-{:016x}", rand::random::<u64>()),
            session_id: session_id.clone(),
            text,
            workspace,
            attachment_id: None,
            thinking_level: Default::default(),
            voice_input: true,
            background_voice: true,
        };
        if let Err(message) = kernel.submit(request) {
            kernel.voice_notice(session_id, message);
        }
    }
}

pub(super) struct Wake<'a> {
    name: &'a str,
    timeout: Duration,
    until: Option<Instant>,
}

impl<'a> Wake<'a> {
    pub fn new(settings: &'a Settings) -> Self {
        Self {
            name: &settings.activation,
            timeout: settings.silence,
            until: None,
        }
    }

    pub fn expire(&mut self, out: &mut impl Write) -> Result<(), (Phase, String)> {
        if self.until.is_some_and(|until| Instant::now() >= until) {
            self.until = None;
            phase(out, Phase::WakeIdle)?;
        }
        Ok(())
    }

    pub fn phrase(&mut self, text: &str, out: &mut impl Write) -> Result<(), (Phase, String)> {
        self.expire(out)?;
        let (text, addressed) = route_phrase(text, self.name);
        if addressed && text.is_empty() {
            self.until = Some(Instant::now() + self.timeout);
            report(
                out,
                &Report::Heard {
                    text: String::new(),
                    addressed: true,
                },
            )
            .map_err(|error| (Phase::Capture, crate::err(error)))?;
            return phase(out, Phase::WakeCommand);
        }
        let awaiting_command = self.until.is_some();
        if !text.is_empty() && (addressed || awaiting_command || stop_phrase(text)) {
            if awaiting_command {
                self.until = None;
                phase(out, Phase::WakeIdle)?;
            }
            if text.len() <= MAX_TEXT {
                report(
                    out,
                    &Report::Heard {
                        text: text.into(),
                        addressed: addressed || awaiting_command,
                    },
                )
                .map_err(|error| (Phase::Capture, crate::err(error)))?;
            }
        }
        Ok(())
    }
}

pub(super) fn listen(
    settings: &Settings,
    mic: &Microphone,
    decoder: &Decoder,
    out: &mut impl Write,
) -> Result<Report, (Phase, String)> {
    phase(out, Phase::WakeIdle)?;
    let mut wake = Wake::new(settings);
    let mut last_packet = Instant::now();
    let mut segment = last_packet;
    loop {
        wake.expire(out)?;
        if let Some(packet) = mic.receive().map_err(|message| (Phase::Capture, message))? {
            last_packet = Instant::now();
            decoder.push(mic.rate, packet.samples());
            if decoder.endpoint() {
                wake.phrase(&decoder.text(), out)?;
                decoder.reset();
                segment = last_packet;
            } else {
                if segment.elapsed() >= CAPTURE_TIME {
                    decoder.reset();
                    segment = last_packet;
                } else if wake.until.is_some() && !decoder.text().is_empty() {
                    wake.until = Some(last_packet + wake.timeout);
                }
            }
        } else if last_packet.elapsed() >= AUDIO_TIMEOUT {
            return Err((
                Phase::Capture,
                "Микрофон перестал передавать звуковые данные.".into(),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ambient_speech_requires_an_exact_name_and_expired_addresses_do_not_arm_commands() {
        let mut wake = Wake {
            name: "вера",
            timeout: Duration::from_secs(2),
            until: None,
        };
        let mut out = Vec::new();
        wake.phrase("веранду покрасили", &mut out).unwrap();
        wake.phrase("Передай привет", &mut out).unwrap();
        assert!(out.is_empty());
        wake.phrase("Вера!", &mut out).unwrap();
        assert!(wake.until.is_some());
        wake.phrase("Расскажи о погоде", &mut out).unwrap();
        assert!(wake.until.is_none());
        wake.until = Some(Instant::now());
        wake.phrase("Не выполняй эту фразу", &mut out).unwrap();
        wake.phrase("Вера, стоп", &mut out).unwrap();
        let events = String::from_utf8(out).unwrap();
        assert_eq!(events.matches(r#""text":"","addressed":true"#).count(), 1);
        assert!(events.contains("Расскажи о погоде"));
        assert!(!events.contains("Не выполняй"));
        assert!(events.contains(r#""text":"стоп","addressed":true"#));
    }
}
