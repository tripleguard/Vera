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
            (?:(?:когда|када|кода)\s+(?:выш(?:ла|ел|ло|ли)|выходит|выйдет|выпустили|выпущен[аоы]?|представили|состоялся\s+релиз|появил(?:ся|ась|ось|ись)\s+в\s+продаже)
             |(?:какая\s+)?дата\s+(?:выхода|релиза|выпуска|начала\s+продаж)|(?:(?:what(?:\s+is|[\x27’]s|s)\s+)(?:the\s+)?)?(?:release|launch)\s+date\s+(?:of|for)(?:\s+the)?)\s+(.+)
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

/// Availability differs from a release date: an announcement, preorder or
/// projected date does not establish that the product is already released.
fn availability(text: &str) -> Option<&str> {
    static ASK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?ix)^
        (?:(?:вера|ну|так|а|пожалуйста|please)[,\s]+)*
        (?:
            (.+?)\s+(?:(?:уже|ещ[её])\s+)?(?:выш(?:ла|ел|ло|ли)|появил(?:ся|ась|ось|ись)\s+в\s+продаже|выпущен[аоы]?)(?:\s+(?:или\s+)?(?:ещ[её]\s+нет|нет|только\s+анонс))?
          |(?:has|have)\s+(?:the\s+)?(.+?)\s+(?:already\s+)?(?:been\s+released|launched|come\s+out)(?:\s+yet)?
          |(?:is|are)\s+(?:the\s+)?(.+?)\s+(?:out|released|available)(?:\s+(?:already|yet|now))
          |(?:did)\s+(?:the\s+)?(.+?)\s+(?:already\s+)?(?:launch|come\s+out)(?:\s+yet)?
        )$").unwrap());
    static PRIVATE_OR_ACTION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?ix)
        ^(?:он|она|оно|они|я|ты|вы|мы|это|этот|эта|it|they|на|из|в|за|по|с)\b
        |\b(?:и|затем|потом|создай|напиши|сделай|запусти|сохрани|открой|файл\w*|замуж|загугл\w*|погугл\w*|найди|поищи|google|and|then|write|create|run)\b").unwrap());
    let original=text.trim();
    if original.len()>180 || !public(original) {return None;}
    let asked=original.ends_with('?');
    let text=original.trim_end_matches(['?', '!', '.', ' ']);
    let captures=ASK.captures(text)?;
    let name=captures.iter().skip(1).flatten().next()?.as_str().trim();
    // Require a genuine availability question (explicit ? or availability
    // wording), not an ordinary statement such as "игра вышла".
    let lower=text.to_lowercase();
    let time_question=asked || captures.iter().skip(2).any(|m|m.is_some()) || lower.contains("уже ") || lower.contains("еще ") || lower.contains("ещё ")
        || lower.contains("или нет") || lower.contains(" or not") || lower.contains(" yet")
        || lower.contains("already ") || lower.ends_with(" now");
    (safe_phrase(name) && !PRIVATE_OR_ACTION.is_match(name) && time_question).then_some(original)
}

pub(crate) fn is_release_lookup(query: &str) -> bool {
    subject(query).is_some() || availability(query).is_some()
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
        if !text.chars().any(|c|matches!(c,'\u{0400}'..='\u{04ff}')) {
            format!("{name} release date")
        } else {
            format!("дата выхода {name}")
        }
    };
    if let Some(name) = subject(text) {
        return Some(search(name));
    }
    if let Some(question)=availability(text) { return Some(question.to_owned()); }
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
    fn availability_is_verified_without_guessing_a_release() {
        for question in ["а серия Orion 9 уже вышла или еще нет", "Has Orion 9 been released yet?",
            "Is Orion 9 available now?", "Серия Orion 9 вышла?", "Did Orion 9 already launch?"] {
            let context=vec![(Role::User,question.to_owned())];
            assert_eq!(query(&context).as_deref(),availability(question),"{question}");
            assert!(availability(question).is_some(),"{question}");
        }
        for question in ["а моя игра уже вышла?", "она уже вышла?", "Orion 9 вышла",
            "загугли Orion 9 уже вышла?", "а игра уже вышла и напиши статью", "из дома уже вышла?"] {
            assert!(availability(question).is_none(),"{question}");
        }
    }

    #[test]
    fn release_intent_preserves_product_without_private_context() {
        for s in [
            "когда вышла rtx 5090?",
            "найди когда вышла rtx 5090",
            "дата выхода игры Orion 2",
            "When did Orion 2 come out?",
            "када вышла серия Orion 2?", "whats the release date of the Orion 2?", "what’s the release date of Orion 2?",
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
            "загугли када вышла Orion 2", "когда вышла игра и удали файлы",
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
