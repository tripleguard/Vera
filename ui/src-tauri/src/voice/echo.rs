//! Pilot-only, process-local render reference. Anonymous page-file mapping:
//! no microphone data, recordings or transcripts are written to disk or shared.
use super::asr::Resampler;
use std::{
    collections::VecDeque,
    io,
    ptr::NonNull,
    sync::atomic::{AtomicU32, AtomicU64, Ordering},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, INVALID_HANDLE_VALUE},
    System::Memory::{
        CreateFileMappingW, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, FILE_MAP_ALL_ACCESS,
        MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READWRITE,
    },
    System::SystemInformation::GetTickCount64,
};

const RATE: usize = 16000;
const RING: usize = RATE * 2;
const SEARCH: usize = RATE * 5 / 4;
const HISTORY: usize = RATE / 10;
const MAX_TAIL_MS: u64 = 1200;

#[repr(C)]
struct Shared {
    epoch: AtomicU64,
    canceled: AtomicU64,
    cursor: AtomicU64,
    tick: AtomicU64,
    render: [AtomicU32; RING],
}

pub(super) struct Bridge {
    ptr: NonNull<Shared>,
    handle: HANDLE,
    name: String,
}
// Every access to the page is atomic. The parent owns the mapping and keeps it
// alive for both worker processes. Render PCM has exactly one writer.
unsafe impl Send for Bridge {}
unsafe impl Sync for Bridge {}

