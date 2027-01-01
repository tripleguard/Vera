mod currency;
pub(crate) mod digest;
pub(crate) mod facts;
mod html;
mod http;
mod search;
pub(crate) use search::{publisher, Passages};
mod weather;

use crate::{tools::ToolResult, Profile};
pub(crate) use http::{Http,publisher_group};
use serde_json::{json, Value};
use std::{path::Path, sync::LazyLock, time::Duration};
use url::Url;

/// One aggregate network budget for interactive search plus its optional
/// browser recovery. Successful HTTP requests never wait for the deadline.
pub(crate) const INTERACTIVE_SEARCH_NETWORK_BUDGET: Duration = Duration::from_secs(28);

pub(crate) fn public_url(raw: &str) -> Option<Url> {
    Url::parse(raw).ok().filter(http::valid_url)
}

/// Skills use the same public DNS, redirect, retry, proxy and TLS policy as web search.
pub(crate) fn skill_import_client() -> Result<reqwest::Client, String> {
    static HTTP: LazyLock<Http> = LazyLock::new(Http::default);
    HTTP.client().cloned().map_err(|_| "GitHub network client unavailable".into())
}

pub(crate) async fn availability(client: &Http, profile: &Path, url: Url) -> ToolResult {
    let config = match Profile::read_config(profile) {
        Ok(config) => config,
        Err(e) => return ToolResult::error("profile_read", e),
    };
    let domains = http::Domains::from_config(&config["web_search"]);
    let host = url.host_str().unwrap_or_default().to_owned();
    match client
        .get(url, Some(&domains), 0, Duration::from_secs(8))
        .await
    {
        Ok(_) => ToolResult::ok(format!("{host} доступен.")),
        Err(e) => {
            let (code, message) = e.detail();
            ToolResult::error(code, format!("{host} — {message}"))
        }
    }
}

pub(crate) enum WebRequest {
    Weather {
        city: Option<String>,
        forecast: bool,
    },
    Currency {
        pair: Option<(String, String)>,
        history: bool,
    },
    Search(String),
    Page {
        url: Option<String>,
        summarize: bool,
    },
}

/// Desktop-host result for the one-shot private search view. Search page text
/// is never accepted as evidence, and a challenge never starts a second request.
pub enum BrowserSearchResult {
    Links(Vec<String>),
    Unavailable,
    Refused(u16),
    NeedsVerification,
    PolicyBlocked,
}

impl BrowserSearchResult {
    pub(crate) fn notice(&self, language: crate::Language) -> String {
        let detail = match self {
            Self::Refused(status) => if language.is_en() {
                format!("Google returned HTTP {status} to the built-in browser.")
            } else {
                format!("Google вернул встроенному браузеру HTTP {status}.")
            },
            Self::NeedsVerification => language.pick(
                "Google требует ручной проверки.",
                "Google requires manual verification.").to_owned(),
            Self::PolicyBlocked => language.pick(
                "Защита браузера остановила резервный поиск.",
                "The browser's security policy stopped the backup search.").to_owned(),
            Self::Unavailable | Self::Links(_) => return String::new(),
        };
        format!("\n\n{detail} {}", language.pick(
            "Можно открыть Google в обычной вкладке браузера и пройти проверку самостоятельно, если она появится.",
            "You can open Google in a normal browser tab and complete the verification yourself if prompted."))
    }
}

pub(crate) enum BrowserRecovery {
    Verified(WebOutput),
    Notice(BrowserSearchResult),
}

pub(crate) struct WebOutput {
    pub result: ToolResult,
    pub evidence: Option<Value>,
    pub(crate) sources: Vec<Url>,
    pub(crate) conflicts: Vec<String>,
    pub(crate) browser_notice: String,
}

pub(crate) struct ReportSearch {
    http: Http,
    settings: search::Settings,
    end: tokio::time::Instant,
}
impl ReportSearch {
    pub(crate) fn new(http: &Http, profile: &Path, deep: bool) -> Result<Self, String> {
        let config = Profile::read_config(profile)?;
        Ok(Self {
            http: http.research(),
            settings: search::Settings::from_config(&config).for_report(deep),
            // Two subjects share the existing 16-second query window;
            // retain another full 16 seconds for the conditional refinement.
            end: tokio::time::Instant::now()+Duration::from_secs(32),
        })
    }

