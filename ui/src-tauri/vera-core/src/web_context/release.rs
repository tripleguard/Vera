//! Direct public release questions and short references to the same subject.
use super::{public, safe_phrase};
use crate::Role;
use regex::Regex;
use std::sync::LazyLock;

fn subject(text: &str) -> Option<&str> {
    static ASK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?ix)^
        (?:(?:вера|ну|так|а|пожалуйста|найди|поищи|посмотри|проверь|узнай|скажи|подскажи|в\s+интернете|please|find\s+out)[,\s]+)*
        (?:
            (?:когда\s+(?:выш(?:ла|ел|ло|ли)|выходит|выйдет|выпустили|выпущен[аоы]?|представили|состоялся\s+релиз|появил(?:ся|ась|ось|ись)\s+в\s+продаже)
             |(?:какая\s+)?дата\s+(?:выхода|релиза|выпуска|начала\s+продаж)|release\s+date\s+(?:of|for))\s+(.+)
            |when\s+(?:was|is|were)\s+(.+?)\s+(?:released|launched)
            |when\s+did\s+(.+?)\s+(?:come\s+out|launch)
            |(.+?)\s+release\s+date
        )$").unwrap()
    });
    static EXCLUDE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?ix)
        ^(?:он|она|оно|они|я|ты|вы|мы|это|этот|эта|it|they|на|из|в|за|по|с)\b
        |\b(?:и|затем|потом|создай|напиши|сделай|запусти|сохрани|открой|файл\w*|замуж|and|then|write|create|run)\b").unwrap()
    });
    if text.len() > 360 {
        return None;
    }
    let captures = ASK.captures(text.trim().trim_end_matches(['?', '!', '.', ' ']))?;
    let name = captures.iter().skip(1).flatten().next()?.as_str().trim();
    (safe_phrase(name) && public(text) && !EXCLUDE.is_match(name)).then_some(name)
}

pub(crate) fn query(context: &[(Role, String)]) -> Option<String> {
    static FOLLOW: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?ix)^
        (?:(?:ну|так|а|тогда|пожалуйста|и)[,\s]+)*
        (?:(?:дата\s*[-—:,]?\s*)?когда\s+(?:он|она|они|оно)\s+выш(?:ла|ел|ло|ли)
        |(?:найди|поищи|узнай|проверь)\s+(?:информацию|данные|сведения)\s+(?:о\s+н(?:ей|ём|ем|их)|про\s+н(?:его|её|ее|их))
        |when\s+was\s+it\s+released|find\s+information\s+about\s+it)$").unwrap()
    });
    let ((Role::User, text), history) = context.split_last()? else {
        return None;
    };
    let search = |name: &str| {
        if text.is_ascii() {
            format!("{name} release date")
        } else {
            format!("дата выхода {name}")
        }
    };
    if let Some(name) = subject(text) {
        return Some(search(name));
    }
    if text.len() > 240 || !FOLLOW.is_match(text.trim().trim_end_matches(['?', '!', '.', ' '])) {
        return None;
    }
    // Do not export arbitrary history or model text. Reuse only a validated
    // release subject across a bounded chain of related user questions.
    for (_, previous) in history
        .iter()
        .rev()
        .filter(|(role, _)| *role == Role::User)
        .take(4)
    {
        if let Some(name) = subject(previous) {
            return Some(search(name));
        }
        if crate::local_time::clock_part(previous).is_some() {
            continue;
        }
        if !FOLLOW.is_match(previous.trim().trim_end_matches(['?', '!', '.', ' '])) {
            break;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn release_intent_preserves_product_without_private_context() {
        for s in [
            "когда вышла rtx 5090?",
            "найди когда вышла rtx 5090",
            "дата выхода игры Orion 2",
            "When did Orion 2 come out?",
        ] {
            assert!(subject(s).is_some(), "{s}");
        }
        for s in [
            "когда вышла моя книга",
            "когда она вышла?",
            "когда вышла из дома",
            "найди когда вышла секретная модель",
            "когда вышла игра и напиши статью",
            "когда вышла игра без интернета",
            "напиши код поиска даты выхода",
            "когда вышла C:\\notes.txt",
        ] {
            assert!(subject(s).is_none(), "{s}");
        }
        let mut turns = vec![
            (Role::User, "когда вышла Orion 2?".into()),
            (Role::Assistant, "Секрет".into()),
            (Role::User, "ну так найди информацию о ней".into()),
        ];
        assert_eq!(query(&turns).as_deref(), Some("дата выхода Orion 2"));
        turns.insert(2, (Role::User, "а какой щас год?".into()));
        assert!(query(&turns).is_some());
        turns.insert(2, (Role::User, "Теперь про другое".into()));
        assert!(query(&turns).is_none());
    }
}