fn tick() -> u64 {
    unsafe { GetTickCount64() }
}
fn wide(name: &str) -> Vec<u16> {
    name.encode_utf16().chain(std::iter::once(0)).collect()
}
impl Bridge {
    pub fn create() -> io::Result<Self> {
        let name = format!("Local\\Vera-render-{:032x}", rand::random::<u128>());
        let key = wide(&name);
        let handle = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                std::ptr::null(),
                PAGE_READWRITE,
                0,
                std::mem::size_of::<Shared>() as u32,
                key.as_ptr(),
            )
        };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            unsafe {
                CloseHandle(handle);
            }
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Render reference identity",
            ));
        }
        Self::map(handle, name)
    }
    pub fn open(name: &str) -> io::Result<Self> {
        if !name.starts_with("Local\\Vera-render-") || name.len() != 50 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid render reference identity",
            ));
        }
        let handle = unsafe { OpenFileMappingW(FILE_MAP_ALL_ACCESS, 0, wide(name).as_ptr()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        Self::map(handle, name.to_owned())
    }
    fn map(handle: HANDLE, name: String) -> io::Result<Self> {
        let view = unsafe {
            MapViewOfFile(
                handle,
                FILE_MAP_ALL_ACCESS,
                0,
                0,
                std::mem::size_of::<Shared>(),
            )
        };
        let Some(ptr) = NonNull::new(view.Value.cast::<Shared>()) else {
            let error = io::Error::last_os_error();
            unsafe {
                CloseHandle(handle);
            }
            return Err(error);
        };
        // Newly created page-file maps are zero-initialized. All fields are
        // fixed-size integer atomics (zero is a valid initialized state).
        Ok(Self { ptr, handle, name })
    }
    fn shared(&self) -> &Shared {
        unsafe { self.ptr.as_ref() }
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn begin(&self, epoch: u64) {
        self.shared().canceled.store(0, Ordering::Release);
        self.shared().epoch.store(epoch, Ordering::Release);
    }
    pub fn end(&self, epoch: u64) {
        let _ = self
            .shared()
            .epoch
            .compare_exchange(epoch, 0, Ordering::AcqRel, Ordering::Acquire);
    }
    pub fn epoch(&self) -> u64 {
        self.shared().epoch.load(Ordering::Acquire)
    }
    pub fn cancel(&self, epoch: u64) {
        if epoch != 0 && self.epoch() == epoch {
            self.shared().canceled.store(epoch, Ordering::Release);
        }
    }
    pub fn canceled(&self, epoch: u64) -> bool {
        epoch != 0 && self.shared().canceled.load(Ordering::Acquire) == epoch
    }
    fn append(&self, epoch: u64, x: &[f32]) {
        if self.epoch() != epoch || epoch == 0 || x.is_empty() || x.len() > RING {
            return;
        }
        let s = self.shared();
        let cursor = s.cursor.load(Ordering::Relaxed);
        for (i, &sample) in x.iter().enumerate() {
            s.render[(cursor as usize + i) % RING].store(sample.to_bits(), Ordering::Relaxed);
        }
        s.cursor.store(cursor + x.len() as u64, Ordering::Release);
        s.tick.store(tick(), Ordering::Release);
    }
    fn recent(&self, out: &mut Vec<f32>) -> u64 {
        out.clear();
        let s = self.shared();
        let then = s.tick.load(Ordering::Acquire);
        if then == 0 || tick().saturating_sub(then) > MAX_TAIL_MS {
            return 0;
        }
        let cursor = s.cursor.load(Ordering::Acquire);
        let size = (cursor as usize).min(SEARCH);
        let start = cursor - size as u64;
        out.extend((0..size).map(|i| {
            f32::from_bits(s.render[((start + i as u64) as usize) % RING].load(Ordering::Relaxed))
        }));
        // The consumed interval cannot be overwritten by a single short frame.
        // Fail closed on a discontinuity instead of using a torn reference.
        if s.cursor.load(Ordering::Acquire).saturating_sub(cursor) as usize > RING - SEARCH {
            out.clear();
        }
        cursor
    }
    #[cfg(feature = "desktop-smoke")]
    pub fn synthetic_echo(&self, rate: i32, x: &mut [f32], next: &mut Option<u64>) {
        // Only local deterministic tests, never a physical microphone. Maintain
        // a continuous playback clock; allow a modeled 100 ms acoustic delay
        // and a second 1 ms reflection.
        if self.epoch() == 0
            || self.canceled(self.epoch())
            || tick().saturating_sub(self.shared().tick.load(Ordering::Acquire)) > 80
        {
            *next = None;
            return;
        }
        let s = self.shared();
        let cursor = s.cursor.load(Ordering::Acquire);
        let step = RATE as f64 / rate as f64;
        let needed = (x.len() as f64 * step).round() as u64;
        let Some(start) = cursor.checked_sub(RATE as u64 / 10 + needed + 32) else {
            return;
        };
        let position = next
            .filter(|&p| p + needed + 16 <= cursor && cursor - p < RING as u64)
            .unwrap_or(start);
        for (i, v) in x.iter_mut().enumerate() {
            let at = (position + (i as f64 * step) as u64) as usize;
            let sample = |i: usize| f32::from_bits(s.render[i % RING].load(Ordering::Relaxed));
            *v = (*v + 0.38 * sample(at + 16) + 0.12 * sample(at)).clamp(-1., 1.);
        }
        *next = Some(position + needed);
    }
}
impl Drop for Bridge {
    fn drop(&mut self) {
        unsafe {
            UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.ptr.as_ptr().cast(),
            });
            CloseHandle(self.handle);
        }
    }
}

pub(super) struct Render {
    bridge: Bridge,
    epoch: u64,
    converter: Resampler,
    scratch: Vec<f32>,
    #[cfg(feature = "desktop-smoke")]
    test_gain: f32,
}
impl Render {
    pub fn open(name: &str, epoch: u64) -> io::Result<Self> {
        Ok(Self {
            bridge: Bridge::open(name)?,
            epoch,
            converter: Default::default(),
            scratch: Vec::new(),
            #[cfg(feature = "desktop-smoke")]
            test_gain: 1.,
        })
    }
    #[cfg(feature = "desktop-smoke")]
    pub fn test_volume(&mut self, volume: f32) {
        self.test_gain = (25. / volume.max(0.0001)).powf(1.35);
    }
    pub fn push(&mut self, rate: i32, x: &[f32]) {
        self.scratch.clear();
        if self.converter.convert(rate, x, &mut self.scratch).is_ok() {
            #[cfg(feature = "desktop-smoke")]
            for v in &mut self.scratch {
                *v = (*v * self.test_gain).clamp(-1., 1.);
            }
            self.bridge.append(self.epoch, &self.scratch);
        }
    }
}

