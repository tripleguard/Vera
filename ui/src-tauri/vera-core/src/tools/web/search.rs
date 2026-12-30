use super::{
    html::{self, Hit, Page},
    http::{Domains, Error, Http},
    WebOutput,
};
use crate::tools::ToolResult;
use serde_json::{json, Value};
use std::{time::Duration, collections::HashMap, sync::{Arc,Mutex}};
use url::Url;

const BRAVE: &str = "https://search.brave.com/search";
const DDG: &str = "https://lite.duckduckgo.com/lite/";
const ENGINE_BYTES: usize = 180 * 1024;
const MAX_SOURCES: usize = 3;
const PAGE_SUMMARY_BYTES: usize = 2200;

pub(super) struct Settings {
    domains: Domains,
    max_sources: usize,
    candidates: usize,
    page_bytes: usize,
    report_bytes: usize,
    page_text: usize,
    focus: Option<String>,
    total_text: usize,
    page_time: Duration,
    report: bool,
    deep: bool,
    report_pages: Mutex<HashMap<Url, Arc<tokio::sync::OnceCell<Result<Page, Error>>>>>,
}

impl Settings {
    pub fn from_config(config: &Value) -> Self {
        let config = config.get("web_search").unwrap_or(&Value::Null);
        let number =
            |name, default| config.get(name).and_then(Value::as_u64).unwrap_or(default) as usize;
        let max_sources = number("max_sources", MAX_SOURCES as u64).clamp(1, MAX_SOURCES);
        Self {
            domains: Domains::from_config(config),
            report: false,
            focus: None,
            deep: false,
            report_pages: Mutex::new(HashMap::new()),
            max_sources,
            candidates: max_sources * number("oversample_links_factor", 2).clamp(1, 2),
            page_bytes: number("max_bytes_per_page", 70_000).clamp(4096, 96 * 1024),
            // Reports need facts beyond style-heavy headers. Ordinary searches keep their small cap.
            // Honour an explicit page-size limit; otherwise permit a bounded larger research window.
            report_bytes: config.get("max_bytes_per_page").and_then(Value::as_u64).map_or(384*1024,|b|(b as usize).clamp(4096,384*1024)),
            page_text: number("per_page_limit", 1200).clamp(320, 1800),
            total_text: number("total_context_limit", 3600).clamp(600, 4400),
            page_time: Duration::from_secs_f64(
                config
                    .get("page_timeout_sec")
                    .and_then(Value::as_f64)
                    .unwrap_or(3.0)
                    .clamp(1.0, 5.0),
            ),
        }
    }

    pub(super) fn for_query(mut self, query: &str) -> Self {
        if crate::web_context::release::is_release_lookup(query) {
            self.page_bytes = self.report_bytes.min(192 * 1024);
            self.focus = Some(format!("{query} release released launch launched дата вышла начало продаж"));
        }
        self
    }

    pub(super) fn for_report(mut self, deep: bool) -> Self {
        self.report = true;
        self.deep = deep && self.max_sources > 1 && self.candidates > self.max_sources;
        // Allocate space after we know how many distinct pages were readable.
        self.page_bytes=self.report_bytes;
        self.page_text = self.page_bytes.min(65536);
        self
    }

    async fn page(&self, http: &Http, url: Url, limit: usize) -> Result<Page, Error> {
        let fetch = || async {
            let response = http.get(url.clone(), Some(&self.domains), self.page_bytes, self.page_time).await?;
            if let Some(focus) = &self.focus {
                // Rank locally before applying the ordinary chat budget. Dates often live in infoboxes.
                let mut page = html::extract_mode(response, 32 * 1024, true)?;
                if page.text.len() > limit {
                    page.text = Passages::new(&page.text, limit).select(focus);
                    page.clipped = true;
                }
                Ok(page)
            } else {
                html::extract_mode(response, limit, self.report)
            }
        };
        if !self.report { return fetch().await; }
        // This cache lasts only for one report settings snapshot. Sharing the
        // in-flight result avoids duplicate requests across independent topics.
        let mut key = url.clone();
        key.set_fragment(None);
        let cell = {
            let mut cache = self.report_pages.lock().unwrap();
            if cache.len()>=32 && !cache.contains_key(&key) { None }
            else { Some(cache.entry(key).or_default().clone()) }
        };
        match cell {
            Some(cell) => cell.get_or_init(fetch).await.clone(),
            None => Err(Error::Timeout),
        }
    }
}

