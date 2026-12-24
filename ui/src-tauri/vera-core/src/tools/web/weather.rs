use super::{
    http::{Error, Http},
    WebOutput,
};
use crate::tools::ToolResult;
use serde::Deserialize;
use serde_json::Value;
use std::{fs::File, io::Read, path::Path, sync::LazyLock, time::Duration};
use url::Url;

const GEOCODE: &str = "https://geocoding-api.open-meteo.com/v1/search";
const FORECAST: &str = "https://api.open-meteo.com/v1/forecast";

pub(super) fn intent(text: &str) -> Option<(Option<String>, bool)> {
    static ENGLISH: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"(?i)^(?:(?:what(?:'s| is)(?: the)?|show(?: me)?(?: the)?|check(?: the)?)\s+)?(?:weather(?: forecast)?)(?:\s+like)?(?:\s+(?:in|for)\s+([\p{L}][\p{L} ,.-]{0,80}?))?(?:\s+(today|tomorrow|this week|next week))?[.?!]?$").unwrap());
    if let Some(m) = ENGLISH.captures(text.trim()) {
        return Some((m.get(1).map(|city| city.as_str().trim().trim_end_matches([',','.']).to_owned()), m.get(2).is_some_and(|s| !s.as_str().eq_ignore_ascii_case("today"))));
    }
    static WEATHER: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
        r"(?i)^(?:(?:какая|какаяs+сейчас|скажи|покажи|узнай|какой)s+)?(?:прогнозs+погоды|погод[ауы])(?:[\s?!.,]|$)"
    ).unwrap()
    });
    static PERIOD: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"(?i)(?:^|\s)(?:завтра|послезавтра|на\s+неделю|через|вчера|прогноз)(?:\b|$)",
        )
        .unwrap()
    });
    static CITY: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
        r#"(?i)^(?:(?:сейчас|сегодня)\s+)?(?:в\s+|во\s+|для\s+|на\s+)?[«„“"']?([\p{L}\s.,-]{2,100})"#
    ).unwrap()
    });
    let start = WEATHER.find(text)?;
    let forecast = PERIOD.is_match(text);
    let remaining = text[start.end()..].trim();
    let explicit = CITY
        .captures(remaining)
        .and_then(|captures| captures.get(1))
        .map(|city| {
            city.as_str()
                .split_whitespace()
                .take_while(|word| {
                    !matches!(
                        word.trim_matches([',', '.']).to_lowercase().as_str(),
                        "сейчас" | "сегодня" | "завтра" | "вчера" | "послезавтра" | "через"
                    )
                })
                .collect::<Vec<_>>()
                .join(" ")
                .trim_matches([' ', ',', '.'])
                .to_owned()
        })
        .filter(|city| {
            city.chars().filter(|ch| ch.is_alphabetic()).count() >= 2
                && !matches!(
                    city.to_lowercase().as_str(),
                    "сейчас" | "сегодня" | "у меня"
                )
        });
    Some((explicit, forecast))
}

