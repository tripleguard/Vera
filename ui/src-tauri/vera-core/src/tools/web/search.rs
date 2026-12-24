use super::{
    html::{self, Hit, Page},
    http::{Domains, Error, Http},
    WebOutput,
};
use crate::tools::ToolResult;
use serde_json::{json, Value};
use std::time::Duration;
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
    total_text: usize,
    page_time: Duration,
    report: bool,
    deep: bool,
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
            deep: false,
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

    pub(super) fn for_report(mut self, deep: bool) -> Self {
        self.report = true;
        self.deep = deep && self.max_sources > 1 && self.candidates > self.max_sources;
        // Allocate space after we know how many distinct pages were readable.
        self.page_bytes=self.report_bytes;
        self.page_text = self.page_bytes.min(65536);
        self
    }

    async fn page(&self, http: &Http, url: Url, limit: usize) -> Result<Page, Error> {
        let response = http
            .get(url, Some(&self.domains), self.page_bytes, self.page_time)
            .await?;
        html::extract_mode(response, limit, self.report)
    }
}

pub(super) async fn execute(http: &Http, settings: &Settings, query: &str) -> WebOutput {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    let mut candidates = match find(http, settings, query).await {
        Ok(candidates) => candidates,
        Err(error) => return WebOutput::network(error),
    };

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
        let Self {
            pieces,
            docs,
            limit,
        } = self;
        if docs.is_empty() {
            return pieces.first().copied().unwrap_or_default().into();
        }
        let terms = crate::memory::tokens(query);
        let scores = crate::memory::score_docs(docs, &terms);
        let mut ranked: Vec<_> = (0..pieces.len()).collect();
        ranked.sort_by(|&a, &b| scores[b].total_cmp(&scores[a]));
        let mut left = *limit;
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
                last_error = error;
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