pub(super) async fn execute(http: &Http, settings: &Settings, query: &str) -> WebOutput {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    let candidates = match find(http, settings, query).await {
        Ok(candidates) => candidates,
        Err(error) => return WebOutput::network(error),
    };

    from_candidates(http, settings, query, candidates, deadline).await
}

// Browser output is not evidence. Accept only bounded public links, apply the
// same policy as HTTP search and read the actual pages through the guarded client.
pub(super) async fn recover(http: &Http, settings: &Settings, query: &str, links: Vec<String>,
    previous: &[Url], deadline: tokio::time::Instant) -> Option<WebOutput>
{
    let mut hits = Vec::new();
    for raw in links.into_iter().take(6) {
        if raw.len() > 2048 { continue; }
        let Some(mut url) = super::public_url(&raw) else { continue };
        url.set_fragment(None);
        let host = url.host_str().unwrap_or_default();
        if host == "google.com" || host.ends_with(".google.com") || !settings.domains.allows(&url)
            || previous.contains(&url) || hits.iter().any(|h: &Hit| h.url == url) { continue; }
        hits.push(Hit { title: String::new(), url });
        if hits.len() == settings.candidates { break; }
    }
    if hits.is_empty() { return None; }
    diversify(&mut hits);
    let output = from_candidates(http, settings, query, hits, deadline).await;
    output.evidence.is_some().then_some(output)
}

