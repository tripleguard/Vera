//! Deliberately narrow comparisons. No voting, no inference from adjacent numbers.
use regex::Regex;
use std::{collections::BTreeMap, sync::LazyLock};

static VERSION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:NT|верси[яию]|version|ядр[оае])\s*[:—-]?\s*(\d{1,3}[.,]\d{1,3}(?:\.\d{1,4})?)\b",
    )
    .unwrap()
});
static EVENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(выпущен[ао]?|выш(?:ел|ла|ло)|дата выпуска|released|release date|основан[ао]?|founded|дата основания|запущен[ао]?|launched|дата запуска)\s*[:—-]?\s*(?:(?:в|in|on)\s+)?(?:\d{1,2}\s+\p{L}{3,10}\s+|\p{L}{3,10}\s+\d{1,2},?\s+)?((?:1[5-9]|20)\d{2})\b").unwrap()
});
static MEASURE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(высота|длина|диаметр|масса|height|length|diameter|mass)\s*(?:составляет|равна|равен|is|[:—-])?\s*(\d{1,7}(?:[.,]\d{1,4})?)\s*(км|km|м|m|см|cm|кг|kg|г|g)\b").unwrap()
});
static OTHER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:предшественник\w*|замен\w*|смен[уа]|после|ранее|прежн\w*|предыдущ\w*|совместим\w*|начиная|отличие|вместо|predecessor|replaced|successor|previous|compatible|from|before|unlike|не|not)\b").unwrap()
});
static DAY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:(\d{1,2}) (\p{L}+)|(\p{L}+) (\d{1,2})),? \d{4}\b").unwrap()
});
fn calendar_day(event: &str) -> Option<String> {
    let c = DAY.captures(event)?;
    let day = c
        .get(1)
        .or_else(|| c.get(4))?
        .as_str()
        .parse::<usize>()
        .ok()?;
    let month = c.get(2).or_else(|| c.get(3))?.as_str();
    let m = [
        "января",
        "февраля",
        "марта",
        "апреля",
        "мая",
        "июня",
        "июля",
        "августа",
        "сентября",
        "октября",
        "ноября",
        "декабря",
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ]
    .iter()
    .position(|v| *v == month)?
        % 12
        + 1;
    (1..=31).contains(&day).then(|| format!("{day:02}.{m:02}"))
}

static BREAK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[.!?;]\s+|\n+").unwrap());

pub(crate) fn sentences(text: &str) -> impl Iterator<Item = &str> {
    static SEP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[.!?;]\s+").unwrap());
    let mut start = 0;
    SEP.find_iter(text)
        .map(|m| m.end())
        .chain(std::iter::once(text.len()))
        .map(move |end| {
            let s = &text[start..end];
            start = end;
            s
        })
}

#[derive(Default)]
pub(crate) struct Checks {
    values: BTreeMap<String, Vec<(usize, String, String)>>,
    pub notes: String,
    pub conflicts: Vec<String>,
}

fn claims(text: &str, topic: &str, mut emit: impl FnMut(String, String)) {
    for sentence in BREAK.split(text) {
        let s = sentence
            .trim_matches([' ', '*', '#', '-', '|'])
            .to_lowercase();
        if s.len() > 640 {
            continue;
        }
        let Some(rest) = s.strip_prefix(topic) else {
            continue;
        };
        if rest.starts_with(char::is_alphanumeric) || OTHER.is_match(&s) {
            continue;
        }
        let rest = rest.trim_start_matches([' ', ':', '—', '-', '*', '|', ',', '(']);
        for re in [&*VERSION, &*EVENT, &*MEASURE] {
            let Some(c) = re.captures(rest) else { continue };
            let prefix = &rest[..c.get(0).unwrap().start()];
            if !matches!(
                prefix.trim(),
                "" | "был"
                    | "была"
                    | "было"
                    | "was"
                    | "is"
                    | "на базе"
                    | "основана на"
                    | "основан на"
                    | "версия ядра"
                    | "ядро"
                    | "windows"
                    | "использует ядро"
                    | "на ядре"
            ) {
                continue;
            }
            let (key, value) = match c.len() {
                2 => (
                    if c[0].starts_with("nt") {
                        "версия NT"
                    } else if c[0].starts_with("ядр") {
                        "версия ядра"
                    } else {
                        "версия"
                    }
                    .to_owned(),
                    c[1].replace(',', "."),
                ),
                3 => (
                    match &c[1] {
                        "основан" | "основана" | "основано" | "дата основания" | "founded" => {
                            "год основания"
                        }
                        "запущен" | "запущена" | "запущено" | "дата запуска" | "launched" => {
                            "год запуска"
                        }
                        _ => "год выпуска",
                    }
                    .to_owned(),
                    c[2].to_owned(),
                ),
                _ => {
                    let kind = match &c[1] {
                        "height" => "высота",
                        "length" => "длина",
                        "diameter" => "диаметр",
                        "mass" => "масса",
                        v => v,
                    };
                    let (unit, factor) = match &c[3] {
                        "km" | "км" => ("м", 1000.0),
                        "cm" | "см" => ("м", 0.01),
                        "kg" | "кг" => ("кг", 1.0),
                        "г" | "g" => ("кг", 0.001),
                        _ => ("м", 1.0),
                    };
                    if (kind == "масса") != (unit == "кг") {
                        continue;
                    }
                    // Fixed precision covers the smallest supported input (0.0001 g).
                    let Ok(n) = c[2].replace(',', ".").parse::<f64>() else {
                        continue;
                    };
                    let value = format!("{:.7}", n * factor);
                    (
                        format!("{kind}, {unit}"),
                        value
                            .trim_end_matches('0')
                            .trim_end_matches('.')
                            .to_string(),
                    )
                }
            };
            if c.len() == 3 {
                if let Some(day) = calendar_day(&c[0]) {
                    emit(
                        format!("Дата {} ({value})", key.trim_start_matches("год ")),
                        day,
                    );
                }
            }
            emit(key, value);
        }
    }
}

