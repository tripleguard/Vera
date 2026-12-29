//! Local STT transport. Production stays on Sherpa; the private development worker
//! is selected explicitly and isn't found via PATH / the user's project.
use super::{sherpa, Settings};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
#[cfg(any(debug_assertions, feature = "desktop-smoke", feature = "tinyasr-package", test))]
use std::{
    io::{Read, Write},
    os::windows::process::CommandExt,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};
#[cfg(any(debug_assertions, feature = "desktop-smoke", feature = "tinyasr-package", test))]
use std::{
    os::windows::io::{AsHandle, AsRawHandle},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
#[cfg(any(debug_assertions, feature = "desktop-smoke", feature = "tinyasr-package", test))]
use windows_sys::Win32::System::Threading::{TerminateProcess, CREATE_NO_WINDOW};

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Experiment {
    pub dir: PathBuf,
    pub lang: String,
    #[serde(default)]
    pub fixed: bool,
}
pub(super) enum Decoder {
    Sherpa(sherpa::Decoder),
    #[cfg(any(debug_assertions, feature = "desktop-smoke", feature = "tinyasr-package", test))]
    Tiny(Box<Local>),
}
type Result<T> = std::result::Result<T, String>;
impl Decoder {
    pub fn open(s: &Settings) -> Result<Self> {
        #[cfg(any(debug_assertions, feature = "desktop-smoke", feature = "tinyasr-package", test))]
        if let Some(e) = &s.experiment {
            return Ok(Self::Tiny(Box::new(Local::open(
                e,
                s.model.threads,
                &s.activation,
                s.background,
            )?)));
        }
        sherpa::Decoder::open(&s.sherpa, &s.model).map(Self::Sherpa)
    }
    pub fn push(&mut self, rate: i32, x: &[f32]) -> Result<()> {
        match self {
            Self::Sherpa(d) => {
                d.push(rate, x);
                Ok(())
            }
            #[cfg(any(debug_assertions, feature = "desktop-smoke", feature = "tinyasr-package", test))]
            Self::Tiny(d) => d.push(rate, x),
        }
    }
    pub fn finish(&mut self) -> Result<()> {
        match self {
            Self::Sherpa(d) => {
                d.finish();
                Ok(())
            }
            #[cfg(any(debug_assertions, feature = "desktop-smoke", feature = "tinyasr-package", test))]
            Self::Tiny(d) => d.control(0),
        }
    }
    pub fn reset(&mut self) -> Result<()> {
        match self {
            Self::Sherpa(d) => {
                d.reset();
                Ok(())
            }
            #[cfg(any(debug_assertions, feature = "desktop-smoke", feature = "tinyasr-package", test))]
            Self::Tiny(d) => {
                d.resampler = Resampler::default();
                d.converted.clear();
                d.control(u32::MAX)
            }
        }
    }
    pub fn endpoint(&self) -> bool {
        match self {
            Self::Sherpa(d) => d.endpoint(),
            #[cfg(any(debug_assertions, feature = "desktop-smoke", feature = "tinyasr-package", test))]
            Self::Tiny(d) => d.endpoint,
        }
    }
    pub fn text(&self) -> String {
        match self {
            Self::Sherpa(d) => d.text(),
            #[cfg(any(debug_assertions, feature = "desktop-smoke", feature = "tinyasr-package", test))]
            Self::Tiny(d) => d.text.clone(),
        }
    }
}
// Time out a hung *transaction*, not an idle microphone. Cancels only our direct
// child and unblocks both pipe reads and writes even when background mode is idle.
#[cfg(any(debug_assertions, feature = "desktop-smoke", feature = "tinyasr-package", test))]
struct Watchdog {
    clock: Instant,
    deadline: Arc<AtomicU64>,
    handle: Option<thread::JoinHandle<()>>,
}
#[cfg(any(debug_assertions, feature = "desktop-smoke", feature = "tinyasr-package", test))]
impl Watchdog {
    const IDLE: u64 = u64::MAX - 1;
    const STOP: u64 = u64::MAX;
    fn new(child: &Child) -> std::io::Result<Self> {
        let h = child.as_handle().try_clone_to_owned()?;
        let clock = Instant::now();
        let deadline = Arc::new(AtomicU64::new(Self::IDLE));
        let d = deadline.clone();
        let handle = thread::Builder::new()
            .name("asr-watchdog".into())
            .spawn(move || loop {
                let until = d.load(Ordering::Acquire);
                if until == Self::STOP {
                    break;
                }
                if until != Self::IDLE
                    && clock.elapsed().as_millis() as u64 >= until
                    && d.compare_exchange(until, Self::STOP, Ordering::AcqRel, Ordering::Acquire)
                        .is_ok()
                {
                    unsafe { TerminateProcess(h.as_raw_handle().cast(), 1460) };
                    break;
                }
                thread::park_timeout(Duration::from_millis(250));
            })?;
        Ok(Self {
            clock,
            deadline,
            handle: Some(handle),
        })
    }
    fn arm(&self, ms: u64) {
        self.deadline.store(
            self.clock.elapsed().as_millis() as u64 + ms,
            Ordering::Release,
        )
    }
    fn idle(&self) {
        self.deadline.store(Self::IDLE, Ordering::Release)
    }
}
#[cfg(any(debug_assertions, feature = "desktop-smoke", feature = "tinyasr-package", test))]
impl Drop for Watchdog {
    fn drop(&mut self) {
        self.deadline.store(Self::STOP, Ordering::Release);
        if let Some(h) = self.handle.take() {
            h.thread().unpark();
            let _ = h.join();
        }
    }
}
#[cfg(any(debug_assertions, feature = "desktop-smoke", feature = "tinyasr-package", test))]
pub(super) struct Local {
    watchdog: Watchdog,
    child: Child,
    input: ChildStdin,
    out: ChildStdout,
    resampler: Resampler,
    converted: Vec<f32>,
    buf: Vec<u8>,
    text: String,
    endpoint: bool,
}
#[cfg(any(debug_assertions, feature = "desktop-smoke", feature = "tinyasr-package", test))]
impl Drop for Local {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
#[cfg(any(debug_assertions, feature = "desktop-smoke", feature = "tinyasr-package", test))]
impl Local {
    fn open(e: &Experiment, th: i32, activation: &str, background: bool) -> Result<Self> {
        // In a packaged worker never trust a helper path supplied over stdin.
        #[cfg(feature = "tinyasr-package")]
        let (program, models) = {
            let root = std::env::current_exe().map_err(crate::err)?;
            let base = root.parent().ok_or("Missing application directory")?.join("resources/backend/tinyasr");
            (base.join("vera-tinyasr-worker.exe"), base.join("models"))
        };
        #[cfg(not(feature = "tinyasr-package"))]
        let (program, models) = (e.dir.join("worker/target/release/vera-tinyasr-worker-barge.exe"), e.dir.join("models"));
        let mut child = Command::new(program)
        .arg(models)
        .arg(&e.lang)
        .arg(th.clamp(1, 2).to_string())
        .arg(if e.fixed { "fixed" } else { "auto" })
        .arg(activation)
        .arg(if background { "wake" } else { "manual" })
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("ASR worker: {e}"))?;
        let input = child.stdin.take().ok_or("ASR stdin")?;
        let out = child.stdout.take().ok_or("ASR stdout")?;
        let watchdog = match Watchdog::new(&child) {
            Ok(w) => w,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(crate::err(e));
            }
        };
        watchdog.arm(25_000);
        let mut this = Self {
            watchdog,
            child,
            input,
            out,
            resampler: Resampler::default(),
            converted: Vec::new(),
            buf: Vec::new(),
            text: String::new(),
            endpoint: false,
        };
        let mut magic = [0; 4];
        this.out
            .read_exact(&mut magic)
            .map_err(|_| "ASR could not load its local models")?;
        if &magic != b"VT01" {
            return Err("Unexpected ASR protocol".into());
        }
        this.watchdog.idle();
        Ok(this)
    }
    fn control(&mut self, n: u32) -> Result<()> {
        self.watchdog.arm(8_000);
        self.input
            .write_all(&n.to_le_bytes())
            .and_then(|_| self.input.flush())
            .map_err(crate::err)?;
        self.reply()
    }
    fn reply(&mut self) -> Result<()> {
        let mut hdr = [0; 3];
        self.out.read_exact(&mut hdr).map_err(crate::err)?;
        let n = u16::from_le_bytes([hdr[1], hdr[2]]) as usize;
        if hdr[0] > 3 || n > 16384 || (hdr[0] & 2 == 0 && n != 0) {
            return Err("Invalid ASR response".into());
        }
        self.endpoint = hdr[0] & 1 != 0;
        if hdr[0] & 2 != 0 {
            self.buf.resize(n, 0);
            self.out.read_exact(&mut self.buf).map_err(crate::err)?;
            self.text.clear();
            self.text
                .push_str(std::str::from_utf8(&self.buf).map_err(crate::err)?);
        }
        self.watchdog.idle();
        Ok(())
    }
    fn push(&mut self, rate: i32, x: &[f32]) -> Result<()> {
        self.converted.clear();
        self.resampler.convert(rate, x, &mut self.converted)?;
        // Larger chunks are only used by test fixtures/flush; live PortAudio packets remain bounded.
        for start in (0..self.converted.len()).step_by(4096) {
            let slice = &self.converted[start..(start + 4096).min(self.converted.len())];
            self.buf.clear();
            self.buf.extend((slice.len() as u32).to_le_bytes());
            for v in slice {
                self.buf.extend(v.to_le_bytes())
            }
            self.watchdog.arm(8_000);
            self.input
                .write_all(&self.buf)
                .and_then(|_| self.input.flush())
                .map_err(crate::err)?;
            self.reply()?;
        }
        Ok(())
    }
}
// 32-tap polyphase low-pass FIR. Integer phase carried across WASAPI packets;
// unlike per-packet rounding, 44.1 kHz cannot drift out of time.
#[derive(Default)]
pub(super) struct Resampler {
    rate: i32,
    hist: [f32; 32],
    pos: usize,
    phase: i32,
    coeff: Vec<[f32; 32]>,
}
impl Resampler {
    pub fn convert(&mut self, rate: i32, x: &[f32], out: &mut Vec<f32>) -> Result<()> {
        if !(8000..=192000).contains(&rate) {
            return Err("Unsupported ASR sample rate".into());
        }
        if self.rate != 0 && self.rate != rate {
            return Err("ASR sample rate changed during capture".into());
        }
        if rate == 16000 {
            self.rate = rate;
            out.extend_from_slice(x);
            return Ok(());
        }
        if self.rate == 0 {
            self.rate = rate;
            let fc = (8000.0 / rate as f64).min(0.5) * 0.92;
            for k in 0..64 {
                let mut row = [0.0; 32];
                let mut sum = 0.0;
                for (i, v) in row.iter_mut().enumerate() {
                    let t = i as f64 - 15.0 - k as f64 / 64.0;
                    let sinc = if t.abs() < 1e-10 {
                        2.0 * fc
                    } else {
                        (std::f64::consts::TAU * fc * t).sin() / (std::f64::consts::PI * t)
                    };
                    let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / 31.).cos();
                    *v = (sinc * w) as f32;
                    sum += *v
                }
                for v in &mut row {
                    *v /= sum
                }
                self.coeff.push(row);
            }
        }
        for &v in x {
            self.hist[self.pos] = v;
            self.pos = (self.pos + 1) % 32;
            self.phase += 16000;
            while self.phase >= rate {
                self.phase -= rate;
                let ix = (self.phase as usize * 64 / 16000).min(63);
                out.push(
                    self.coeff[ix]
                        .iter()
                        .enumerate()
                        .map(|(i, f)| f * self.hist[(self.pos + 31 - i) % 32])
                        .sum(),
                );
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::Resampler;
    #[test]
    fn idle_worker_is_not_killed_but_stalled_transaction_is() {
        use super::{Command, CommandExt, Watchdog, CREATE_NO_WINDOW};
        let mut child = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Start-Sleep -Seconds 8",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .unwrap();
        let w = Watchdog::new(&child).unwrap();
        w.arm(50);
        w.idle();
        std::thread::sleep(std::time::Duration::from_millis(320));
        assert!(child.try_wait().unwrap().is_none());
        w.arm(20);
        let status = child.wait().unwrap();
        assert_eq!(status.code(), Some(1460));
    }
    #[test]
    fn no_drift_or_packet_boundary_clicks() {
        for rate in [8000, 16000, 44100, 48000, 96000] {
            let x = (0..rate)
                .map(|i| (i as f32 * 0.07).sin())
                .collect::<Vec<_>>();
            let mut a = vec![];
            Resampler::default().convert(rate, &x, &mut a).unwrap();
            let mut b = vec![];
            let mut r = Resampler::default();
            for z in x.chunks(137) {
                r.convert(rate, z, &mut b).unwrap()
            }
            assert_eq!(a, b);
            assert_eq!(a.len(), 16000);
        }
    }
}