async fn from_candidates(http: &Http, settings: &Settings, query: &str,
    mut candidates: Vec<Hit>, deadline: tokio::time::Instant) -> WebOutput {
    let pages = if settings.deep {
        // Overlap one public refinement with ordinary page reads. Never send
        // snippets, generated headings or conversation history to the engine.
        let initial = candidates.len().min(settings.max_sources - 1);
        let refined = format!(
            "{query} {}",
            if query.chars().any(|c| c.is_ascii_digit()) {
                "официальная документация"
            } else {
                "первоисточник исследования факты"
            }
        );
        let deadline = deadline.min(tokio::time::Instant::now() + Duration::from_secs(8));
        let (mut pages, extra) = futures_util::future::join(
            read(
                http,
                settings,
                &candidates[..initial],
                initial,
                &[],
                Some(deadline),
            ),
            tokio::time::timeout(Duration::from_secs(3), find(http, settings, &refined)),
        )
        .await;
        let mut rest = candidates.split_off(initial);
        if let Ok(Ok(hits)) = extra {
            let mut fresh: Vec<_> = hits
                .into_iter()
                .filter(|h| !candidates.iter().chain(&rest).any(|p| p.url == h.url))
                .collect();
            // Keep the original ranking as fallback.
            if !fresh.is_empty() {
                rest.insert(0, fresh.remove(0));
                rest.extend(fresh);
            }
        }
        rest.sort_by_key(|h| pages.iter().any(|p| publisher(&p.url) == publisher(&h.url)));
        rest.truncate(settings.candidates - initial);
        pages.extend(
            read(
                http,
                settings,
                &rest,
                settings.max_sources - pages.len(),
                &pages,
                Some(deadline),
            )
            .await,
        );
        candidates.extend(rest);
        pages
    } else {
        read(
            http,
            settings,
            &candidates,
            settings.max_sources,
            &[],
            settings.report.then_some(deadline),
        )
        .await
    };
    if candidates.is_empty() {
        return WebOutput::direct(ToolResult::error(
            "not_found",
            "Подходящих источников по запросу нет.",
        ));
    }

    if pages.is_empty() {
        let picks: Vec<_> = candidates.into_iter().take(settings.max_sources).collect();
        let references = picks
            .iter()
            .map(|hit| format!("- {}", super::display_excerpt(&hit.title)))
            .collect::<Vec<_>>()
            .join("\n");
        return WebOutput::sourced(
            ToolResult::partial(
                "source_unavailable",
                format!(
                    "Поиск нашёл ссылки. Содержание страниц сейчас недоступно.\n\n{references}"
                ),
            ),
            picks.into_iter().map(|hit| hit.url).collect(),
            None,
        );
    }
    if settings.report {
        // Keep full bounded articles in memory for local comparisons and
        // section-specific retrieval. Only excerpts go into the model.
        let mut sources = Vec::new();
        let mut evidence = Vec::new();
        for p in pages {
            sources.push(p.url);
            evidence.push(json!({"title":p.title,"text":p.text}));
        }
        return WebOutput::sourced(
            ToolResult::ok(format!("Прочитано страниц: {}", sources.len())),
            sources,
            Some(Value::Array(evidence)),
        );
    }
    let mut remaining = settings.total_text;
    let mut sources = Vec::new();
    let mut fallback = Vec::new();
    let mut evidence = Vec::new();
    for page in pages {
        if remaining == 0 {
            break;
        }
        let text = html::trim_bytes(page.text, remaining);
        if text.is_empty() {
            break;
        }
        remaining -= text.len();
        fallback.push(format!(
            "{}. {}\n\n{}",
            sources.len() + 1,
            super::display_excerpt(title_or_host(&page.title, &page.url)),
            super::display_excerpt(&text)
        ));
        evidence.push(json!({"source": sources.len() + 1,"title":page.title,"text":text}));
        sources.push(page.url);
    }
    let mut conflicts = vec![];
    if sources.len() > 1 {
        let texts = sources
            .iter()
            .zip(&evidence)
            .map(|(url, item)| {
                (
                    publisher(url).to_owned(),
                    item["text"].as_str().unwrap_or_default().to_owned(),
                )
            })
            .collect::<Vec<_>>();
        conflicts = super::facts::Checks::collect(query, &texts).conflicts;
        if !conflicts.is_empty() {
            evidence.push(json!({"conflicts":&conflicts,"instruction":"Данные расходятся. Не выбирай одну версию как достоверную."}));
        }
    }
    let mut output = WebOutput::sourced(
        ToolResult::ok(fallback.join("\n\n")),
        sources,
        Some(Value::Array(evidence)),
    );
    output.conflicts = conflicts;
    output
}

pub(crate) fn publisher(url: &Url) -> &str {
    let host = url.host_str().unwrap_or_default();
    if host.ends_with(".wikipedia.org") {
        "wikipedia.org"
    } else {
        host.strip_prefix("www.").unwrap_or(host)
    }
}
fn diversify(hits: &mut [Hit]) {
    let mut seen = std::collections::HashSet::new();
    hits.sort_by_cached_key(|h| !seen.insert(publisher(&h.url).to_owned()));
}
async fn read(
    http: &Http,
    settings: &Settings,
    hits: &[Hit],
    limit: usize,
    previous: &[Page],
    deadline: Option<tokio::time::Instant>,
) -> Vec<Page> {
    use futures_util::{stream::FuturesUnordered, StreamExt};
    let mut queue = hits.iter().enumerate();
    let fetch = |(rank, h): (usize, &Hit)| {
        let url = h.url.clone();
        async move { (rank, settings.page(http, url, settings.page_text).await) }
    };
    let mut pending: FuturesUnordered<_> = queue.by_ref().take(limit).map(fetch).collect();
    let mut ranked: Vec<(usize, Page)> = Vec::new();
    while let Some((rank, result)) = match deadline {
        Some(end) => tokio::time::timeout_at(end, pending.next())
            .await
            .ok()
            .flatten(),
        None => pending.next().await,
    } {
        if let Ok(page) = result {
            let duplicate = |p: &Page| p.url == page.url || p.text == page.text;
            if !previous.iter().any(duplicate) {
                if let Some(old) = ranked.iter_mut().find(|(_, p)| duplicate(p)) {
                    if rank < old.0 {
                        *old = (rank, page);
                    }
                } else {
                    ranked.push((rank, page));
                    continue;
                }
            }
        }
        if let Some(next) = queue.next() {
            pending.push(fetch(next));
        }
    }
    ranked.sort_by_key(|(rank, _)| *rank);
    ranked.into_iter().map(|(_, page)| page).collect()
}

