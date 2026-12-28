//! Explicit output constraints. Historical text is data, never permission to act.
use crate::{Role, TurnInput};
use regex::Regex;
use std::sync::LazyLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Change {
    Replace,
    Amend,
    Close,
    Other,
}

pub(crate) fn change(text: &str) -> Change {
    let line = text.trim_start();
    if line.starts_with(['"', '«', '\'', '`', '>'])
        || line.lines().next().is_some_and(|s| s.ends_with('?'))
    {
        return Change::Other;
    }
    let lower = line.chars().take(80).collect::<String>().to_lowercase();
    let starts = |markers: &[&str]| {
        markers.iter().any(|m| {
            lower.strip_prefix(m).is_some_and(|tail| {
                tail.is_empty() || tail.starts_with([' ', ':', '.', ',', '!', '\n', '—'])
            })
        })
    };
    if starts(&[
        "новая задача",
        "другая задача",
        "смена задачи",
        "новая цель",
        "new task",
        "new goal",
        "switch tasks",
    ]) {
        Change::Replace
    } else if starts(&[
        "отмени задачу",
        "задача отменена",
        "задача завершена",
        "забудь задачу",
        "cancel the task",
        "cancel task",
        "task complete",
        "/forget-plan",
        "/забыть-план",
    ]) {
        Change::Close
    } else if starts(&[
        "изменение требований",
        "уточнение",
        "поправка",
        "измени требования",
        "теперь вместо",
        "замени требование",
        "correction",
        "update the requirements",
        "change of requirements",
        "instead of",
    ]) {
        Change::Amend
    } else {
        Change::Other
    }
}

#[derive(Debug)]
pub(crate) enum Format {
    Json(Vec<String>),
    Row {
        delimiter: char,
        columns: Vec<String>,
    },
    Line,
    Table {
        rows: usize,
        columns: usize,
        delimiter: char,
    },
}

static DIRECTIVE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?i)(?:^|[.!?;:\n]\s*|,\s*)(?:ответь|верни|выведи|выдай|ответ|reply|return|output|respond)(?:\s+(?:только|строго|ровно|only|exactly|in|в))*\s+(json\b|(?:одну|одной|1)\s+строк(?:у|ой|е)\b|(?:one|a single|1) line\b)").unwrap()
});
static TEMPLATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?i)(?:^|[.!?;:\n]\s*|,\s*)(?:формат (?:ответа|строки)|(?:answer|output|row) format)\s*:\s*([^\n]+)").unwrap()
});

impl Format {
    fn row(spec: &str) -> Option<Self> {
        let spec = spec.trim().trim_end_matches('.').trim_matches('`');
        let delimiter = ['|', ';', ',', '\t']
            .into_iter()
            .find(|&d| spec.contains(d))?;
        let columns: Vec<_> = spec.split(delimiter).map(|s| s.trim().to_owned()).collect();
        ((2..=32).contains(&columns.len())
            && columns.iter().all(|s| !s.is_empty() && s.len() <= 100)
            && columns.iter().any(|s| placeholder(s)))
        .then_some(Self::Row { delimiter, columns })
    }

    fn explicit(text: &str) -> bool {
        text.len() <= 16384
            && !text.contains("```")
            && !text.trim_start().starts_with(['"', '«', '\'', '`', '>'])
    }

    fn parse(text: &str) -> Option<Self> {
        if !Self::explicit(text) {
            return None;
        }
        if let Some(c) = TEMPLATE.captures(text) {
            return Self::row(&c[1]);
        }
        let m = DIRECTIVE.captures(text)?.get(1)?;
        if !m.as_str().eq_ignore_ascii_case("json") {
            return Some(Self::Line);
        }
        let tail = text[m.end()..].trim();
        Some(Self::json(tail))
    }

    fn json(tail: &str) -> Self {
        let fields = tail
            .split_once(':')
            .filter(|(label, _)| {
                matches!(
                    label.trim().to_lowercase().as_str(),
                    "с полями" | "с ключами" | "with keys" | "with fields"
                )
            })
            .map_or_else(Vec::new, |(_, rest)| {
                let list = rest
                    .split_once(". ")
                    .map_or(rest, |(list, _)| list)
                    .split(['\n', ';'])
                    .next()
                    .unwrap_or_default();
                list.trim()
                    .trim_end_matches('.')
                    .split(',')
                    .map(|s| s.trim().trim_matches(['"', '`']).to_owned())
                    .filter(|s| !s.is_empty())
                    .collect()
            });
        Self::Json(fields)
    }

