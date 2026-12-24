//! Publisher RSS/Atom only. The feed's publication timestamp (never fetch/update time) determines freshness.
#[cfg(test)]
#[path = "digest_tests.rs"]
mod tests;
use super::{
    http::{Domains, Http},
    public_url,
};
use crate::{tools::ToolResult, Profile};
use chrono::{DateTime, Utc};
use quick_xml::{events::Event, Reader};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::Path, sync::LazyLock, time::Duration};
use url::Url;

const AGE: i64 = 72 * 3600;
const MAX_ITEMS: usize = 5;
#[derive(Clone, Debug, Deserialize, Serialize, Default)]
pub(crate) struct Key {
    pub link: String,
    pub title: String,
    pub published: i64,
}
impl Key {
    pub fn fresh(&self, now: i64) -> bool {
        self.published >= now.saturating_sub(AGE) && self.published <= now
    }
    fn matches(&self, b: &Key) -> bool {
        if self.link == b.link || self.title == b.title {
            return true;
        }
        let a: BTreeSet<_> = self
            .title
            .split_whitespace()
            .filter(|s| s.chars().count() > 2)
            .collect();
        let b: BTreeSet<_> = b
            .title
            .split_whitespace()
            .filter(|s| s.chars().count() > 2)
            .collect();
        let both = a.intersection(&b).count();
        let union = a.union(&b).count();
        both >= 4 && both * 100 >= union * 68
    }
}
#[derive(Clone, Copy)]
struct Feed {
    url: &'static str,
    domain: &'static str,
    brand: &'static str,
}
const LENTA: Feed = Feed {
    url: "https://lenta.ru/rss/news",
    domain: "lenta.ru",
    brand: "Lenta.ru",
};
const INTERFAX: Feed = Feed {
    url: "https://www.interfax.ru/rss",
    domain: "interfax.ru",
    brand: "Интерфакс",
};
const THREED: Feed = Feed {
    url: "https://3dnews.ru/news/rss/",
    domain: "3dnews.ru",
    brand: "3DNews",
};
const CNEWS: Feed = Feed {
    url: "https://www.cnews.ru/inc/rss/news.xml",
    domain: "cnews.ru",
    brand: "CNews",
};
const BBC: Feed = Feed {
    url: "https://feeds.bbci.co.uk/news/rss.xml",
    domain: "bbc.co.uk",
    brand: "BBC News",
};
const BBC_TECH: Feed = Feed {
    url: "https://feeds.bbci.co.uk/news/technology/rss.xml",
    domain: "bbc.co.uk",
    brand: "BBC Technology",
};
const VERGE: Feed = Feed {
    url: "https://www.theverge.com/rss/index.xml",
    domain: "theverge.com",
    brand: "The Verge",
};
fn feeds(topic: &str, en: bool) -> &'static [Feed] {
    match (en, topic) {
        (false, "tech") => &[THREED, CNEWS],
        (true, "tech") => &[BBC_TECH, VERGE],
        (true, _) => &[BBC],
        (false, _) => &[LENTA, INTERFAX],
    }
}
fn public_article(raw: &str, feed: Feed, domains: &Domains) -> Option<Url> {
    let mut u = public_url(raw.trim())?;
    let host = u.host_str()?.trim_end_matches('.');
    let domain = |d: &str| host == d || host.strip_suffix(d).is_some_and(|s| s.ends_with('.'));
    if !(domain(feed.domain) || feed.domain == "bbc.co.uk" && domain("bbc.com"))
        || !domains.allows(&u)
        || u.path().trim_matches('/').is_empty()
    {
        return None;
    }
    u.set_fragment(None);
    let params: Vec<_> = u
        .query_pairs()
        .filter(|(k, _)| {
            !k.starts_with("utm_")
                && !matches!(
                    k.as_ref(),
                    "fbclid"
                        | "gclid"
                        | "ref"
                        | "referrer"
                        | "at_medium"
                        | "at_campaign"
                        | "at_campaign_type"
                        | "at_link_origin"
                        | "at_bbc_team"
                        | "at_format"
                )
        })
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    u.set_query(None);
    if !params.is_empty() {
        u.query_pairs_mut().extend_pairs(params);
    }
    (u.as_str().len() <= 1000).then_some(u)
}
fn norm(text: &str) -> String {
    text.to_lowercase()
        .replace('ё', "е")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
fn clean(text: &str, max: usize) -> String {
    static TAGS: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(?s)<[^>]{1,2048}>").unwrap());
    let plain = TAGS.replace_all(text, " ");
    let plain = quick_xml::escape::unescape(&plain)
        .unwrap_or_else(|_| std::borrow::Cow::Borrowed(plain.as_ref()));
    let full: String = plain
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    if full.chars().count() <= max {
        return full;
    }
    let mut cut: String = full.chars().take(max.saturating_sub(1)).collect();
    if let Some(i) = cut.rfind(' ') {
        cut.truncate(i)
    }
    format!("{}…", cut.trim_end_matches([' ', ',', ';', ':', '-', '—']))
}
fn relevant(topic: &str, title: &str, categories: &str) -> bool {
    if topic == "general" {
        return true;
    }
    let s = norm(&format!("{title} {categories}"));
    let terms: Vec<_> = s.split_whitespace().collect();
    let stems: &[&str] = match topic {
        "tech" => &[
            "технолог",
            "разработ",
            "программ",
            "процессор",
            "видеокарт",
            "кибер",
            "смартфон",
            "робот",
            "нейросет",
            "алгоритм",
            "электрон",
            "гаджет",
            "компьютер",
            "искусственн",
            "кремни",
            "обновлени",
            "облако",
            "интернет",
            "микросхем",
            "software",
            "hardware",
            "processor",
            "comput",
            "technolog",
            "robot",
            "digital",
            "chip",
            "cyber",
            "semiconduct",
            "smartphon",
            "artificial",
            "internet",
            "satellite",
        ],
        "defence" => &[
            "военн",
            "оборон",
            "армейск",
            "армия",
            "армии",
            "миротвор",
            "militar",
            "defenc",
            "defens",
            "army",
            "peacekeep",
            "armed",
        ],
        _ => {
            return norm(topic).split_whitespace().all(|q| {
                terms
                    .iter()
                    .any(|w| w == &q || q.chars().count() >= 5 && w.starts_with(q))
            })
        }
    };
    terms.iter().any(|w| {
        stems.iter().any(|p| w.starts_with(p))
            || topic == "tech"
                && matches!(
                    *w,
                    "it" | "ит"
                        | "ai"
                        | "ии"
                        | "ml"
                        | "gpu"
                        | "cpu"
                        | "amd"
                        | "intel"
                        | "nvidia"
                        | "google"
                        | "microsoft"
                        | "apple"
                        | "linux"
                        | "windows"
                        | "android"
                        | "ios"
                        | "openai"
                        | "компьютер"
                        | "python"
                        | "rust"
                        | "github"
                        | "wifi"
                        | "5g"
                        | "llm"
                )
    })
}
#[derive(Default)]
struct Entry {
    title: String,
    link: String,
    published: String,
    category: String,
    summary: String,
}
struct Article {
    key: Key,
    title: String,
    summary: String,
    brand: &'static str,
}
fn parse(
    bytes: &[u8],
    feed: Feed,
    topic: &str,
    now: i64,
    domains: &Domains,
) -> Option<Vec<Article>> {
    let text = match std::str::from_utf8(bytes) {
        Ok(s) => std::borrow::Cow::Borrowed(s.trim_start_matches('\u{feff}')),
        Err(_) => {
            let prefix = String::from_utf8_lossy(&bytes[..bytes.len().min(160)]).to_lowercase();
            if !(prefix.contains("windows-1251") || prefix.contains("cp1251")) {
                return None;
            }
            encoding_rs::WINDOWS_1251.decode(bytes).0
        }
    };
    let mut reader = Reader::from_str(&text);
    let mut supported = false;
    let mut stack = Vec::<Vec<u8>>::new();
    let mut entry: Option<Entry> = None;
    let mut result = Vec::new();
    let mut total = 0usize;
    loop {
        let ev = reader.read_event().ok()?;
        match ev {
            Event::Start(ref tag) | Event::Empty(ref tag) => {
                let name = tag.local_name().as_ref().as_bytes().to_vec();
                if stack.len() > 64 {
                    return None;
                }
                if stack.is_empty() {
                    if !matches!(name.as_slice(), b"rss" | b"feed" | b"RDF") {
                        return None;
                    }
                    supported = true
                }
                if name == b"item" || name == b"entry" {
                    entry = Some(Entry::default());
                    total += 1;
                    if total > 800 {
                        break;
                    }
                }
                if let Some(e) = entry.as_mut() {
                    if (name == b"link" || name == b"category")
                        && matches!(stack.last().map(Vec::as_slice), Some(b"item" | b"entry"))
                    {
                        let attr = |needle: &[u8]| {
                            tag.attributes()
                                .with_checks(false)
                                .flatten()
                                .find(|a| a.key.as_ref().as_bytes() == needle)
                                .and_then(|a| {
                                    a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                                        .ok()
                                        .map(|x| x.into_owned())
                                })
                        };
                        if name == b"link" && attr(b"rel").is_none_or(|s| s == "alternate") {
                            if let Some(href) = attr(b"href") {
                                e.link = href
                            }
                        }
                        if name == b"category" {
                            e.category.push(' ');
                            if let Some(c) = attr(b"term") {
                                e.category.push_str(&c)
                            }
                        }
                    }
                }
                if matches!(ev, Event::Start(_)) {
                    stack.push(name)
                }
            }
            Event::End(tag) => {
                let name = tag.local_name();
                stack.pop();
                if name.as_ref() == "item" || name.as_ref() == "entry" {
                    let Some(e) = entry.take() else { continue };
                    let Some(date) = DateTime::parse_from_rfc2822(e.published.trim())
                        .or_else(|_| DateTime::parse_from_rfc3339(e.published.trim()))
                        .ok()
                    else {
                        continue;
                    };
                    let Some(link) = public_article(&e.link, feed, domains) else {
                        continue;
                    };
                    let title = clean(&e.title, 198);
                    let key = Key {
                        link: link.into(),
                        title: norm(&title),
                        published: date.timestamp(),
                    };
                    if !key.fresh(now) || title.is_empty() || !relevant(topic, &title, &e.category)
                    {
                        continue;
                    }
                    let summary = clean(&e.summary, 175);
                    result.push(Article {
                        key,
                        title,
                        summary,
                        brand: feed.brand,
                    });
                }
            }
            Event::DocType(_) => return None, // no DTDs or custom entities
            Event::Eof => break,
            Event::Text(_) | Event::CData(_) | Event::GeneralRef(_) => {
                let Some(e) = entry.as_mut() else { continue };
                if stack.len() < 2
                    || !matches!(stack[stack.len() - 2].as_slice(), b"item" | b"entry")
                {
                    continue;
                }
                let dest = match stack.last().map(Vec::as_slice) {
                    Some(b"title") => &mut e.title,
                    Some(b"link") => &mut e.link,
                    Some(b"pubDate" | b"published") => &mut e.published,
                    Some(b"category") => &mut e.category,
                    Some(b"description" | b"summary") => &mut e.summary,
                    _ => continue,
                };
                if dest.len() > 2048 {
                    continue;
                }
                let text = match ev {
                    Event::Text(t) => t.xml10_content().into_owned(),
                    Event::CData(t) => t.xml10_content().into_owned(),
                    Event::GeneralRef(t) => {
                        let r = format!("&{};", t.xml10_content());
                        quick_xml::escape::unescape(&r).ok()?.into_owned()
                    }
                    _ => unreachable!(),
                };
                dest.extend(text.chars().take(2048));
            }
            _ => (),
        }
    }
    supported.then_some(result)
}
async fn fetch(
    http: &Http,
    domains: &Domains,
    feed: Feed,
    topic: &str,
    now: i64,
) -> Option<Vec<Article>> {
    let res = http
        .get(
            Url::parse(feed.url).ok()?,
            Some(domains),
            1024 * 1024,
            Duration::from_secs(8),
        )
        .await
        .ok()?;
    if res.clipped {
        return None;
    }
    parse(&res.bytes, feed, topic, now, domains)
}
pub(crate) async fn run(
    http: &Http,
    profile: &Path,
    topic: &str,
    en: bool,
    now: i64,
    seen: &[Key],
) -> (ToolResult, Vec<Key>) {
    let config = match Profile::read_config(profile) {
        Ok(v) => v,
        Err(e) => return (ToolResult::error("profile_read", e), vec![]),
    };
    let domains = Domains::from_config(&config["web_search"]);
    let feeds = feeds(topic, en);
    let results =
        futures_util::future::join_all(feeds.iter().map(|&f| fetch(http, &domains, f, topic, now)))
            .await;
    let available = results.iter().filter(|r| r.is_some()).count();
    let mut all: Vec<_> = results.into_iter().flatten().flatten().collect();
    all.sort_by_key(|s| std::cmp::Reverse(s.key.published));
    let mut keys: Vec<Key> = vec![];
    let mut out = Vec::new();
    for a in all {
        if seen.iter().chain(&keys).any(|s| s.matches(&a.key)) {
            continue;
        }
        let date = DateTime::<Utc>::from_timestamp(a.key.published, 0)
            .unwrap()
            .format("%Y-%m-%d %H:%M UTC");
        let body = if !a.summary.is_empty() && norm(&a.summary) != a.key.title {
            format!("\n{}", a.summary)
        } else {
            String::new()
        };
        out.push(format!(
            "• {}{body}\n{} · {date}\n{}",
            a.title, a.brand, a.key.link
        ));
        keys.push(a.key);
        if keys.len() == MAX_ITEMS {
            break;
        }
    }
    if available == 0 {
        return (
            ToolResult::error(
                "news_unavailable",
                if en {
                    "Could not verify the news feeds. No digest was generated."
                } else {
                    "Не удалось проверить новостные ленты. Сводка не составлена."
                },
            ),
            keys,
        );
    }
    if out.is_empty() {
        return (
            ToolResult::ok(
                if en {
                    "No new, dated stories on this topic from the last 72 hours."
                } else {
                    "Новых материалов по теме с подтверждённой датой за последние 72 часа нет."
                }
                .into(),
            ),
            keys,
        );
    }
    let label = super::super::heartbeat::Routine::News {
        topic: topic.into(),
        english: en,
    }
    .label();
    let mut message = format!("{}\n\n{}", label, out.join("\n\n"));
    if available < feeds.len() {
        message.push_str(if en {
            "\n\nSome sources were unavailable."
        } else {
            "\n\nЧасть источников недоступна."
        })
    }
    (ToolResult::ok(message), keys)
}
