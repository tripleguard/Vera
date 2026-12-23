use super::{
    http::{Error, Http},
    WebOutput,
};
use crate::tools::ToolResult;
use serde::Deserialize;
use std::{collections::BTreeMap, sync::LazyLock, time::Duration};
use url::Url;

const DAILY: &str = "https://www.cbr-xml-daily.ru/daily_json.js";

pub(super) fn intent(text: &str) -> Option<(Option<(String, String)>, bool)> {
    static REQUEST: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
        r"(?i)^(?:(?:какой|покажи|скажи|узнай|текущий)\s+)?курс(?:ы)?(?:[\s?!.]|$)|^exchange rate(?:\s|$)"
    ).unwrap()
    });
    static HISTORY: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)\b(?:вчера|завтра|историческ\w*|на\s+\d|за\s+\d|в\s+\d{4})\b")
            .unwrap()
    });
    let prefix = REQUEST.find(text)?;
    let terms = text[prefix.end()..]
        .split(|ch: char| !ch.is_alphabetic())
        .filter(|term| !term.is_empty())
        .collect::<Vec<_>>();
    if terms
        .first()
        .is_some_and(|word| word.to_lowercase() == "по")
    {
        return None;
    }
    // Qualified names take precedence over a common trailing «доллар» or «рубль».
    let names = [
        ("CAD", &["канадск"][..]),
        ("AUD", &["австралийск"][..]),
        ("HKD", &["гонконг"][..]),
        ("BYN", &["белорус"][..]),
        ("SGD", &["сингапур"][..]),
        ("NZD", &["новозеланд"][..]),
        ("TJS", &["сомони", "сомон"][..]),
        ("USD", &["доллар", "бакс", "dollar"][..]),
        ("EUR", &["евро", "euro"][..]),
        ("CNY", &["юан", "yuan"][..]),
        ("GBP", &["фунт", "pound"][..]),
        ("JPY", &["иен", "йен", "yen"][..]),
        ("CHF", &["франк"][..]),
        ("TRY", &["лир"][..]),
        ("INR", &["руп"][..]),
        ("BRL", &["реал"][..]),
        ("KRW", &["вон"][..]),
        ("AED", &["дирхам"][..]),
        ("KZT", &["тенге"][..]),
        ("AZN", &["манат"][..]),
        ("AMD", &["драм"][..]),
        ("GEL", &["лари"][..]),
        ("KGS", &["сом"][..]),
        ("UZS", &["сум"][..]),
        ("RUB", &["рубл", "ruble"][..]),
        ("PLN", &["злот"][..]),
        ("SEK", &["шведск"][..]),
        ("NOK", &["норвежск"][..]),
    ];
    let mut codes = Vec::new();
    let mut skip = false;
    for (index, word) in terms.iter().enumerate() {
        if skip {
            skip = false;
            continue;
        }
        let lower = word.to_lowercase();
        let code = names
            .iter()
            .find_map(|(code, roots)| {
                if code.eq_ignore_ascii_case(word)
                    || roots.iter().any(|root| {
                        if root.is_ascii() {
                            lower == *root || lower.strip_suffix('s') == Some(*root)
                        } else {
                            lower.starts_with(root)
                        }
                    })
                {
                    Some(*code)
                } else {
                    None
                }
            })
            .or_else(|| {
                (word.len() == 3 && word.bytes().all(|byte| byte.is_ascii_uppercase()))
                    .then_some(*word)
            });
        if let Some(code) = code {
            codes.push(code.to_owned());
            if matches!(code, "CAD" | "AUD" | "HKD" | "BYN" | "SGD" | "NZD")
                && terms.get(index + 1).is_some_and(|next| {
                    let next = next.to_lowercase();
                    next.starts_with("доллар") || next.starts_with("рубл")
                })
            {
                skip = true;
            }
        }
        if codes.len() >= 2 {
            break;
        }
    }
    let pair = match codes.as_slice() {
        [from, to] => Some((from.clone(), to.clone())),
        [from] if from != "RUB" => Some((from.clone(), "RUB".into())),
        _ => None,
    };
    if codes.is_empty()
        && !terms.is_empty()
        && !terms
            .iter()
            .any(|term| term.to_lowercase().starts_with("валют"))
    {
        return None;
    }
    Some((pair, HISTORY.is_match(text)))
}

