use super::{public, safe_phrase, Brief};
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

// Only an explicit public data dependency can precede a file operation.
// The destination is not part of the query. Never infer a topic from file contents.
pub(crate) fn research(text: &str, destination: Option<&str>) -> Result<Option<String>, ()> {
    static REQUEST: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)(?:^|[,;.!]\s*|\s+(?:и|and|затем|then)\s+)(?:найди|поищи|загугли|узнай|проверь в интернете|search for|look up|find online|research)\s+(?:(?:в интернете|в сети|онлайн|online)\s+)?").unwrap()
    });
    static CUT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)[,;!?]|\.\s+|\s+(?:и|and|then|затем)\s+(?:состав\w*|созда\w*|запиш\w*|занес\w*|сохрани\w*|сдела\w*|оформ\w*|подготов\w*|добав\w*|сформиру\w*|make|put|save|write|create|prepare|add|build)\b").unwrap()
    });
    static COMPARE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:сравни|сопоставь|compare)\s+([^,;.!?]+)[,;]").unwrap()
    });
    let Some(m) = REQUEST.find(text) else {
        return Ok(None);
    };
    let prefix = &text[..m.start()];
    if prefix.contains(['«', '“', '"', '`']) || super::web::offline(text) {
        return Ok(None);
    }
    static EXTERNAL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)\b(?:интернете|онлайн|в сети|загугли|online|research|web|цен[уыа]|стоимость|актуальн\w+|курс валют|prices?|current|latest)\b").unwrap()
    });
    if !EXTERNAL.is_match(text) {
        return Ok(None);
    }
    let request = destination.map_or_else(|| text.to_owned(), |file| text.replace(file, ""));
    if !public(&request) {
        return Err(());
    }
    let subject = CUT
        .split(&text[m.end()..])
        .next()
        .unwrap_or("")
        .trim()
        .trim_end_matches('.');
    if !safe_phrase(subject)
        || subject
            .split_whitespace()
            .any(|w| w.contains('.') && w.chars().any(char::is_alphabetic))
    {
        return Err(());
    }
    let query = if let Some(c) = COMPARE.captures(text) {
        format!("{} {subject}", c[1].trim())
    } else {
        subject.to_owned()
    };
    safe_phrase(&query).then_some(Some(query)).ok_or(())
}

impl Brief {
    // Validate only changed cell data. Coordinates, filenames and sheet names
    // are metadata. A matching number alone does not establish factual accuracy.
    pub(crate) fn supports_cells(&self, args: &Value, goal: &str) -> bool {
        static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+(?:[.,]\d+)?").unwrap());
        let source = &self.group.results[0];
        let numbers: std::collections::HashSet<_> = NUMBER
            .find_iter(source)
            .chain(NUMBER.find_iter(goal))
            .map(|n| n.as_str().replace(',', "."))
            .collect();
        let mut nonempty = false;
        for change in args["changes"].as_array().into_iter().flatten() {
            for row in change["values"].as_array().into_iter().flatten() {
                for cell in row.as_array().into_iter().flatten() {
                    let value = match cell {
                        Value::Number(n) => n.to_string(),
                        Value::String(s) => s.clone(),
                        _ => continue,
                    };
                    nonempty |= !value.trim().is_empty();
                    if NUMBER
                        .find_iter(&value)
                        .any(|n| !numbers.contains(&n.as_str().replace(',', ".")))
                    {
                        return false;
                    }
                }
            }
        }
        nonempty
    }
}

#[test]
fn query_is_scoped_to_public_inputs() {
    let q = research(
        "Сравни Альфа и Бета, найди цены в России и составь таблицу Excel",
        None,
    );
    assert_eq!(q.unwrap().unwrap(), "Альфа и Бета цены в России");
    assert_eq!(
        research(
            "Найди в сети население Перу и создай файл result.xlsx",
            Some("result.xlsx")
        )
        .unwrap()
        .unwrap(),
        "население Перу"
    );
    assert!(research("Найди в интернете мой пароль и создай таблицу", None).is_err());
    assert_eq!(
        research("Найди ошибку в проекте и исправь её", None),
        Ok(None)
    );
    assert_eq!(research("Создай таблицу без интернета", None), Ok(None));
    assert_eq!(research("Запиши «найди секрет»", None), Ok(None));
}
