use super::{
    asr::Decoder, audio::Microphone, phase, report, route_phrase, stop_phrase, supervise_worker,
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
        settings.echo = self.echo.as_ref().map(|b| b.name().to_owned());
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
                        |update| match update {
                            super::RecognitionUpdate::PrepareSpeech => {
                                if let Ok(config) = kernel.profile(vera_core::ProfileAction::Config) {
                                    voice.prepare_voice_input(config);
                                }
                            }
                            super::RecognitionUpdate::Heard { text, addressed } => {
                                voice.heard(&kernel, text, addressed)
                            }
                            super::RecognitionUpdate::SilenceAlarm => {
                                kernel.stop_timer_alarm();
                            }
                            super::RecognitionUpdate::Interrupt { epoch } => {
                                voice.interrupt(&kernel, epoch)
                            }
                            _ => {}
                        },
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
                    // Audio overflow/disconnect drops the contaminated segment, never submits it.
                    // Retry capture promptly; failed model/device initialization still backs off.
                    thread::park_timeout(Duration::from_secs(if matches!(phase, Phase::Capture) {
                        2
                    } else {
                        30
                    }));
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

    fn interrupt(&self, kernel: &Kernel, epoch: u64) {
        let session = {
            let speech = self.speech.lock().unwrap();
            let Some(speech) = speech.as_ref().filter(|s| s.epoch == epoch) else {
                return;
            };
            if speech.stop.swap(true, Ordering::AcqRel) {
                return;
            }
            if let Some(bridge) = &self.echo {
                bridge.cancel(epoch);
            }
            speech.session_id.clone()
        };
        // Release the speech lock before touching the kernel or emitting events.
        let _ = kernel.cancel_session_turn(&session);
        kernel.voice_notice(session, "Голосовая команда остановила ответ.".into());
    }

    fn heard(&self, kernel: &Kernel, text: String, addressed: bool) {
        if addressed && super::alarm_command(&text) && kernel.stop_timer_alarm() {
            return;
        }
        let target = self.target.lock().unwrap().clone();
        let preferred = target.as_ref().map(|target| target.session.as_str());
        // An isolated wake word interrupts the current turn and leaves the
        // recognizer listening for the next phrase. Never submit an empty turn.
        if (addressed && text.is_empty()) || stop_phrase(&text) {
            let speech = self.speech.lock().unwrap();
            // While the loudspeaker is active, only a stop addressed by name is accepted.
            if speech.is_some() && self.echo.is_some() {
                // Pilot playback may only be stopped by a matching speech epoch.
                return;
            }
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
        let stopped = self
            .speech
            .lock()
            .unwrap()
            .as_ref()
            .map(|s| s.stop.load(Ordering::Acquire));
        if stopped == Some(false) || (stopped == Some(true) && !self.wait_for_speaker()) {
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

    fn arm(&mut self, out: &mut impl Write) -> Result<(), (Phase, String)> {
        self.until = Some(Instant::now() + self.timeout);
        phase(out, Phase::WakeCommand)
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

// Both the actual PortAudio stream and paced smoke fixtures use this state machine.
// A live interruption is a control event, not a speculative user message.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Barge {
    Name,
    Stop,
}
enum AfterBarge {
    Arm,
    Command(String),
}
fn interrupt_phrase(text: &str, name: &str) -> Option<Barge> {
    let (tail, addressed) = route_phrase(text, name);
    if !addressed {
        None
    } else if tail.is_empty() {
        Some(Barge::Name)
    } else if stop_phrase(tail) {
        Some(Barge::Stop)
    } else {
        None
    }
}

pub(super) struct Stream<'a> {
    wake: Wake<'a>,
    bridge: Option<super::echo::Bridge>,
    filter: super::echo::Guard,
    converter: super::asr::Resampler,
    scratch: Vec<f32>,
    epoch: u64,
    suppressed_epoch: u64,
    candidate: Option<(Barge, usize)>,
    interrupted: Option<Barge>,
    pending: Option<(u64, Instant, AfterBarge)>,
    quiet: usize,
    voiced: usize,
    peak_energy: f32,
    segment: Instant,
    preload_sent: bool,
    preload_samples: usize,
}
impl<'a> Stream<'a> {
    pub fn new(settings: &'a Settings) -> Result<Self, (Phase, String)> {
        let bridge = settings
            .echo
            .as_deref()
            .map(super::echo::Bridge::open)
            .transpose()
            .map_err(|e| (Phase::Audio, crate::err(e)))?;
        Ok(Self {
            wake: Wake::new(settings),
            bridge,
            filter: Default::default(),
            converter: Default::default(),
            scratch: Vec::new(),
            epoch: 0,
            suppressed_epoch: 0,
            candidate: None,
            interrupted: None,
            pending: None,
            quiet: 0,
            voiced: 0,
            peak_energy: 0.,
            segment: Instant::now(),
            preload_sent: false,
            preload_samples: 0,
        })
    }
    pub fn expire(&mut self, out: &mut impl Write) -> Result<(), (Phase, String)> {
        self.flush_pending(out)?;
        self.wake.expire(out)
    }
    fn flush_pending(&mut self, out: &mut impl Write) -> Result<(), (Phase, String)> {
        let Some((epoch, when, action)) = self.pending.take() else {
            return Ok(());
        };
        let Some(bridge) = &self.bridge else {
            return Ok(());
        };
        let active = bridge.epoch();
        if (active != 0 && active != epoch) || when.elapsed() > Duration::from_millis(750) {
            return Ok(());
        }
        if !bridge.canceled(epoch) {
            self.pending = Some((epoch, when, action));
            return Ok(());
        }
        match action {
            AfterBarge::Arm => self.wake.arm(out),
            AfterBarge::Command(text) => report(
                out,
                &Report::Heard {
                    text,
                    addressed: true,
                },
            )
            .map_err(|e| (Phase::Capture, crate::err(e))),
        }
    }
    fn clear_segment(&mut self, decoder: &mut Decoder) -> Result<(), (Phase, String)> {
        decoder.reset().map_err(|e| (Phase::Capture, e))?;
        self.candidate = None;
        self.interrupted = None;
        self.voiced = 0;
        self.quiet = 0;
        self.peak_energy = 0.;
        self.segment = Instant::now();
        self.preload_sent = false;
        self.preload_samples = 0;
        Ok(())
    }
    pub fn feed(
        &mut self,
        decoder: &mut Decoder,
        rate: i32,
        samples: &[f32],
        out: &mut impl Write,
    ) -> Result<(), (Phase, String)> {
        self.flush_pending(out)?;
        let active = self.active_epoch();
        if active != 0 && active != self.epoch {
            self.clear_segment(decoder)?;
            self.wake.until = None;
            self.pending = None;
            self.epoch = active;
            phase(out, Phase::WakeIdle)?;
        }
        let count;
        if let Some(bridge) = &self.bridge {
            self.scratch.clear();
            self.converter
                .convert(rate, samples, &mut self.scratch)
                .map_err(|e| (Phase::Capture, e))?;
            self.filter.clean(bridge, &mut self.scratch);
            count = self.scratch.len();
            let energy = self.scratch.iter().map(|v| v * v).sum::<f32>() / count.max(1) as f32;
            self.peak_energy = self.peak_energy.max(energy);
            if energy > 0.000012 {
                self.voiced = self.voiced.saturating_add(count);
            }
            // A pause after a spoken name must not need absolute silence. Use a
            // bounded relative gate for the pause only, preserving low-energy ASR.
            let pause_threshold = (self.peak_energy * 0.03).clamp(0.000012, 0.000075);
            self.quiet = if energy <= pause_threshold {
                self.quiet.saturating_add(count)
            } else {
                0
            };
            decoder
                .push(16000, &self.scratch)
                .map_err(|e| (Phase::Capture, e))?;
        } else {
            count = (samples.len() * 16000 / rate as usize).max(1);
            decoder
                .push(rate, samples)
                .map_err(|e| (Phase::Capture, e))?;
        }
        self.update(decoder, active, count, false, out)
    }
    fn active_epoch(&self) -> u64 {
        self.bridge.as_ref().map_or(0, |b| {
            let epoch = b.epoch();
            if epoch == self.suppressed_epoch || b.canceled(epoch) {
                0
            } else {
                epoch
            }
        })
    }
    fn update(
        &mut self,
        decoder: &mut Decoder,
        active: u64,
        count: usize,
        forced_end: bool,
        out: &mut impl Write,
    ) -> Result<(), (Phase, String)> {
        let endpoint = forced_end || decoder.endpoint();
        if self.epoch != 0 {
            if self.interrupted.is_none() && active == self.epoch {
                let text = decoder.text();
                let candidate = interrupt_phrase(&text, self.wake.name);
                self.candidate = match (candidate, self.candidate) {
                    (Some(kind), Some((prev, n))) if kind == prev => {
                        Some((kind, n.saturating_add(count)))
                    }
                    (Some(kind), _) => Some((kind, count)),
                    _ => None,
                };
                if let Some((kind, stable)) = self.candidate {
                    // Partial words and prefixes such as "веранда" do not qualify.
                    // A standalone name requires the beginning of a quiet boundary;
                    // a full addressed stop needs only a short stable hypothesis.
                    let stable_name = stable >= 3200 && self.quiet >= 2400;
                    let stable_stop = stable >= 1920;
                    if self.voiced >= 1920
                        && (endpoint
                            || match kind {
                                Barge::Name => stable_name,
                                Barge::Stop => stable_stop,
                            })
                    {
                        report(out, &Report::Interrupt { epoch: active })
                            .map_err(|e| (Phase::Capture, crate::err(e)))?;
                        self.interrupted = Some(kind);
                        self.suppressed_epoch = active;
                    }
                }
            }
            // Keep the decoder's current hypothesis until its real boundary,
            // so "Vera, stop" can't become a second command and "Vera" + a
            // continued request can be delivered once, after the speaker stops.
            let boundary = endpoint
                || (self.interrupted.is_some() && self.quiet >= 6400)
                || (active == 0 && self.quiet >= 6400)
                || self.segment.elapsed() >= CAPTURE_TIME;
            if boundary {
                if !endpoint && self.interrupted.is_some() {
                    decoder.finish().map_err(|e| (Phase::Capture, e))?;
                }
                let final_text = decoder.text();
                let (tail, addressed) = route_phrase(&final_text, self.wake.name);
                let woke = self.interrupted == Some(Barge::Name);
                if addressed && super::alarm_command(tail) {
                    // Barge-in already handles speech. Never submit the final stop as another turn.
                    self.wake.until = None;
                    report(out, &Report::SilenceAlarm)
                        .map_err(|e| (Phase::Capture, crate::err(e)))?;
                    phase(out, Phase::WakeIdle)?;
                } else if woke && addressed && tail.is_empty() {
                    self.pending = Some((self.epoch, Instant::now(), AfterBarge::Arm));
                    self.flush_pending(out)?;
                } else if woke && addressed && !tail.is_empty() && !stop_phrase(tail) {
                    // A final endpoint may arrive in the same packet as the
                    // interrupt. Wait asynchronously for the parent generation
                    // to acknowledge cancellation, never arm a rejected event.
                    if tail.len() <= MAX_TEXT {
                        self.pending =
                            Some((self.epoch, Instant::now(), AfterBarge::Command(tail.into())));
                        self.flush_pending(out)?;
                    }
                } else {
                    self.wake.until = None;
                    phase(out, Phase::WakeIdle)?;
                }
                self.clear_segment(decoder)?;
                self.epoch = self.active_epoch();
            }
        } else {
            self.wake.expire(out)?;
            // A partial address can warm the synthesizer but cannot submit a command.
            // Poll at most ten times per second, including on the final boundary.
            self.preload_samples += count;
            if !self.preload_sent && (endpoint || self.preload_samples >= 1600) {
                self.preload_samples = 0;
                let text = decoder.text();
                let (tail, named) = route_phrase(&text, self.wake.name);
                if (named || (self.wake.until.is_some() && !tail.is_empty()))
                    && !stop_phrase(tail) && !super::alarm_command(tail)
                {
                    report(out, &Report::PrepareSpeech)
                        .map_err(|e| (Phase::Capture, crate::err(e)))?;
                    self.preload_sent = true;
                }
            }
            if endpoint {
                self.wake.phrase(&decoder.text(), out)?;
                self.clear_segment(decoder)?;
            } else if self.segment.elapsed() >= CAPTURE_TIME {
                self.clear_segment(decoder)?;
            } else if self.wake.until.is_some() && !decoder.text().is_empty() {
                self.wake.until = Some(Instant::now() + self.wake.timeout);
            }
        }
        Ok(())
    }

    #[cfg(feature = "desktop-smoke")]
    pub fn test_finish(
        &mut self,
        decoder: &mut Decoder,
        out: &mut impl Write,
    ) -> Result<(), (Phase, String)> {
        decoder.finish().map_err(|e| (Phase::Capture, e))?;
        let active = self.active_epoch();
        self.update(decoder, active, 0, true, out)?;
        Ok(())
    }
}

pub(super) fn listen(
    settings: &Settings,
    mic: &Microphone,
    decoder: &mut Decoder,
    first: super::audio::Block,
    out: &mut impl Write,
) -> Result<Report, (Phase, String)> {
    phase(out, Phase::WakeIdle)?;
    let mut stream = Stream::new(settings)?;
    let mut last_packet = Instant::now();
    stream.feed(decoder, mic.rate, first.samples(), out)?;
    loop {
        stream.expire(out)?;
        if let Some(packet) = mic.receive().map_err(|message| (Phase::Capture, message))? {
            last_packet = Instant::now();
            stream.feed(decoder, mic.rate, packet.samples(), out)?;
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
    fn barge_in_requires_exact_address_and_stop_alias() {
        for text in ["Вера, стой!", "Vera wait", "Вера стоп"] {
            assert!(interrupt_phrase(text, "вера") == Some(Barge::Stop));
        }
        for text in ["Вера.", "Vera!"] {
            assert!(interrupt_phrase(text, "вера") == Some(Barge::Name));
        }
        for text in [
            "Стой!",
            "веранда",
            "Vera stopped",
            "Вера, открой папку",
            "Вера стой на месте",
            "Лера",
        ] {
            assert!(interrupt_phrase(text, "вера").is_none());
        }
        assert!(interrupt_phrase("Nova, stop", "nova") == Some(Barge::Stop));
        assert!(interrupt_phrase("Vera, stop", "nova").is_none());
    }

    #[test]
    fn pending_name_waits_for_matching_ack_exactly_once() {
        let parent = super::super::echo::Bridge::create().unwrap();
        let launch = Launch {
            root: PathBuf::from("."),
            packaged: false,
        };
        let mut settings =
            Settings::new(launch, &serde_json::json!({}), &PathBuf::from(".")).unwrap();
        settings.echo = Some(parent.name().into());
        let mut stream = Stream::new(&settings).unwrap();
        parent.begin(7);
        stream.pending = Some((7, Instant::now(), AfterBarge::Arm));
        let mut out = Vec::new();
        stream.flush_pending(&mut out).unwrap();
        assert!(out.is_empty());
        assert!(stream.wake.until.is_none());
        parent.cancel(7);
        stream.flush_pending(&mut out).unwrap();
        assert!(stream.wake.until.is_some());
        let once = out.len();
        stream.flush_pending(&mut out).unwrap();
        assert_eq!(out.len(), once);
        stream.pending = Some((7, Instant::now(), AfterBarge::Command("stale".into())));
        parent.begin(8);
        stream.flush_pending(&mut out).unwrap();
        assert_eq!(out.len(), once);
        assert!(stream.pending.is_none());
    }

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