    pub(crate) fn file(text: &str) -> Option<Self> {
        static FILE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)(?:^|[.!?;:\n]\s*|,\s*)(?:формат файла|file format)\s*:\s*([^\n]+)")
                .unwrap()
        });
        if !Self::explicit(text) {
            return None;
        }
        let spec = FILE
            .captures(text)?
            .get(1)?
            .as_str()
            .trim()
            .trim_end_matches('.');
        if spec
            .get(..4)
            .is_some_and(|s| s.eq_ignore_ascii_case("json"))
            && (spec.len() == 4 || spec[4..].starts_with(char::is_whitespace))
        {
            return Some(Self::json(spec[4..].trim()));
        }
        Self::row(spec)
    }

    // Infer a rectangular table only when both dimensions and a separator
    // are explicit. Never infer cell values from the requested dimensions.
    pub(crate) fn table(text: &str) -> Option<Self> {
        static ROWS: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)\b(\w+)\s+(?:строк(?:и|у|а)?|rows?|lines?)\b").unwrap()
        });
        static COLUMNS: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
            r"(?i)\b(?:(\w+)\s+(?:столбц(?:а|ов)|пол(?:я|ей)|значени[яй]|columns?|fields?|values?)|(?:в каждой строке|each (?:row|line))[^\n.!?;]{0,40}?\b(пара|pair))\b").unwrap()
        });
        if !Self::explicit(text) || text.contains(['«', '"', '>', '<']) {
            return None;
        }
        let mut counts = ROWS
            .captures_iter(text)
            .filter_map(|m| crate::tools::cardinal(&m[1]));
        let rows = counts.next()?;
        let mut widths = COLUMNS.captures_iter(text).filter_map(|m| {
            if m.get(2).is_some() {
                Some(2)
            } else {
                crate::tools::cardinal(&m[1])
            }
        });
        let columns = widths.next()?;
        if counts.next().is_some()
            || widths.next().is_some()
            || !(1..=4096).contains(&rows)
            || !(2..=128).contains(&columns)
        {
            return None;
        }
        let lower = text.to_lowercase();
        let mut possible = [
            (',', "через запятую", "comma-separated"),
            (';', "через точку с запятой", "semicolon-separated"),
            ('\t', "табуляцией", "tab-separated"),
            ('|', "вертикальной чертой", "pipe-separated"),
        ]
        .into_iter()
        .filter(|(_, a, b)| lower.contains(a) || lower.contains(b));
        let delimiter = possible.next()?.0;
        possible.next().is_none().then_some(Self::Table {
            rows: rows as usize,
            columns: columns as usize,
            delimiter,
        })
    }

    pub(crate) fn prepare_file(&self, content: &mut String, new_file: bool) -> bool {
        if let Self::Table {
            rows,
            columns,
            delimiter,
        } = *self
        {
            if content.contains('"') {
                return false;
            }
            let valid = |field: &str| !field.trim().is_empty();
            if content.lines().count() == rows {
                return content.lines().all(|l| {
                    l.split(delimiter).count() == columns && l.split(delimiter).all(valid)
                });
            }
            // One flattened record can be reflowed without guessing missing data.
            // Replacing an ASCII delimiter with LF keeps byte lengths unchanged.
            if !new_file || content.lines().count() != 1 {
                return false;
            }
            let line = content.trim_end_matches(['\r', '\n']);
            if line.split(delimiter).count() != rows * columns || !line.split(delimiter).all(valid)
            {
                return false;
            }
            let mut field = 0;
            *content = content
                .chars()
                .map(|ch| {
                    if ch == delimiter {
                        field += 1;
                        if field % columns == 0 {
                            return '\n';
                        }
                    }
                    ch
                })
                .collect();
            return true;
        }
        match self {
            Self::Json(keys) => Self::valid_json(content, keys),
            _ => {
                !content.is_empty() && content.lines().all(|l| self.check(l).as_deref() == Some(l))
            }
        }
    }

    fn valid_json(text: &str, keys: &[String]) -> bool {
        serde_json::from_str::<serde_json::Value>(text)
            .is_ok_and(|value| keys.iter().all(|k| value.get(k).is_some()))
    }

    pub(crate) fn answer(input: &TurnInput) -> Option<Self> {
        let (_, text) = input.context.last()?;
        if input.skill.is_some() || input.attachment.is_some() || input.evidence.is_some() {
            return None;
        }
        if change(text) == Change::Close {
            return None;
        }
        // A conditional final instruction belongs to the later turn that requests it.
        if text.len() > 16384 {
            return None;
        }
        let lead = text
            .trim_start()
            .chars()
            .take(32)
            .collect::<String>()
            .to_lowercase();
        if ["when ", "if ", "когда ", "если "]
            .iter()
            .any(|prefix| lead.starts_with(prefix))
        {
            return None;
        }
        if let Some(spec) = Self::parse(text) {
            return Some(spec);
        }
        let last = text.trim().trim_end_matches(['.', '!']).to_lowercase();
        if last.len() > 180
            || ![
                "заверши",
                "теперь заверши",
                "выведи итог",
                "дай итог",
                "finish",
                "finalize",
                "give the final",
            ]
            .iter()
            .any(|s| last == *s || last.strip_prefix(s).is_some_and(|v| v.starts_with(' ')))
        {
            return None;
        }
        let recent = input
            .context
            .iter()
            .rev()
            .skip(1)
            .filter(|(r, _)| *r == Role::User)
            .map(|(_, s)| s.as_str());
        let prior = input
            .view
            .checkpoint
            .iter()
            .filter(|cp| !cp.items.iter().any(|i| i.kind == "closed_request"))
            .flat_map(|cp| cp.items.iter().rev())
            .filter(|i| {
                matches!(
                    i.kind.as_str(),
                    "original_request" | "revision" | "closed_request"
                )
            })
            .map(|i| i.quote.as_str());
        for t in recent.chain(prior) {
            if let Some(spec) = Self::parse(t) {
                return Some(spec);
            }
            if matches!(change(t), Change::Replace | Change::Close | Change::Amend) {
                break;
            }
        }
        None
    }

    pub(crate) fn check(&self, draft: &str) -> Option<String> {
        let text = draft.trim();
        let text = text
            .strip_prefix("```")
            .and_then(|s| s.strip_suffix("```"))
            .and_then(|s| s.split_once('\n'))
            .filter(|(tag, _)| matches!(tag.trim(), "" | "json" | "text" | "csv"))
            .map_or(text, |(_, body)| body.trim());
        if text.is_empty() {
            return None;
        }
        match self {
            Self::Json(keys) => Self::valid_json(text, keys).then(|| text.to_owned()),
            Self::Table { .. } => None,
            Self::Line => (!text.contains(['\n', '\r'])).then(|| text.to_owned()),
            Self::Row { delimiter, columns } => {
                let body = text.trim_matches('`');
                if body.contains(['\n', '\r']) {
                    return None;
                }
                let mut fields: Vec<_> = body.split(*delimiter).map(str::trim).collect();
                // Only repair a missing separator when literal boundaries and arity are unambiguous.
                if fields.len() + 1 == columns.len()
                    && !placeholder(&columns[0])
                    && placeholder(&columns[1])
                {
                    let suffix = fields[0].strip_prefix(&columns[0])?.trim();
                    fields[0] = &columns[0];
                    fields.insert(1, suffix);
                }
                if fields.len() != columns.len()
                    || !fields.iter().zip(columns).all(|(&v, c)| {
                        !v.is_empty() && !placeholder(v) && (placeholder(c) || v == c)
                    })
                {
                    return None;
                }
                Some(fields.join(&delimiter.to_string()))
            }
        }
    }
}