    pub(crate) fn paused(&self) -> bool { self.http.research_paused() }

    async fn one(&self, topic:&str) -> WebOutput {
        let end = self.end.min(tokio::time::Instant::now()+Duration::from_secs(16));
        if end<=tokio::time::Instant::now() { return WebOutput::network(http::Error::Timeout); }
        if let Some(error)=self.http.research_pause_error() { return WebOutput::network(error); }
        tokio::time::timeout_at(end, search::execute(&self.http,&self.settings,topic)).await
            .unwrap_or_else(|_|WebOutput::network(http::Error::Timeout))
    }

    pub(crate) async fn batch(&self, topics:&[String], stop:&std::sync::atomic::AtomicBool) -> Option<Vec<WebOutput>> {
        use futures_util::future::{select, Either, join_all};
        use std::sync::atomic::Ordering;
        // No detached requests. Dropping the joined futures on cancellation
        // drops HTTP bodies, pending permits, DNS and queued work.
        let cancelled = async {
            while !stop.load(Ordering::Acquire) {
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
        };
        match select(Box::pin(join_all(topics.iter().take(2).map(|q|self.one(q)))), Box::pin(cancelled)).await {
            Either::Left((outputs,_)) if !stop.load(Ordering::Acquire) => Some(outputs),
            _=>None,
        }
    }
}

pub(crate) async fn report_sources(
    http: &Http,
    profile: &Path,
    topic: &str,
    deep: bool,
) -> WebOutput {
    let config = match Profile::read_config(profile) {
        Ok(config) => config,
        Err(error) => return WebOutput::direct(ToolResult::error("profile_read", error)),
    };
    let settings = search::Settings::from_config(&config).for_report(deep);
    tokio::time::timeout(
        Duration::from_secs(16),
        search::execute(http, &settings, topic),
    )
    .await
    .unwrap_or_else(|_| WebOutput::network(http::Error::Timeout))
}

/// Only called from active interactive search. No view or browser state is
/// created by the HTTP-only scheduler, report workers, weather or currency tools.
pub(crate) async fn browser_recovery<F: std::future::Future<Output = BrowserSearchResult>>(
    http: &Http, profile: &Path, query: &str, previous: &[Url], report: bool,
    deadline: tokio::time::Instant, lookup: F,
) -> Option<BrowserRecovery> {
    if tokio::time::Instant::now() >= deadline { return None; }
    let config = Profile::read_config(profile).ok()?;
    let web = &config["web_search"];
    if web.get("enabled").and_then(Value::as_bool) == Some(false)
        || web.get("browser_fallback").and_then(Value::as_bool) == Some(false)
        || !http::Domains::from_config(web).allows(&Url::parse("https://www.google.com/search").ok()?) {
        return None;
    }
    let settings = search::Settings::from_config(&config);
    let settings = if report { settings.for_report(false) } else { settings.for_query(query) };
    match tokio::time::timeout_at(deadline, lookup).await.ok()? {
        BrowserSearchResult::Links(links) => search::recover(http, &settings, query, links, previous, deadline).await.map(BrowserRecovery::Verified),
        BrowserSearchResult::Unavailable => None,
        failure => Some(BrowserRecovery::Notice(failure)),
    }
}

impl WebOutput {
    fn direct(result: ToolResult) -> Self {
        Self::sourced(result, Vec::new(), None)
    }

    fn sourced(result: ToolResult, sources: Vec<Url>, evidence: Option<Value>) -> Self {
        Self {
            result,
            sources,
            conflicts: Vec::new(),
            browser_notice: String::new(),
            evidence,
        }
    }

    fn network(error: http::Error) -> Self {
        let (code, message) = error.detail();
        let mut result = ToolResult::error(code, message);
        result.started = error != http::Error::UnsafeUrl;
        Self::direct(result)
    }

    pub fn answer(&self, generated: Option<&str>) -> String {
        self.answer_with_note(generated, "")
    }

