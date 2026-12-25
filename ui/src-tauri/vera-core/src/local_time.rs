//! One local clock reading per turn. Never persist it in the saved prompt.
use crate::Language;
use chrono::{Datelike, NaiveDateTime};
use regex::Regex;
use std::sync::LazyLock;

fn weekday(now: NaiveDateTime, en: bool) -> &'static str {
    let names = if en {
        [
            "Monday",
            "Tuesday",
            "Wednesday",
            "Thursday",
            "Friday",
            "Saturday",
            "Sunday",
        ]
    } else {
        [
            "понедельник",
            "вторник",
            "среда",
            "четверг",
            "пятница",
            "суббота",
            "воскресенье",
        ]
    };
    names[now.weekday().num_days_from_monday() as usize]
}

pub fn stamp(now: NaiveDateTime, language: Language) -> String {
    format!(
        "{}: {}, {}",
        language.pick("Местное время компьютера", "Current local date and time"),
        now.format("%Y-%m-%d %H:%M"),
        weekday(now, language.is_en())
    )
}

pub(super) fn clock_part(text: &str) -> Option<&str> {
    static ASK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?ix)^
        (?:(?:вера|vera|ну|а|скажи|подскажи|пожалуйста|please|у\s+нас)[,\s]+)*
        (?:(?:како[йе]|какая|который|сколько|что\s+за|назови|покажи|какова)\s+)?
        (?:(?:сегодня|сейчас|щас|счас|у\s+нас|на\s+дворе|текущ[а-яё]+|сегодняшн[а-яё]+)\s+)*
        (год|месяц|день(?:\s+недели)?|число|дата(?:\s+и\s+время)?|время(?:\s+и\s+дата)?|времени|час|часов)
        (?:\s+(?:сегодня|сейчас|щас|счас|у\s+нас|на\s+дворе|идёт|идет|пожалуйста))*
        $").unwrap()
    });
    static EN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?ix)^
        (?:(?:what(?:'s|’s|\s+is)?|tell\s+me|show\s+me)\s+)?
        (?:the\s+)?(?:(?:current|local|today's|today’s)\s+)*
        (year|month|day(?:\s+of\s+the\s+week)?|date(?:\s+and\s+time)?|time(?:\s+and\s+date)?)
        (?:\s+(?:is\s+it|is\s+today|are\s+we\s+in|today|right\s+now|now))*
        $",
        )
        .unwrap()
    });
    let text = text.trim().trim_end_matches(['?', '!', '.', ' ']);
    if text.len() > 200 || !text.contains(' ') {
        return None;
    }
    let captures = ASK.captures(text).or_else(|| EN.captures(text))?;
    captures.get(1).map(|part| part.as_str())
}

pub fn answer(text: &str, now: NaiveDateTime, language: Language) -> Option<String> {
    let part = clock_part(text)?;
    let en = language.is_en();
    let date = now.format(if en { "%Y-%m-%d" } else { "%d.%m.%Y" });
    let day = weekday(now, en);
    let time = now.format("%H:%M");
    Some(match part.to_lowercase().as_str() {
        "year" | "год" => format!("{} {}.", language.pick("Сейчас", "The year is"), now.year()),
        "month" | "месяц" => {
            let month = [
                "январь",
                "февраль",
                "март",
                "апрель",
                "май",
                "июнь",
                "июль",
                "август",
                "сентябрь",
                "октябрь",
                "ноябрь",
                "декабрь",
            ][now.month0() as usize];
            if en {
                now.format("%B %Y").to_string()
            } else {
                format!("Сейчас {month} {} года.", now.year())
            }
        }
        "час" | "часов" | "время" | "времени" | "time" => {
            format!("{} {time}.", language.pick("Сейчас", "It is"))
        }
        value if value.contains(" и ") || value.contains(" and ") => {
            format!("{day}, {date}, {time}.")
        }
        _ => format!("{} {day}, {date}.", language.pick("Сегодня", "Today is")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clock_is_local_and_changes_at_midnight() {
        let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 31)
            .unwrap()
            .and_hms_opt(23, 59, 59)
            .unwrap();
        let next = now + chrono::TimeDelta::seconds(1);
        assert_eq!(
            answer("а какой щас год?", now, Language::Ru).unwrap(),
            "Сейчас 2026."
        );
        assert_eq!(
            answer("какой сейчас день", next, Language::Ru).unwrap(),
            "Сегодня пятница, 01.01.2027."
        );
        assert_eq!(
            answer("который час?", now, Language::Ru).unwrap(),
            "Сейчас 23:59."
        );
        assert_eq!(
            answer("what time is it now?", next, Language::En).unwrap(),
            "It is 00:00."
        );
        for text in [
            "какой сейчас год на Марсе",
            "напиши программу для даты",
            "«какой сейчас день»",
            "сколько времени ехать",
            "what day is Christmas?",
        ] {
            assert!(answer(text, now, Language::Ru).is_none());
        }
    }
}
