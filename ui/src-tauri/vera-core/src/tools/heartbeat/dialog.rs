//! Narrow, explicit native schedule intents. Examples, questions and quoted commands are not actions.
use super::{clock, Request, Stamp, Task, FORMAT};
use crate::{history::Role, Language};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

pub(super) const ASK_RU: &str = "В какое время каждый день? Например, в 08:30 или в 5 вечера.";
pub(super) const ASK_EN: &str = "What time every day? For example, 08:30 or 5 pm.";
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Routine {
    News { topic: String, english: bool },
    Launch { app: String, english: bool },
}
impl Routine {
    pub fn english(&self) -> bool {
        match self {
            Self::News { english, .. } | Self::Launch { english, .. } => *english,
        }
    }
    pub fn label(&self) -> String {
        match self {
            Self::News { topic, english } => {
                let name = match (topic.as_str(), english) {
                    ("general", true) => "Top stories",
                    ("general", false) => "Главные новости",
                    ("tech", true) => "IT news",
                    ("tech", false) => "ИТ-новости",
                    ("defence", true) => "Defence news",
                    ("defence", false) => "Новости обороны",
                    (topic, true) => return format!("News: {topic}"),
                    (topic, false) => return format!("Новости: {topic}"),
                };
                name.into()
            }
            Self::Launch { app, english } => {
                if *english {
                    format!("Launch {app}")
                } else {
                    format!("Запуск {app}")
                }
            }
        }
    }
}
static DAILY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:кажд(?:ый\s+день|ое\s+(?:утро|вечер)|ый\s+вечер)|по\s+(?:утрам|вечерам)|ежедневно|every\s+(?:day|morning|evening)|each\s+(?:day|morning|evening)|daily)\b").unwrap()
});
static TIME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?:в\s+|at\s+)?([0-9]{1,2})(?:[:.]([0-9]{2}))?(?:\s*(am|pm|утра|вечера|дня|ночи))?$",
    )
    .unwrap()
});
static PREFIX_TIME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?:в|at)\s+[0-9]{1,2}(?:[:.][0-9]{2})?(?:\s*(?:am|pm|утра|вечера|дня|ночи))?\b",
    )
    .unwrap()
});
static SUFFIX_TIME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:в|at)\s+[0-9]{1,2}(?:[:.][0-9]{2})?(?:\s*(?:am|pm|утра|вечера|дня|ночи))?$",
    )
    .unwrap()
});
static NEWS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:(?:выдавай|присылай|показывай|давай|подбирай|отправляй|собирай|рассказывай|дай|пришли|покажи)(?:\s+мне)?\s+)?(?:(?:утреннюю|свежую|краткую|новостную|ежедневную)\s+)?(?:(?:сводк[ау]|подборк[ау]|дайджест|обзор)\s+)?(?:(ит|it|военные|главные|технологические)[\s-]+)?(?:новост(?:и|ей))(?:\s+(?:по\s+(?:теме\s+)?|про\s+|из\s+(?:мира|области)\s+|о\s+|об\s+|на\s+тему\s+)([\p{L}0-9 -]{1,40}))?$").unwrap()
});
static EN_NEWS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:(?:give|send|show|bring|prepare|compile|deliver)(?:\s+me)?\s+)?(?:an?\s+|the\s+)?(?:(?:brief|fresh|latest|top|daily|morning)\s+)*(?:(technology|tech|it|military|defen[cs]e|[\p{L}]{2,18})\s+)?news(?:\s+(?:briefing|brief|digest|roundup|summary|headlines|updates))?(?:\s+(?:about|on|in|for)\s+([\p{L}0-9 -]{1,40}))?$").unwrap()
});
static OPEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:запускай|запусти|открывай|открой|launch|open|start)(?:\s+(?:приложение|игру|the\s+app|the\s+game|app|game))?\s+([\p{L}0-9][\p{L}0-9 .+-]{0,62})$").unwrap()
});
fn trim(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || c == ',')
}
fn time(raw: &str, period: &str) -> Option<String> {
    let v = raw.trim().to_lowercase();
    let m = TIME.captures(&v)?;
    let mut hour: u32 = m[1].parse().ok()?;
    let minute: u32 = m.get(2).map(|p| p.as_str()).unwrap_or("0").parse().ok()?;
    let suffix = m.get(3).map(|p| p.as_str()).unwrap_or("");
    if !suffix.is_empty() {
        if !(1..=12).contains(&hour) {
            return None;
        }
        hour = hour % 12
            + if matches!(suffix, "pm" | "вечера" | "дня") {
                12
            } else {
                0
            };
    } else if m.get(2).is_none() && (1..=12).contains(&hour) {
        if period.contains("вечер") || period.contains("evening") {
            hour = hour % 12 + 12
        } else if period.contains("утр") || period.contains("morning") {
            hour %= 12
        } else {
            return None;
        }
    }
    let val = format!("{hour:02}:{minute:02}");
    clock(&val).map(|_| val)
}
fn topic(raw: &str) -> String {
    let raw = raw.trim();
    match raw {
        "" | "general" | "главные" | "общие" => "general".into(),
        "ит" | "айти" | "it" | "tech" | "technology" | "технологические" => {
            "tech".into()
        }
        "оборона" | "military" | "defense" | "defence" | "военные" => {
            "defence".into()
        }
        t if t.starts_with("информационн") || t.starts_with("технолог") => {
            "tech".into()
        }
        t if t.starts_with("военн") || t.starts_with("оборон") => "defence".into(),
        t => t.to_owned(),
    }
}
fn parse_command(raw: &str, en: bool) -> Option<(Routine, Option<String>, String)> {
    let raw = raw.trim().trim_end_matches(['.', '!']).trim();
    if raw.chars().count() > 220 || raw.contains(['?', ';', '\n', '«', '»', '"', '“', '”']) {
        return None;
    }
    let mut raw = raw.to_lowercase().replace('ё', "е");
    for prefix in [
        "вера, ",
        "vera, ",
        "пожалуйста, ",
        "please ",
        "запланируй ",
        "schedule ",
    ] {
        if let Some(rest) = raw.strip_prefix(prefix) {
            raw = rest.trim().to_owned()
        }
    }
    if raw.split(|c: char| !c.is_alphanumeric()).any(|w| {
        matches!(
            w,
            "не" | "not"
                | "пример"
                | "например"
                | "если"
                | "if"
                | "instead"
                | "затем"
                | "потом"
                | "then"
                | "and"
                | "и"
        )
    }) {
        return None;
    }
    let m = DAILY.find(&raw)?;
    let period = m.as_str().to_string();
    let rem = format!("{} {}", trim(&raw[..m.start()]), trim(&raw[m.end()..]));
    let mut cmd = trim(&rem);
    let at = SUFFIX_TIME.find(cmd).or_else(|| PREFIX_TIME.find(cmd));
    let hour = at.as_ref().and_then(|m| time(m.as_str(), &period));
    if let Some(m) = at {
        cmd = if m.start() == 0 {
            trim(&cmd[m.end()..])
        } else {
            trim(&cmd[..m.start()])
        };
    }
    let parsed = if let Some(m) = NEWS.captures(cmd).or_else(|| EN_NEWS.captures(cmd)) {
        let a = m.get(1);
        let b = m.get(2);
        if a.is_some() && b.is_some() {
            return None;
        }
        Routine::News {
            topic: topic(a.or(b).map_or("", |x| x.as_str())),
            english: en,
        }
    } else {
        let m = OPEN.captures(cmd)?;
        let app = m[1].trim().trim_end_matches('.');
        if app.is_empty() || app.contains("..") || app.split_whitespace().count() > 7 {
            return None;
        }
        let app = match app {
            "дота" | "доту" | "доту 2" | "дота 2" | "dota" | "dota 2" => "Dota 2",
            _ => app,
        };
        Routine::Launch {
            app: app.into(),
            english: en,
        }
    };
    Some((parsed, hour, period))
}
fn finish(r: Routine, hour: Option<String>, now: Stamp) -> Request {
    let Some(time) = hour else {
        return Request::Clarify(if r.english() { ASK_EN } else { ASK_RU });
    };
    Request::Add(Task {
        task_text: r.label(),
        routine: Some(r),
        time,
        created_at: now.format(FORMAT).to_string(),
        ..Task::default()
    })
}
pub(super) fn settings_action(raw: &str, en: bool) -> Option<Routine> {
    let s = raw.trim();
    let s = s
        .strip_prefix("Запуск ")
        .map(|a| format!("запусти {a}"))
        .unwrap_or_else(|| s.to_owned());
    parse_command(&format!("every day {s}"), en).map(|p| p.0)
}
pub(crate) fn request(
    context: &[(Role, String)],
    language: Language,
    now: Stamp,
) -> Option<Request> {
    let (Role::User, text) = context.last()? else {
        return None;
    };
    let en = language.is_en();
    if let Some((r, h, _)) = parse_command(text, en) {
        return Some(finish(r, h, now));
    }
    let answer = text.trim().trim_end_matches(['.', '!']).trim();
    if !TIME.is_match(answer) {
        return None;
    }
    let mut end = context.len() - 1;
    while end >= 2 {
        let (Role::Assistant, reply) = &context[end - 1] else {
            return None;
        };
        if reply.trim() != ASK_RU && reply.trim() != ASK_EN {
            return None;
        }
        let (Role::User, prior) = &context[end - 2] else {
            return None;
        };
        if let Some((r, _, period)) = parse_command(prior, en) {
            return Some(finish(r, time(answer, &period), now));
        }
        if !TIME.is_match(prior.trim().trim_end_matches(['.', '!']).trim()) {
            return None;
        }
        end -= 2;
    }
    None
}