    pub(crate) fn answer_with_note(&self, generated: Option<&str>, note: &str) -> String {
        let answer = generated
            .map(str::trim)
            .filter(|answer| usable_synthesis(answer) && grounded_summary(answer, &self.result.message))
            .unwrap_or(&self.result.message);
        format!("{answer}{note}{}{}", self.browser_notice, self.source_note())
    }
    pub(crate) fn source_note(&self) -> String {
        if self.sources.is_empty() || self.result.error_code == Some("source_unavailable") {
            return String::new();
        }
        let links = self
            .sources
            .iter()
            .map(|url| {
                url.as_str()
                    .replace('(', "%28")
                    .replace(')', "%29")
                    .replace(',', "%2C")
            })
            .collect::<Vec<_>>()
            .join(" ");
        let note = if self.conflicts.is_empty() {
            String::new()
        } else {
            format!("\n\nИсточники расходятся.\n{}", self.conflicts.join("\n"))
        };
        format!("{note}\n\n(источники: {links})")
    }
}

pub(crate) fn public_topic(topic: &str) -> bool {
    static LOCAL: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?ix)
        \b(?:
           мо(?:й|я|ё|е|и|ю|е[йм]|ём|их|им|ему|его|ими)|наш(?:а|е|и|у|ей|их|ем|им|его|ему|ими)?|личн\w*|конфиденциальн\w*|секретн\w*
          |вложен\w*|прикрепл\w*|приложенн\w*|предоставленн\w*|переписк\w*|присланн\w*
          |(?:этому|данному|следующему|этому\s+же)\s+(?:тексту|документу|файлу|материалу)
          |(?:только|исключительно)\s+(?:по|из|на\s+основе)
          |вымышленн\w*|придуманн\w*|из\s+головы|my|our|private|personal|confidential|secret|attached|attachment|uploaded|internal|local\s+(?:file|folder|document)|conversation
        )\b|\.(?:docx?|pptx?|xlsx?|pdf|txt|md)\b").unwrap()
    });
    !LOCAL.is_match(topic)
}

pub(crate) fn offline(text: &str) -> bool {
    static OFFLINE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)\b(?:офлайн|оффлайн|offline|(?:no|without)\s+(?:internet|web|online|network|search)|(?:do\s+not|don['’]t)\s+(?:search|browse|use\s+(?:the\s+)?(?:web|internet|network))|без\s+(?:использования\s+)?(?:интернета|сети|веб[- ]?поиска|онлайн[- ]?поиска|поиска(?:\s+в\s+(?:интернете|сети))?)|не\s+(?:ищи|пользуйся|выходи|проверяй|используй|использовать|обращайся)\s+(?:(?:в|к)\s+)?(?:интернет\w*|сет[ьи]|веб[- ]?поиск\w*|поиск\w*))\b").unwrap()
    });
    OFFLINE.is_match(text)
}