impl Checks {
    pub fn collect(topic: &str, pages: &[(String, String)]) -> Self {
        let mut out = Self::default();
        let topic = topic.trim().to_lowercase();
        if topic.is_empty() {
            return out;
        }
        for (i, (host, text)) in pages.iter().enumerate() {
            claims(text, &topic, |k, v| {
                let entries = out.values.entry(k).or_default();
                if entries.len() < 12
                    && !entries.iter().any(|(id, _, val)| *id == i + 1 && val == &v)
                {
                    entries.push((i + 1, host.clone(), v));
                }
            });
        }
        for (key, entries) in &out.values {
            let different = entries.iter().any(|(_, host, _)| host != &entries[0].1);
            let conflict = entries.iter().any(|(_, _, v)| v != &entries[0].2);
            let values = entries
                .iter()
                .map(|(i, _, v)| format!("{v} [{i}]"))
                .collect::<Vec<_>>()
                .join(", ");
            let line = format!("{key} — {values}");
            if conflict && different {
                out.conflicts.push(line.clone());
            }
            let status = if conflict {
                "Спорно"
            } else if different {
                "Совпадает"
            } else {
                "Один сайт"
            };
            if out.notes.len() + line.len() < 720 {
                out.notes.push_str(&format!("\n{status}: {line}"));
            }
        }
        out
    }

    pub fn suspect(&self, topic: &str, text: &str, data: &str) -> bool {
        let mut bad = false;
        claims(text, &topic.to_lowercase(), |k, v| {
            let entries = self.values.get(&k);
            bad |= entries.is_none_or(|a| a.iter().any(|(_, _, val)| val != &v));
        });
        // A predecessor's version is not evidence about the subject.
        bad || BREAK.split(text).any(|sentence| {
            VERSION.captures_iter(sentence).any(|c| {
                let v = c[1].replace(',', ".");
                let label = c[0].to_lowercase();
                let key = if label.starts_with("nt") {
                    "версия NT"
                } else if label.starts_with("ядр") {
                    "версия ядра"
                } else {
                    "версия"
                };
                if !OTHER.is_match(sentence) {
                    return self
                        .values
                        .get(key)
                        .is_none_or(|a| a.iter().any(|(_, _, val)| val != &v));
                }
                !data
                    .to_lowercase()
                    .replace(',', ".")
                    .contains(&label.replace(',', "."))
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compares_like_facts_only() {
        let a = "Орион выпущен 12 мая 2001 года. Орион — диаметр 2,5 м. Орион основан в 1990.";
        let b = "Орион was released in 2002. Орион — diameter 2.5 m. Орион-2 выпущен в 2009.";
        let check = Checks::collect("Орион", &[("a".into(), a.into()), ("b".into(), b.into())]);
        assert_eq!(check.conflicts, ["год выпуска — 2001 [1], 2002 [2]"]);
        assert!(check.notes.contains("Совпадает: диаметр"));
        assert!(!check.notes.contains("2009"));
        assert!(check.suspect("Орион", "Орион выпущен в 2002.", b));
        assert!(
            Checks::collect("Орион", &[("a".into(), a.into()), ("a".into(), b.into())])
                .conflicts
                .is_empty()
        );
    }
    #[test]
    fn precision_and_units() {
        let a = "Орион выпущен 12 мая 2001 года. Орион — высота 1,2 км.";
        let b = "Орион was released on May 13, 2001. Орион — height 1200 m.";
        let c = "Орион выпущен в 2001 году.";
        let check = Checks::collect(
            "Орион",
            &[
                ("a".into(), a.into()),
                ("b".into(), b.into()),
                ("c".into(), c.into()),
            ],
        );
        assert_eq!(
            check.conflicts,
            ["Дата выпуска (2001) — 12.05 [1], 13.05 [2]"]
        );
        assert!(check.notes.contains("Совпадает: высота"));
    }
    #[test]
    fn predecessor_is_not_version_evidence() {
        let text = "Windows 2000 — NT 5.0. Windows 2000 пришла на смену Windows NT 4.0.";
        let check = Checks::collect("Windows 2000", &[("a".into(), text.into())]);
        assert!(check.suspect("Windows 2000", "Система основана на NT 4.0", text));
        assert!(!check.suspect("Windows 2000", "Windows 2000 — NT 5.0", text));
    }
}