fn placeholder(s: &str) -> bool {
    s.len() > 2
        && ((s.starts_with('{') && s.ends_with('}')) || (s.starts_with('<') && s.ends_with('>')))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_formats_only() {
        for s in [
            "Не отвечай JSON",
            "Explain JSON",
            "«Верни только JSON»",
            "Что значит новая задача?",
        ] {
            assert!(Format::parse(s).is_none());
            assert_eq!(change(s), Change::Other);
        }
        let format =
            Format::parse("Заверши. Верни только JSON с полями: a, B. Не меняй регистр.").unwrap();
        assert_eq!(
            format.check("```json\n{\"a\":2,\"B\":3}\n```").as_deref(),
            Some(r#"{"a":2,"B":3}"#)
        );
        assert!(format.check(r#"{"a":2,"b":3}"#).is_none());
        assert!(Format::parse("Ответь одной строкой")
            .unwrap()
            .check("abc\ndef")
            .is_none());
        let row = Format::parse("Формат ответа: P|{x}|<y>").unwrap();
        assert_eq!(row.check("P12|34").as_deref(), Some("P|12|34"));
        for bad in ["Q|12|34", "P||34", "P|12", "P|12|34|56", "P|{x}|34"] {
            assert!(row.check(bad).is_none());
        }
    }

    #[test]
    fn reshape_only_new_unambiguous_rectangles() {
        for prompt in [
            "Запиши три строки. В каждой строке пара чисел через запятую.",
            "Write 3 rows with 2 comma-separated fields. 2 columns.",
        ] {
            let spec = Format::table(prompt).expect(prompt);
            let mut data = "1,2,3,4,5,6".to_owned();
            assert!(!spec.prepare_file(&mut data, false));
            assert!(spec.prepare_file(&mut data, true));
            assert_eq!(data, "1,2\n3,4\n5,6");
            for bad in ["1,2,3", "1,2,,4,5,6", "1,2\n3,4,5,6", "\"1,2\",3,4,5,6"] {
                assert!(!spec.prepare_file(&mut bad.to_owned(), true));
            }
        }
        assert!(Format::table("Write 3 rows with comma-separated values.").is_none());
    }

    #[test]
    fn reject_invalid_content_before_writing() {
        let dir = tempfile::tempdir().unwrap();
        let spec = Format::file("Создай файл. Формат файла: Z|{id}").unwrap();
        let result = crate::tools::project::record_change(
            dir.path(),
            serde_json::json!({"path":"data.txt","content":"Z|1\nwrong"}),
            false,
            false,
            Some(&spec),
            &std::sync::atomic::AtomicBool::new(false),
            |_, _, _| panic!("invalid write recorded"),
        );
        assert_eq!(result.error_code, Some("output_format"));
        assert!(!dir.path().join("data.txt").exists());
    }
}