impl WebRequest {
    pub fn parse(text: &str) -> Option<Self> {
        static LEAD: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(r"(?i)^(?:(?:вера|vera)[, ]+)?(?:(?:пожалуйста|please)[, ]+)?").unwrap()
        });
        static SEARCH: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(
            r"(?ix)^(?:
                (?:search\s+(?:the\s+)?(?:web|internet)(?:\s+for)?|look\s+online\s+for|web\s+search|(?:найди|поищи|проверь|посмотри|узнай|поиск)\s+(?:в\s+интернете|в\s+сети|онлайн)|веб-поиск)
                    \b[\s,:—-]*(?:по\s+запросу\s+)?
              | (?:найди|поищи|узнай)\b[\s,:—-]+
                    (?:что\s+такое|кто\s+так(?:ой|ая|ие)|(?:информацию|сведения|данные)\s+(?:о|об|про))\s+
            )"
        ).unwrap()
        });
        static PAGE: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(
            r"(?i)^(?:read (?:this )?(?:page|url)|summarize (?:this )?(?:page|url)|прочитай|открой и прочитай|извлеки|извлечь|вытащи|перескажи|кратко перескажи|кратко изложи|суммируй|о ч[её]м|что написано|текст (?:страницы|сайта|по ссылке))\b"
        ).unwrap()
        });
        static SUMMARY: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(
                r"(?i)\b(?:summarize|summarise|briefly|перескажи|изложи|суммируй|о ч[её]м|кратк\w*|выдели главное|резюмируй)\b",
            )
            .unwrap()
        });
        let text = text.trim();
        if offline(text) {
            return None;
        }
        let text = &text[LEAD.find(text)?.end()..];
        if let Some(prefix) = SEARCH.find(text) {
            let query = target(&text[prefix.end()..]);
            return Some(Self::Search(html::trim_bytes(query.to_owned(), 600)));
        }
        if PAGE.is_match(text) {
            if let Some(url) = first_url(text) {
                return Some(Self::Page {
                    url: Some(url),
                    summarize: SUMMARY.is_match(text),
                });
            }
            if text.to_lowercase().contains("страниц") || text.to_lowercase().contains("по ссылке")
            {
                return Some(Self::Page {
                    url: None,
                    summarize: false,
                });
            }
        }
        if let Some((city, forecast)) = weather::intent(text) {
            return Some(Self::Weather { city, forecast });
        }
        if let Some((pair, history)) = currency::intent(text) {
            return Some(Self::Currency { pair, history });
        }
        None
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Weather { .. } => "weather",
            Self::Currency { .. } => "currency",
            Self::Search(_) => "web_search",
            Self::Page { .. } => "extract_web_page",
        }
    }

    pub fn arguments(&self) -> Value {
        match self {
            Self::Weather { city, .. } => json!({"city":city}),
            Self::Currency { pair, .. } => json!({"pair":pair}),
            Self::Search(query) => json!({"query":query}),
            Self::Page { url, summarize } => json!({"url":url,"summarize":summarize}),
        }
    }

    pub async fn execute(self, http: &Http, profile: &Path) -> WebOutput {
        let task = async {
            match self {
                Self::Weather { city, forecast } => {
                    weather::execute(http, profile, city, forecast).await
                }
                Self::Currency { pair, history } => currency::execute(http, pair, history).await,
                Self::Search(query) if query.trim().is_empty() => {
                    WebOutput::direct(ToolResult::needs_input(
                        "query_required",
                        "Укажите, что искать в интернете.".into(),
                    ))
                }
                Self::Search(query) => {
                    let config = match Profile::read_config(profile) {
                        Ok(config) => config,
                        Err(error) => {
                            return WebOutput::direct(ToolResult::error("profile_read", error))
                        }
                    };
                    search::execute(http, &search::Settings::from_config(&config).for_query(&query), &query).await
                }
                Self::Page {
                    url: Some(url),
                    summarize,
                } => {
                    let Ok(url) = Url::parse(&url) else {
                        return WebOutput::network(http::Error::UnsafeUrl);
                    };
                    let config = match Profile::read_config(profile) {
                        Ok(config) => config,
                        Err(error) => {
                            return WebOutput::direct(ToolResult::error("profile_read", error))
                        }
                    };
                    search::extract(
                        http,
                        &search::Settings::from_config(&config),
                        url,
                        summarize,
                    )
                    .await
                }
                Self::Page { url: None, .. } => WebOutput::direct(ToolResult::needs_input(
                    "url_required",
                    "Укажите адрес страницы HTTP или HTTPS.".into(),
                )),
            }
        };
        match tokio::time::timeout(Duration::from_secs(16), task).await {
            Ok(result) => result,
            Err(_) => WebOutput::network(http::Error::Timeout),
        }
    }
}

pub(crate) fn target(text: &str) -> &str {
    let text = text.trim();
    if let Some(close) = text.chars().next().and_then(super::local_path::end_quote) {
        if let Some((query, tail)) =
            text[text.chars().next().unwrap().len_utf8()..].split_once(close)
        {
            if tail.trim().is_empty() || tail.trim_start().starts_with(['.', '?', '!']) {
                return query.trim();
            }
        }
    }
    text.split_once(". ")
        .map_or(text, |(query, _)| query)
        .trim_matches([' ', '.', '?', '!'])
}

fn first_url(text: &str) -> Option<String> {
    static URL: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r#"(?i)https?://[^\s<>"«»“”'`]+"#).unwrap());
    let mut raw = URL
        .find(text)?
        .as_str()
        .trim_end_matches(['.', ',', ';', '!', '?', ']']);
    while raw.ends_with(')') && raw.matches(')').count() > raw.matches('(').count() {
        raw = &raw[..raw.len() - 1];
    }
    Some(raw.to_owned())
}

fn source_time(time: &str) -> Option<String> {
    let bytes = time.as_bytes();
    let [a, b, c, d, b'-', e, f, b'-', g, h, ..] = bytes else {
        return None;
    };
    if ![a, b, c, d, e, f, g, h].into_iter().all(u8::is_ascii_digit) {
        return None;
    }
    let date = time.get(..10)?;
    if let [b'T' | b' ', a, b, b':', c, d, ..] = &bytes[10..] {
        if [a, b, c, d].into_iter().all(u8::is_ascii_digit) {
            return Some(format!("{date} {}", &time[11..16]));
        }
    }
    Some(date.to_owned())
}