fn saved_city(profile: &Path) -> Option<String> {
    let file = File::open(profile.join("memory.json")).ok()?;
    let mut bytes = Vec::new();
    file.take(128 * 1024 + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() > 128 * 1024 {
        return None;
    }
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
    let data: Value = serde_json::from_slice(bytes).ok()?;
    data.get("profile")?
        .get("город")?
        .as_str()
        .map(str::trim)
        .filter(|city| {
            (2..=100).contains(&city.chars().count())
                && city
                    .chars()
                    .all(|ch| ch.is_alphabetic() || " .,-".contains(ch))
        })
        .map(str::to_owned)
}

#[derive(Deserialize)]
struct Cities {
    #[serde(default)]
    results: Vec<City>,
}

#[derive(Deserialize)]
struct City {
    name: String,
    #[serde(default)]
    country: String,
    #[serde(default)]
    admin1: String,
    latitude: f64,
    longitude: f64,
}

#[derive(Deserialize)]
struct Forecast {
    current: Current,
}

#[derive(Deserialize)]
struct Current {
    time: String,
    temperature_2m: f64,
    apparent_temperature: Option<f64>,
    weather_code: u8,
}

pub(super) async fn execute(
    http: &Http,
    profile: &Path,
    city: Option<String>,
    forecast: bool,
) -> WebOutput {
    if forecast {
        return WebOutput::direct(ToolResult::needs_input(
            "unsupported_period",
            "Этот инструмент показывает текущую погоду. Укажите город для проверки сейчас.".into(),
        ));
    }
    let Some(place) = city.or_else(|| saved_city(profile)) else {
        return WebOutput::direct(ToolResult::needs_input(
            "city_required",
            "Укажите город, например «погода в Казани».".into(),
        ));
    };
    match current(http, &place).await {
        Ok(Some((result, url))) => WebOutput::sourced(ToolResult::ok(result), vec![url], None),
        Ok(None) => WebOutput::direct(ToolResult::needs_input(
            "city_not_found",
            format!("Уточните название города или регион для «{place}»."),
        )),
        Err(error) => WebOutput::network(error),
    }
}

fn candidates(place: &str) -> Vec<String> {
    let folded = place.to_lowercase();
    let bare = match folded.as_str() {
        "москве" => "Москва",
        "санкт-петербурге" | "петербурге" => "Санкт-Петербург",
        "нижнем новгороде" => "Нижний Новгород",
        _ => place,
    };
    let mut variants = vec![bare.to_owned()];
    if bare == place {
        if let Some(stem) = folded.strip_suffix('е') {
            variants.extend([stem.into(), format!("{stem}а")]);
        } else if let Some(stem) = folded.strip_suffix('и') {
            variants.push(format!("{stem}ь"));
        }
    }
    variants
}

async fn current(http: &Http, place: &str) -> Result<Option<(String, Url)>, Error> {
    let (name, region) = place
        .split_once(',')
        .map_or((place, None), |(name, region)| {
            (name.trim(), Some(region.trim().to_lowercase()))
        });
    let mut selected = None;
    for candidate in candidates(name) {
        let mut url = Url::parse(GEOCODE).unwrap();
        url.query_pairs_mut()
            .append_pair("name", &candidate)
            .append_pair("count", "8")
            .append_pair("language", "ru")
            .append_pair("format", "json");
        let response = http
            .get(url, None, 32 * 1024, Duration::from_secs(3))
            .await?;
        if response.clipped {
            return Err(Error::InvalidResponse);
        }
        let cities: Cities =
            serde_json::from_slice(&response.bytes).map_err(|_| Error::InvalidResponse)?;
        let candidate = candidate.to_lowercase();
        selected = cities.results.into_iter().find(|city| {
            city.name.trim_end_matches(['’', '\'']).to_lowercase() == candidate
                && region.as_ref().is_none_or(|region| {
                    city.admin1.to_lowercase().contains(region)
                        || city.country.to_lowercase().contains(region)
                })
                && city.latitude.abs() <= 90.0
                && city.longitude.abs() <= 180.0
        });
        if selected.is_some() {
            break;
        }
    }
    let Some(city) = selected else {
        return Ok(None);
    };
    let mut url = Url::parse(FORECAST).unwrap();
    url.query_pairs_mut()
        .append_pair("latitude", &city.latitude.to_string())
        .append_pair("longitude", &city.longitude.to_string())
        .append_pair(
            "current",
            "temperature_2m,apparent_temperature,weather_code",
        )
        .append_pair("temperature_unit", "celsius")
        .append_pair("timezone", "auto");
    let response = http
        .get(url, None, 32 * 1024, Duration::from_secs(4))
        .await?;
    if response.clipped {
        return Err(Error::InvalidResponse);
    }
    let data: Forecast =
        serde_json::from_slice(&response.bytes).map_err(|_| Error::InvalidResponse)?;
    let current = data.current;
    let Some(time) = super::source_time(&current.time) else {
        return Err(Error::InvalidResponse);
    };
    if !(-125.0..=80.0).contains(&current.temperature_2m) {
        return Err(Error::InvalidResponse);
    }
    let city_name = if city.country.is_empty() {
        city.name
    } else {
        format!("{}, {}", city.name, city.country)
    };
    let mut report = format!(
        "{} · текущая погода на {} по местному времени. {:+.1} °C, {}.",
        super::display_excerpt(&city_name),
        time,
        current.temperature_2m,
        condition(current.weather_code)
    );
    if let Some(feels) = current
        .apparent_temperature
        .filter(|feels| (-160.0..=90.0).contains(feels))
    {
        report.push_str(&format!(" Ощущается как {feels:+.1} °C."));
    }
    Ok(Some((report, response.url)))
}

fn condition(code: u8) -> &'static str {
    match code {
        0 => "ясно",
        1..=2 => "переменная облачность",
        3 => "пасмурно",
        45 | 48 => "туман",
        51..=57 => "морось",
        61..=67 => "дождь",
        71..=77 => "снег",
        80..=82 => "ливневый дождь",
        85 | 86 => "снежные заряды",
        95 | 96 | 99 => "гроза",
        _ => "данных об осадках нет",
    }
}
