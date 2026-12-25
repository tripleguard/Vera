//! Opt-in process-local monotonic metrics for benchmarks. No prompts, text,
//! tool arguments, session IDs, paths, or credentials are recorded.
use std::io::Write;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    OnceLock,
};
use std::time::Instant;

fn clock() -> Option<&'static Instant> {
    static CLOCK: OnceLock<Option<Instant>> = OnceLock::new();
    CLOCK
        .get_or_init(|| {
            (std::env::var_os("VERA_PERF_TRACE").as_deref() == Some(std::ffi::OsStr::new("1")))
                .then(Instant::now)
        })
        .as_ref()
}

pub fn mark(event: &'static str, request: u64, value: Option<usize>) {
    if let Some(t) = clock() {
        let mut sink = std::io::stderr().lock();
        if let Some(n) = value {
            let _ = writeln!(
                sink,
                "vera_perf ms={} event={event} req={request} n={n}",
                t.elapsed().as_millis()
            );
        } else {
            let _ = writeln!(
                sink,
                "vera_perf ms={} event={event} req={request}",
                t.elapsed().as_millis()
            );
        }
    }
}

/// Declare before taking the mutex, so the trace is emitted *after* releasing it.
pub(crate) struct LockTrace {
    start: Option<Instant>,
    acquired: Option<Instant>,
    wait_event: &'static str,
    hold_event: &'static str,
}
impl LockTrace {
    pub(crate) fn new(enabled:bool, wait_event:&'static str, hold_event:&'static str) -> Self {
        Self{start: (enabled && clock().is_some()).then(Instant::now), acquired:None, wait_event, hold_event}
    }
    pub(crate) fn acquired(&mut self) {
        if self.start.is_some() {self.acquired=Some(Instant::now());}
    }
}
impl Drop for LockTrace {
    fn drop(&mut self) {
        if let (Some(start),Some(acquired))=(self.start,self.acquired) {
            let hold=acquired.elapsed().as_micros().min(usize::MAX as u128) as usize;
            let wait=acquired.duration_since(start).as_micros().min(usize::MAX as u128) as usize;
            mark(self.wait_event,0,Some(wait));
            mark(self.hold_event,0,Some(hold));
        }
    }
}

pub(crate) struct Request {
    pub id: u64,
}
pub(crate) fn begin() -> Request {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = if clock().is_some() {
        NEXT.fetch_add(1, Ordering::Relaxed)
    } else {
        0
    };
    mark("request_sent", id, None);
    Request { id }
}
impl Drop for Request {
    fn drop(&mut self) {
        mark("request_end", self.id, None);
    }
}