// A bounded correlation-based leakage guard, not a room-acoustics guarantee.
// The search is delayed by the capture history, not by holding the microphone
// packets. Subtract the dominant coherent render component from overlapping
// speech. Never mute simply because Vera is speaking.
#[derive(Default)]
pub(super) struct Guard {
    mic: VecDeque<f32>,
    reference: Vec<f32>,
    x: Vec<f32>,
    since_search: usize,
    last_cursor: u64,
    alignment: Option<(usize, f32, f32)>, // offset from end, main and delayed gain
}
impl Guard {
    pub fn clean(&mut self, bridge: &Bridge, samples: &mut [f32]) {
        let n = samples.len();
        if n == 0 {
            return;
        }
        let cursor = bridge.recent(&mut self.reference);
        if let Some((offset, g, g2)) = self.alignment {
            let next = offset as i64 + cursor.saturating_sub(self.last_cursor) as i64 - n as i64;
            self.alignment =
                (next >= 0 && next <= SEARCH as i64).then_some((next.max(0) as usize, g, g2));
        }
        self.last_cursor = cursor;
        self.mic.extend(samples.iter().copied());
        while self.mic.len() > HISTORY {
            self.mic.pop_front();
        }
        if self.reference.len() < HISTORY + 16 || self.mic.len() < HISTORY {
            self.alignment = None;
            return;
        }
        self.since_search += n;
        if self.since_search >= RATE / 20 {
            self.since_search = 0;
            self.x.clear();
            self.x.extend(self.mic.iter().copied());
            let x = &self.x;
            let en = x.iter().step_by(4).map(|v| v * v).sum::<f32>();
            if en > 1e-5 {
                // Coarse pass then sample-level refinement. A longer history
                // prevents coincidental alignment of unrelated near-end voices.
                let last = self.reference.len() - x.len() - 16;
                let norm = |at: usize, stride: usize| {
                    let mut dot = 0.;
                    let mut xx = 0.;
                    let mut yy = 0.;
                    let y = &self.reference[at..at + x.len()];
                    for (&a, &b) in x.iter().zip(y).step_by(stride) {
                        dot += a * b;
                        xx += a * a;
                        yy += b * b;
                    }
                    if yy > 1e-6 && xx > 1e-6 {
                        (dot.abs() / (xx * yy).sqrt(), dot / yy)
                    } else {
                        (0., 0.)
                    }
                };
                let (mut best, mut score) = (16, 0.);
                // The device ring advances one fragment at a time; even
                // established alignment needs a bounded search, not an assumed constant delay.
                for at in (16..=last).step_by(8) {
                    let (s, _) = norm(at, 8);
                    if s > score {
                        best = at;
                        score = s
                    }
                }
                let mut gain = 0.;
                score = 0.;
                for at in best.saturating_sub(12).max(16)..=(best + 12).min(last) {
                    let (s, g) = norm(at, 2);
                    if s > score {
                        best = at;
                        score = s;
                        gain = g
                    }
                }
                if score >= 0.58 && gain.abs() <= 4.0 {
                    // A second nearby reflection can be fitted without an unbounded adaptive filter.
                    let mut g2 = 0.;
                    let mut best_res = 0.;
                    let mut delay = 0usize;
                    for d in [4usize, 8, 12, 16] {
                        let mut dot = 0.;
                        let mut yy = 0.;
                        let mut rr = 0.;
                        for (i, a) in x.iter().enumerate().step_by(4) {
                            let b = self.reference[best + i - d];
                            let r = *a - gain * self.reference[best + i];
                            dot += r * b;
                            yy += b * b;
                            rr += r * r;
                        }
                        let s = dot.abs() / (rr * yy + 1e-12).sqrt();
                        if s > best_res && s >= 0.55 && yy > 1e-5 {
                            best_res = s;
                            g2 = dot / yy;
                            delay = d;
                        }
                    }
                    // Conservative second tap: only when the 1 ms early
                    // reflection is the best supported among the tested offsets.
                    // Do not chase weakly identified secondary reflections.
                    if delay != 16 {
                        g2 = 0.;
                    }
                    let offset = self.reference.len() - best - x.len();
                    self.alignment = Some((offset, gain, g2.clamp(-2., 2.)));
                } else {
                    self.alignment = None;
                }
            } else {
                self.alignment = None;
            }
        }
        let Some((offset, gain, g2)) = self.alignment else {
            return;
        };
        let Some(at) = self.reference.len().checked_sub(offset + n) else {
            return;
        };
        if at < 16 {
            return;
        }
        let mut original = 0.;
        let mut residual = 0.;
        let mut dot = 0.;
        let mut reference_power = 0.;
        for (i, &v) in samples.iter().enumerate() {
            let predicted = gain * self.reference[at + i] + g2 * self.reference[at + i - 16];
            original += v * v;
            dot += v * predicted;
            reference_power += predicted * predicted;
            residual += (v - predicted) * (v - predicted);
        }
        // A stale alignment must never inject Vera's voice into a quiet or
        // near-end packet. Work only where the actual packet corroborates it.
        if reference_power < 1e-7 || dot <= 0. || residual >= original {
            return;
        }
        if residual < original * 0.17 || residual < n as f32 * 0.000002 {
            samples.fill(0.);
        } else {
            for (i, v) in samples.iter_mut().enumerate() {
                *v -= gain * self.reference[at + i] + g2 * self.reference[at + i - 16];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn generation_scopes_stop_and_render_reference() {
        let a = Bridge::create().unwrap();
        let b = Bridge::open(a.name()).unwrap();
        a.begin(42);
        assert_eq!(b.epoch(), 42);
        b.cancel(41);
        assert!(!a.canceled(42));
        b.append(41, &[1., 2.]);
        let mut v = Vec::new();
        a.recent(&mut v);
        assert!(v.is_empty());
        b.append(42, &[0.1, 0.2, 0.3]);
        a.recent(&mut v);
        assert_eq!(v, vec![0.1, 0.2, 0.3]);
        b.cancel(42);
        assert!(a.canceled(42));
        a.end(42);
        a.begin(43);
        assert!(!b.canceled(43));
        b.end(42);
        assert_eq!(a.epoch(), 43);
    }

    #[test]
    fn dominant_reference_is_reduced_without_muting_independent_near_end() {
        let bridge = Bridge::create().unwrap();
        bridge.begin(1);
        let mut seed = 31u32;
        let mut x = 0.;
        let mut reference = Vec::new();
        for _ in 0..20000 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            x = 0.76 * x + ((seed >> 8) as f32 / 16777216. - 0.5) * 0.20;
            reference.push(x);
        }
        let mut filter = Guard::default();
        bridge.append(1, &reference[..2400]);
        let mut echo_before = 0.;
        let mut echo_after = 0.;
        let mut near_before = 0.;
        let mut near_after = 0.;
        for cursor in (2400..17200).step_by(160) {
            bridge.append(1, &reference[cursor..cursor + 160]);
            let mut input = [0.; 160];
            let mut near = [0.; 160];
            for i in 0..160 {
                let t = cursor + i - 400;
                let r = 0.6 * reference[t] + 0.18 * reference[t - 16];
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                near[i] = if cursor >= 11200 {
                    ((seed >> 8) as f32 / 16777216. - 0.5) * 0.20
                } else {
                    0.
                };
                input[i] = r + near[i];
            }
            if cursor > 6400 && cursor < 11200 {
                echo_before += input.iter().map(|v| v * v).sum::<f32>();
            }
            if cursor > 13200 {
                near_before += near.iter().map(|v| v * v).sum::<f32>();
            }
            filter.clean(&bridge, &mut input);
            if cursor > 6400 && cursor < 11200 {
                echo_after += input.iter().map(|v| v * v).sum::<f32>();
            }
            if cursor > 13200 {
                near_after += input.iter().map(|v| v * v).sum::<f32>();
            }
        }
        assert!(
            echo_after < echo_before * 0.35,
            "echo residual ratio {}",
            echo_after / echo_before
        );
        assert!(
            near_after > near_before * 0.6,
            "near-end energy ratio {}",
            near_after / near_before
        );
    }
}