#[derive(Deserialize)]
struct Day {
    #[serde(rename = "Date")]
    date: String,
    #[serde(rename = "Valute")]
    rates: BTreeMap<String, Rate>,
}

#[derive(Deserialize)]
struct Rate {
    #[serde(rename = "Nominal")]
    nominal: u32,
    #[serde(rename = "Value")]
    rubles: f64,
}

impl Day {
    fn rubles(&self, code: &str) -> Option<(u32, f64)> {
        if code == "RUB" {
            return Some((1, 1.0));
        }
        let rate = self.rates.get(code)?;
        (rate.nominal > 0 && rate.rubles.is_finite() && rate.rubles > 0.0)
            .then_some((rate.nominal, rate.rubles))
    }

    fn exchange(&self, from: &str, to: &str) -> Option<(u32, f64)> {
        let (from_nominal, from_rubles) = self.rubles(from)?;
        let (to_nominal, to_rubles) = self.rubles(to)?;
        if from == to {
            return Some((1, 1.0));
        }
        let (nominal, value) = if to == "RUB" {
            (from_nominal, from_rubles)
        } else {
            (
                1,
                (from_rubles / f64::from(from_nominal)) / (to_rubles / f64::from(to_nominal)),
            )
        };
        (value.is_finite() && value > 0.0).then_some((nominal, value))
    }
}

pub(super) async fn execute(
    http: &Http,
    pair: Option<(String, String)>,
    history: bool,
) -> WebOutput {
    if history {
        return WebOutput::direct(ToolResult::needs_input(
            "unsupported_period",
            "Этот инструмент показывает последний опубликованный курс. Укажите валютную пару."
                .into(),
        ));
    }
    let Some((from, to)) = pair else {
        return WebOutput::direct(ToolResult::needs_input(
            "currency_required",
            "Укажите валюты, например «курс доллара» или «курс EUR к USD».".into(),
        ));
    };
    let response = match http
        .get(
            Url::parse(DAILY).unwrap(),
            None,
            128 * 1024,
            Duration::from_secs(5),
        )
        .await
    {
        Ok(response) => response,
        Err(error) => return WebOutput::network(error),
    };
    let day: Day = match serde_json::from_slice(&response.bytes) {
        Ok(day) if !response.clipped => day,
        _ => return WebOutput::network(Error::InvalidResponse),
    };
    let Some(date) =
        super::source_time(&day.date).and_then(|date| date.get(..10).map(str::to_owned))
    else {
        return WebOutput::network(Error::InvalidResponse);
    };
    let Some((nominal, value)) = day.exchange(&from, &to) else {
        return WebOutput::direct(ToolResult::error(
            "rate_not_found",
            format!("Источник не публикует курс {from} к {to}."),
        ));
    };
    let price = if value >= 1.0 {
        format!("{value:.2}")
    } else if value >= 0.0001 {
        format!("{value:.6}")
    } else {
        format!("{value:.4e}")
    };
    let reply = format!("Курс Банка России на {date}: {nominal} {from} = {price} {to}.");
    WebOutput::sourced(ToolResult::ok(reply), vec![response.url], None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_qualified_names_direction_and_published_nominal() {
        assert_eq!(
            intent("Какой курс канадского доллара к евро?").unwrap().0,
            Some(("CAD".into(), "EUR".into()))
        );
        assert_eq!(
            intent("Курс RUB к USD").unwrap().0,
            Some(("RUB".into(), "USD".into()))
        );
        let day: Day = serde_json::from_str(
            r#"{"Date":"2026-01-03T11:00:00+03:00","Valute":{
            "JPY":{"Nominal":100,"Value":57.0},"USD":{"Nominal":1,"Value":95.0}}}"#,
        )
        .unwrap();
        assert_eq!(day.exchange("JPY", "RUB"), Some((100, 57.0)));
        assert!((day.exchange("JPY", "USD").unwrap().1 - 0.006).abs() < 1e-10);
        assert!(day.exchange("JPY", "EUR").is_none());
    }
}
