use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

use super::Error;

#[derive(Default)]
pub(super) struct Cooldown(Mutex<Option<(Instant, u16)>>);

impl Cooldown {
    pub(super) fn remaining(&self) -> Option<Error> {
        let (until, code) = (*self.0.lock().unwrap())?;
        let left = until.checked_duration_since(Instant::now())?;
        Some(Error::Limited(
            code,
            left.as_secs() + u64::from(left.subsec_nanos() != 0),
        ))
    }

    pub(super) fn pause(&self, code: u16, retry: Option<&str>) -> Error {
        let seconds = retry
            .and_then(|s| {
                s.trim().parse::<u64>().ok().or_else(|| {
                    let date = chrono::DateTime::parse_from_rfc2822(s).ok()?;
                    Some((date.timestamp() - chrono::Utc::now().timestamp()).max(1) as u64)
                })
            })
            .unwrap_or(300)
            .clamp(1, 86400 * 365);
        let until = Instant::now() + Duration::from_secs(seconds);
        let mut slot = self.0.lock().unwrap();
        if slot.is_none_or(|(old, _)| old < until) {
            *slot = Some((until, code));
        }
        drop(slot);
        self.remaining().unwrap_or(Error::Limited(code, 1))
    }
}

#[test]
fn cooldown_respects_server_and_expires() {
    let timer = Cooldown::default();
    assert_eq!(timer.pause(429, None), Error::Limited(429, 300));
    assert_eq!(timer.pause(503, Some("10")), Error::Limited(429, 300));
    assert_eq!(timer.pause(503, Some("600")), Error::Limited(503, 600));
    *timer.0.lock().unwrap() = Some((Instant::now() - Duration::from_secs(1), 429));
    assert_eq!(timer.remaining(), None);
    let date = (chrono::Utc::now() + chrono::Duration::minutes(7)).to_rfc2822();
    assert!(matches!(
        timer.pause(429, Some(&date)),
        Error::Limited(429, 419..=420)
    ));
}
