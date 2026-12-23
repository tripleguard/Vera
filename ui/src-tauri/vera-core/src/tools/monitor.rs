//! Read-only probes. A schedule is data, never a command line or a model prompt.
use super::{web, words_outside_quotes, ToolResult};
use regex::Regex;
use std::{path::Path, sync::LazyLock, time::Duration};
use url::Url;

pub(crate) enum Watch {
    Cpu(Option<u8>),
    Site(Url),
}
pub(crate) struct Reading {
    pub result: ToolResult,
    pub state: String,
    pub announce: bool,
}

static EVERY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:кажд(?:ые|ую|ый)|раз\s+в)\s+(?:(\d{1,5}|один|одну|два|две|три|четыре|пять|десять)\s+)?(минут[уы]?|мин|час(?:а|ов)?|ч)\b").unwrap()
});
static THRESHOLD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?:выше|больше|превысит|свыше|>)\s*(\d{1,3})\s*%?").unwrap());
fn cpu_target(words: &[String]) -> bool {
    words
        .iter()
        .any(|w| w.starts_with("процессор") || matches!(w.as_str(), "cpu" | "цп" | "цпу"))
}
pub fn needs_analysis(text: &str) -> bool {
    words_outside_quotes(text).iter().any(|w| {
        matches!(
            w.as_str(),
            "оцени"
                | "сравни"
                | "нормально"
                | "объясни"
                | "поясни"
                | "почему"
                | "посоветуй"
                | "значит"
                | "высокая"
                | "низкая"
                | "хватит"
                | "стоит"
                | "много"
        )
    })
}
pub fn measurement(text: &str) -> bool {
    let words = words_outside_quotes(text);
    cpu_target(&words)
        && words.iter().any(|w| {
            matches!(
                w.as_str(),
                "измерь" | "замерь" | "сейчас" | "текущая" | "текущую"
            )
        })
        && words
            .iter()
            .any(|w| w.starts_with("нагруз") || w.starts_with("загруз") || w.starts_with("процент"))
        && !words
            .iter()
            .any(|w| matches!(w.as_str(), "как" | "если" | "не"))
}
fn monitoring(words: &[String]) -> bool {
    words.iter().any(|w| {
        matches!(
            w.as_str(),
            "проверяй"
                | "отслеживай"
                | "следи"
                | "наблюдай"
                | "контролируй"
                | "мониторь"
                | "сообщай"
                | "показывай"
                | "проверяйте"
                | "monitor"
                | "проверить"
        )
    })
}
pub fn schedule(text: &str) -> Option<Result<(String, u32), &'static str>> {
    let m = EVERY.captures(text)?;
    let words = words_outside_quotes(text);
    if !monitoring(&words)
        || words.iter().any(|w| {
            matches!(
                w.as_str(),
                "не" | "запрети"
                    | "пример"
                    | "напомни"
                    | "объясни"
                    | "как"
                    | "расскажи"
                    | "код"
                    | "скрипт"
                    | "создай"
                    | "сделай"
                    | "напиши"
                    | "покажи"
                    | "можешь"
                    | "ли"
                    | "переведи"
                    | "отмени"
                    | "останови"
            )
        })
        || !words
            .iter()
            .any(|w| matches!(w.as_str(), "каждые" | "каждую" | "каждый" | "раз"))
        || (words.iter().any(|w| w == "проверить") && !words.iter().any(|w| w == "запланируй"))
    {
        return None;
    }
    let Some((seconds, _)) = super::reminders::interval(m.get(1).map(|s| s.as_str()), &m[2]) else {
        return Some(Err("Укажите интервал от 1 минуты до 30 дней."));
    };
    let remaining = EVERY.replace(text, " ");
    let label = remaining.split_whitespace().collect::<Vec<_>>().join(" ");
    let label = label.trim_matches([' ', ',', '.', '!']);
    if EVERY.is_match(&label) || !(60..=2592000).contains(&seconds) || label.len() > 600 {
        return Some(Err("Укажите один интервал от 1 минуты до 30 дней."));
    }
    if Watch::parse(label).is_none() {
        return Some(Err("Укажите одну цель проверки — нагрузку CPU или адрес публичного сайта. Например, «Проверяй каждые 5 минут https://example.org»."));
    }
    Some(Ok((label.replace(['«', '»'], "\""), (seconds / 60) as u32)))
}
impl Watch {
    pub fn parse(label: &str) -> Option<Self> {
        let words = words_outside_quotes(label);
        if !monitoring(&words) {
            return None;
        }
        let cpu = cpu_target(&words);
        let site = words
            .iter()
            .any(|w| w.starts_with("сайт") || w.starts_with("доступност"));
        let mut urls = label.split_whitespace().filter_map(|s| {
            let s = s.trim_matches(['"', '«', '»', ',', ';', '!', '(', ')']);
            if !s.contains('.') || !s.is_ascii() && !s.contains("://") {
                return None;
            }
            if s.contains("://") {
                web::public_url(s)
            } else if site {
                web::public_url(&format!("https://{s}"))
            } else {
                None
            }
        });
        if let Some(url) = urls.next() {
            return (!cpu && urls.next().is_none()).then_some(Self::Site(url));
        }
        if !cpu || site || label.contains("://") {
            return None;
        }
        if THRESHOLD.find_iter(label).nth(1).is_some() || label.contains('<') {
            return None;
        }
        let threshold = THRESHOLD.captures(label);
        let limit = match threshold {
            Some(m) => {
                let rest = &label[m.get(1)?.end()..];
                if rest
                    .strip_prefix([',', '.'])
                    .is_some_and(|s| s.starts_with(|c: char| c.is_ascii_digit()))
                {
                    return None;
                }
                Some(m[1].parse::<u8>().ok().filter(|n| *n <= 100)?)
            }
            None if label.contains(['%', '>', '<']) => return None,
            None => None,
        };
        Some(Self::Cpu(limit))
    }
    pub async fn check(&self, http: &web::Http, profile: &Path, previous: Option<&str>) -> Reading {
        match self {
            Self::Site(url) => {
                let result = web::availability(http, profile, url.clone()).await;
                let state = result.error_code.unwrap_or("up").to_owned();
                Reading {
                    announce: Some(state.as_str()) != previous,
                    state,
                    result,
                }
            }
            Self::Cpu(limit) => match cpu().await {
                Some(value) => cpu_reading(value, *limit, previous),
                None => Reading {
                    result: ToolResult::error(
                        "cpu_unavailable",
                        "Не удалось измерить загрузку процессора.",
                    ),
                    state: "error".into(),
                    announce: previous != Some("error"),
                },
            },
        }
    }
}