// Conservative screening of short factual answers. Fall back to the existing
// escaped source extracts, never splice individual sentences or discard negations.
pub(crate) fn grounded_summary(answer: &str, excerpt: &str) -> bool {
    use std::collections::HashSet;
    static TERMS: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"[\p{L}\d]+(?:[-.,][\p{L}\d]+)*").unwrap()
    });
    let text = excerpt.to_lowercase();
    let words: HashSet<_> = TERMS.find_iter(&text).map(|m| m.as_str()).collect();
    let short = words.len() <= 60;
    let answer = answer.to_lowercase();
    if TERMS.find_iter(&answer).any(|term| {
        let word = term.as_str();
        word.chars().any(|c| c.is_numeric()) && !words.contains(word)
    }) {
        return false;
    }
    !short || answer.split(['.', '!', '?', '\n']).all(|sentence| {
        let mut matched = 0;
        let mut missing = 0;
        for term in TERMS.find_iter(sentence) {
            let word = term.as_str();
            if words.contains(word) {
                matched += 1;
            } else if word.chars().count() >= 4 {
                missing += 1;
            }
        }
        missing <= 1 || missing <= matched
    })
}

pub(crate) fn usable_synthesis(answer: &str) -> bool {
    let lower = answer.to_ascii_lowercase();
    !answer.is_empty()
        && !lower.contains("https://")
        && !lower.contains("http://")
        && !lower.contains("www.")
        && !lower.contains("](")
}

pub(crate) fn display_excerpt(text: &str) -> String {
    // The existing renderer treats literal web URLs inside a reply as sources.
    // Keep URLs mentioned by a page readable without assigning them citation status.
    static LINKS: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new("(?i)(https?):/{2}").unwrap());
    html::markdown_text(&LINKS.replace_all(text, "$1[:]//"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unread_search_hits_are_not_cited_as_verified_sources() {
        let url=Url::parse("https://example.org/unread").unwrap();
        let output=WebOutput::sourced(ToolResult::partial("source_unavailable","Unread link".into()),vec![url],None);
        assert_eq!(output.answer(None),"Unread link");
    }

    #[test]
    fn reject_unsupported_details_and_changed_numbers() {
        let source = "Станция. Код наблюдения АБ-172.";
        assert!(grounded_summary("Код — **АБ-172**.", source));
        assert!(!grounded_summary("Код АБ-172. Измеряет температуру воздуха каждые сутки.", source));
        assert!(!grounded_summary("Код АБ-17.", source));
    }

    #[test]
    fn informational_search_keeps_entity_and_location() {
        for (text, query) in [
            ("найди, что такое мобайл тренд", "мобайл тренд"),
            (
                "найди, что такое мобайл тренд (провайдер в Невинномысске)",
                "мобайл тренд (провайдер в Невинномысске)",
            ),
            (
                "Поищи информацию о «Северном маяке» в Мурманске.",
                "«Северном маяке» в Мурманске",
            ),
            ("Узнай, кто такая Ада Лавлейс?", "Ада Лавлейс"),
        ] {
            assert_eq!(WebRequest::parse(text).unwrap().arguments()["query"], query);
        }
        for text in [
            "Найди файл Отчёт",
            "Что такое Rust?",
            "Напиши парсер поиска",
            "Найди, что такое Rust без интернета",
        ] {
            assert!(WebRequest::parse(text).is_none());
        }
    }

    #[test]
    fn routes_explicit_web_requests_without_fetching_urls_in_code_examples() {
        for (text, name) in [
            ("Погода в Казани сейчас.", "weather"),
            ("Какой курс евро к доллару?", "currency"),
            (
                "Найди в интернете «Rust язык». Объясни коротко.",
                "web_search",
            ),
            (
                "Кратко перескажи страницу https://example.org/article.",
                "extract_web_page",
            ),
        ] {
            assert_eq!(WebRequest::parse(text).unwrap().name(), name);
        }
        for text in [
            "Напиши парсер для https://example.org",
            "«Погода в Москве»",
            "Прочитай файл D:\\work\\sample.txt",
            "Найди в интернете котов, но без интернета",
        ] {
            assert!(WebRequest::parse(text).is_none(), "{text}");
        }
    }
}