pub(crate) struct Passages<'a> {
    pieces: Vec<&'a str>,
    docs: Vec<std::collections::HashSet<String>>,
    limit: usize,
}
impl<'a> Passages<'a> {
    pub(crate) fn new(page: &'a str, limit: usize) -> Self {
        if page.len() <= limit {
            return Self {
                pieces: vec![page],
                docs: vec![],
                limit,
            };
        }
        let mut pieces = Vec::new();
        for line in page.lines().map(str::trim).filter(|s| !s.is_empty()) {
            let mut rest = line;
            while !rest.is_empty() && pieces.len() < 256 {
                let end =
                    rest.floor_char_boundary(rest.len().min(900.min(limit.saturating_sub(2))));
                if end == 0 {
                    break;
                }
                let end = if end < rest.len() {
                    rest[..end]
                        .rfind(' ')
                        .filter(|n| *n > end / 2)
                        .unwrap_or(end)
                } else {
                    end
                };
                pieces.push(&rest[..end]);
                rest = rest[end..].trim_start();
            }
            if pieces.len() >= 256 {
                break;
            }
        }

        let docs: Vec<_> = pieces.iter().map(|s| crate::memory::tokens(s)).collect();
        Self {
            pieces,
            docs,
            limit,
        }
    }
    pub(crate) fn select(&self, query: &str) -> String {
        self.select_at(query,self.limit)
    }

    pub(crate) fn select_budget(&self,page:&'a str,limit:usize,query:&str) -> String {
        if page.len()<=limit {return page.to_owned();}
        // Segment width is part of ranking, so only reuse when the original
        // and new indexes would be identical. Tiny budgets retain old behavior.
        if !self.docs.is_empty() && 900.min(self.limit.saturating_sub(2))==900.min(limit.saturating_sub(2)) {
            return self.select_at(query,limit);
        }
        Self::new(page,limit).select(query)
    }