fn cpu_reading(value: u8, limit: Option<u8>, previous: Option<&str>) -> Reading {
    let high = limit.is_some_and(|n| value > n);
    let state = if high { "high" } else { "normal" };
    let suffix = match limit {
        Some(n) if high => format!(", выше порога {n}%"),
        Some(_) if previous == Some("high") => ", снова в пределах порога".into(),
        _ => String::new(),
    };
    Reading {
        state: state.into(),
        announce: limit.is_none() || previous != Some(state) && (high || previous.is_some()),
        result: ToolResult::ok(format!("Загрузка процессора — {value}%{suffix}.")),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cadence_is_independent_of_word_order() {
        for text in [
            "Проверяй каждые 5 минут нагрузку процессора",
            "Следи за сайтом example.org раз в пять минут",
            "Каждые 5 минут проверяй CPU и сообщай если выше 80%",
        ] {
            assert_eq!(schedule(text).unwrap().unwrap().1, 5);
        }
        for text in [
            "Не проверяй CPU каждые 5 минут",
            "Объясни «проверяй CPU каждые 5 минут»",
            "Напиши скрипт, проверяй CPU каждые 5 минут",
        ] {
            assert!(schedule(text).is_none());
        }
        for text in [
            "Проверяй https://127.0.0.1 каждые 5 минут",
            "Проверяй CPU выше 101% каждый час",
            "Проверяй CPU выше 80,5% каждый час",
            "Проверяй notes.txt каждую минуту",
            "Проверяй CPU и сайт https://example.org раз в час",
        ] {
            assert!(schedule(text).unwrap().is_err());
        }
        assert!(needs_analysis("Почему сейчас загрузка процессора высокая?"));
    }
    #[test]
    fn threshold_announces_only_crossings() {
        assert!(!cpu_reading(80, Some(80), None).announce);
        assert!(cpu_reading(81, Some(80), Some("normal")).announce);
        assert!(!cpu_reading(99, Some(80), Some("high")).announce);
        assert!(cpu_reading(80, Some(80), Some("high")).announce);
        assert!(cpu_reading(42, None, Some("normal")).announce);
    }
}
#[cfg(windows)]
async fn cpu() -> Option<u8> {
    use windows_sys::Win32::{Foundation::FILETIME, System::Threading::GetSystemTimes};
    fn times() -> Option<(u64, u64)> {
        let (mut idle, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
            return None;
        }
        let num = |v: FILETIME| ((v.dwHighDateTime as u64) << 32) | v.dwLowDateTime as u64;
        Some((num(idle), num(kernel) + num(user)))
    }
    let (a, t) = times()?;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let (b, u) = times()?;
    let total = u.checked_sub(t)?;
    if total == 0 {
        return None;
    }
    Some(((total.saturating_sub(b.checked_sub(a)?) * 100 + total / 2) / total) as u8)
}
#[cfg(not(windows))]
async fn cpu() -> Option<u8> {
    None
}