    fn select_at(&self,query:&str,limit:usize) -> String {
        let Self {pieces,docs,..}=self;
        if docs.is_empty() {
            return pieces.first().copied().unwrap_or_default().into();
        }
        let terms = crate::memory::tokens(query);
        let scores = crate::memory::score_docs(docs, &terms);
        let mut ranked: Vec<_> = (0..pieces.len()).collect();
        ranked.sort_by(|&a, &b| scores[b].total_cmp(&scores[a]));
        let mut left = limit;
        let mut keep = vec![];
        for i in ranked {
            let cost = pieces[i].len() + 2;
            if cost <= left {
                left -= cost;
                keep.push(i);
            }
            if left < 16 {
                break;
            }
        }
        keep.sort_unstable();
        keep.into_iter()
            .map(|i| pieces[i])
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn report_keeps_relevant_late_paragraphs_and_reuses_space() {
        let text = format!(
            "{}\nОптика телескопа — зеркало.\nСпектр света.",
            "Погода и расписание.\n".repeat(90)
        );
        let result = Passages::new(&text, 100).select("оптика телескопа");
        assert!(result.len() <= 100 && result.contains("зеркало"));
        let index = Passages::new(&text, 48);
        assert!(index.select("спектр").contains("Спектр"));
        assert!(index.select("оптика").contains("Оптика"));
        assert!(Settings::from_config(&Value::Null).for_report(true).deep);
        assert!(
            !Settings::from_config(&json!({"web_search":{"max_sources":1}}))
                .for_report(true)
                .deep
        );
    }
    #[test]
    fn reusing_index_preserves_ranking_for_different_budgets() {
        let text="Primary instrument: sensitive detector. Calibration year: 2006. Диаметр зеркала: 2 метра. ".repeat(100);
        for wide in [90,901,902,1700,20000] {
            let idx=Passages::new(&text,wide);
            for limit in [1,90,600,901,902,1700,5000,20000] {
                assert_eq!(idx.select_budget(&text,limit,"detector зеркало"),Passages::new(&text,limit).select("detector зеркало"));
            }
        }
    }
    #[test]
    fn report_diversifies_before_truncating() {
        let mut hits = [
            "ru.wikipedia.org",
            "en.wikipedia.org",
            "docs.example.org",
            "www.docs.example.org",
            "other.example.org",
        ]
        .map(|host| Hit {
            url: Url::parse(&format!("https://{host}/")).unwrap(),
            title: host.into(),
        });
        diversify(&mut hits);
        assert_eq!(
            hits.map(|h| h.title),
            [
                "ru.wikipedia.org",
                "docs.example.org",
                "other.example.org",
                "en.wikipedia.org",
                "www.docs.example.org"
            ]
        );
    }
}

async fn find(http: &Http, settings: &Settings, query: &str) -> Result<Vec<Hit>, Error> {
    let mut last_error = Error::InvalidResponse;
    let mut parsed = false;
    for (provider, selectors) in [
        (
            BRAVE,
            &[
                ".snippet[data-type=web] a[href]",
                ".snippet a[href]",
                "a.result-header[href]",
            ][..],
        ),
        (DDG, &["a.result-link[href]"][..]),
    ] {
        let mut url = Url::parse(provider).unwrap();
        url.query_pairs_mut().append_pair("q", query);
        let response = match http
            .get(url, None, ENGINE_BYTES, Duration::from_secs(5))
            .await
        {
            Ok(response) => response,
            Err(error) => {
                last_error = match (last_error, error) {
                    (Error::Limited(_, a), Error::Limited(_, b)) if b < a => error,
                    (Error::Limited(..), _) => last_error,
                    _ => error,
                };
                if http.research_paused() { return Err(error); }
                continue;
            }
        };
        let hits = html::hits(response, selectors, 24);
        parsed |= !hits.is_empty();
        let mut eligible: Vec<_> = hits
            .into_iter()
            .filter(|hit| settings.domains.allows(&hit.url))
            .collect();
        if settings.report {
            diversify(&mut eligible);
        }
        eligible.truncate(settings.candidates);
        if !eligible.is_empty() {
            return Ok(eligible);
        }
    }
    if parsed {
        Ok(Vec::new())
    } else {
        Err(last_error)
    }
}

pub(super) async fn extract(
    http: &Http,
    settings: &Settings,
    url: Url,
    summarize: bool,
) -> WebOutput {
    let page = match settings.page(http, url, 4200).await {
        Ok(page) => page,
        Err(error) => return WebOutput::network(error),
    };
    let title = title_or_host(&page.title, &page.url);
    let excerpt = super::display_excerpt(&page.text);
    let reply = if page.clipped {
        format!(
            "Фрагмент страницы «{}»\n\n{excerpt}",
            super::display_excerpt(title)
        )
    } else {
        format!("{}\n\n{excerpt}", super::display_excerpt(title))
    };
    let mut result = ToolResult::ok(reply);
    if page.clipped {
        result.outcome = "partial";
        result.error_code = Some("text_limit");
    }
    let evidence = summarize.then(|| {
        let partial = page.clipped || page.text.len() > PAGE_SUMMARY_BYTES;
        let text = &page.text[..page
            .text
            .floor_char_boundary(PAGE_SUMMARY_BYTES.min(page.text.len()))];
        json!([{"source":1, "title":title, "text":text, "partial":partial}])
    });
    WebOutput::sourced(result, vec![page.url], evidence)
}

fn title_or_host<'a>(title: &'a str, url: &'a Url) -> &'a str {
    if title.is_empty() {
        url.host_str().unwrap_or("Страница")
    } else {
        title
    }
}
