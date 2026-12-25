use super::http::{self, Error, Response};
use crate::tools::local_path::decode_1251;
use dom_query::Document;
use std::{borrow::Cow, sync::LazyLock};
use url::Url;

const NOISE: &str = "script, style, noscript, template, header, footer, nav, aside, form, button, iframe, svg, menu, dialog, [hidden], [aria-hidden=true], [role=navigation], .infobox, .cookie-banner";

#[derive(Clone)]
pub(super) struct Page {
    pub url: Url,
    pub title: String,
    pub text: String,
    pub clipped: bool,
}

pub(super) struct Hit {
    pub url: Url,
    pub title: String,
}

#[cfg(test)]
pub(super) fn extract(response: Response, limit: usize) -> Result<Page, Error> {
    extract_mode(response,limit,false)
}
pub(super) fn extract_mode(response: Response, limit: usize, report: bool) -> Result<Page, Error> {
    let media = response
        .media_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let source = decode(&response.bytes, &response.media_type);
    let (title, text) = match media.as_str() {
        "text/plain" | "text/markdown" => (String::new(), paragraphs(source.as_ref())),
        "text/html" | "application/xhtml+xml" => {
            let doc = Document::from(source.as_ref());
            let title = trim_bytes(clean_line(doc.select_single("title").text().as_ref()), 200);
            if report {doc.select(&NOISE.replace(", .infobox","")).remove();} else {doc.select(NOISE).remove();}

            // Preserve explicit property/value pairs before a Markdown formatter merges table
            // cells into neighboring prose. These are high-value inputs for grounded comparisons.
            let mut properties=String::new();
            if report {
                for row in doc.select("table tr").nodes().iter().take(200) {
                    let cells:Vec<_>=row.children_it(false).filter(|node|node.node_name().is_some_and(|tag|matches!(tag.as_ref(),"th"|"td"))).map(|node|clean_line(node.text().as_ref())).collect();
                    if cells.len()==2 && (2..=90).contains(&cells[0].len()) && (1..=450).contains(&cells[1].len()) && properties.len()<8000 {
                        properties.push_str(&format!("@field {}: {}\n",cells[0],cells[1]));
                    }
                }
            }
            doc.select("body").strip_elements(&["a"]);
            let text = ["main", "article", "[role=main]", "body"]
                .into_iter()
                .filter_map(|selector| {
                    doc.select_single(selector)
                        .nodes()
                        .first()
                        .map(|node| node.md(Some(&["script", "style", "meta", "head", "img"])))
                })
                .find(|text| !text.trim().is_empty())
                .map_or_else(String::new, |text| paragraphs(text.as_ref()));
            (title, if properties.is_empty(){text}else{format!("{properties}\n{text}")})
        }
        _ => return Err(Error::InvalidResponse),
    };
    if text.is_empty() {
        return Err(Error::InvalidResponse);
    }
    let clipped = response.clipped || text.len() > limit;
    Ok(Page {
        url: response.url,
        title,
        text: trim_bytes(text, limit),
        clipped,
    })
}

pub(super) fn hits(response: Response, selectors: &[&str], limit: usize) -> Vec<Hit> {
    let source = decode(&response.bytes, &response.media_type);
    let doc = Document::from(source.as_ref());
    let mut found = Vec::new();
    for selector in selectors {
        for node in doc.select(selector).nodes().iter().take(80) {
            let Some(href) = node.attr("href") else {
                continue;
            };
            let Ok(mut url) = response.url.join(href.as_ref()) else {
                continue;
            };
            let engine = url.host_str().unwrap_or_default();
            if engine == "duckduckgo.com" || engine.ends_with(".duckduckgo.com") {
                if let Some(target) = url
                    .query_pairs()
                    .find(|(key, _)| key == "uddg")
                    .map(|(_, value)| value.into_owned())
                {
                    let Ok(destination) = Url::parse(&target) else {
                        continue;
                    };
                    url = destination;
                }
            }
            let host = url.host_str().unwrap_or_default();
            if host == "brave.com"
                || host.ends_with(".brave.com")
                || host == "duckduckgo.com"
                || host.ends_with(".duckduckgo.com")
                || !http::valid_url(&url)
            {
                continue;
            }
            url.set_fragment(None);
            let title = trim_bytes(clean_line(node.text().as_ref()), 220);
            if !title.is_empty() && !found.iter().any(|hit: &Hit| hit.url == url) {
                found.push(Hit { url, title });
                if found.len() == limit {
                    return found;
                }
            }
        }
        if !found.is_empty() {
            break;
        }
    }
    found
}

fn decode<'a>(bytes: &'a [u8], media: &str) -> Cow<'a, str> {
    if let Some(utf8) = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        return String::from_utf8_lossy(utf8);
    }
    if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        let little = bytes[0] == 0xff;
        let units: Vec<_> = bytes[2..]
            .chunks_exact(2)
            .map(|pair| {
                if little {
                    u16::from_le_bytes([pair[0], pair[1]])
                } else {
                    u16::from_be_bytes([pair[0], pair[1]])
                }
            })
            .collect();
        return Cow::Owned(String::from_utf16_lossy(&units));
    }
    static META_ENCODING: LazyLock<regex::bytes::Regex> = LazyLock::new(|| {
        regex::bytes::Regex::new(r#"(?i)<meta[^>]{0,256}charset\s*=\s*["']?([a-z0-9_-]+)"#).unwrap()
    });
    let header = media
        .split(';')
        .skip(1)
        .filter_map(|field| field.trim().split_once('='))
        .find(|(key, _)| key.trim().eq_ignore_ascii_case("charset"))
        .map(|(_, value)| value.trim().trim_matches(['"', '\'']));
    let encoding = header.or_else(|| {
        META_ENCODING
            .captures(&bytes[..bytes.len().min(4096)])
            .and_then(|captures| captures.get(1))
            .and_then(|label| std::str::from_utf8(label.as_bytes()).ok())
    });
    if encoding.is_some_and(|label| {
        label.eq_ignore_ascii_case("windows-1251") || label.eq_ignore_ascii_case("cp1251")
    }) {
        if let Some(decoded) = decode_1251(bytes) {
            return Cow::Owned(decoded);
        }
    }
    String::from_utf8_lossy(bytes)
}

fn paragraphs(text: &str) -> String {
    let mut lines = Vec::new();
    for line in text.lines() {
        let line = clean_line(line);
        if !line.is_empty() && lines.last() != Some(&line) {
            lines.push(line);
        }
    }
    lines.join("\n\n")
}

fn clean_line(text: &str) -> String {
    text.split_whitespace()
        .map(|word| {
            word.chars()
                .filter(|ch| !ch.is_control())
                .collect::<String>()
        })
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn trim_bytes(mut text: String, limit: usize) -> String {
    if text.len() > limit {
        text.truncate(text.floor_char_boundary(limit));
    }
    text.trim_end().to_owned()
}

pub(super) fn markdown_text(text: &str) -> String {
    let mut escaped = String::new();
    for ch in text.chars() {
        if matches!(
            ch,
            '\\' | '`' | '*' | '_' | '[' | ']' | '(' | ')' | '<' | '>' | '#' | '!' | '|'
        ) {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(body: &str) -> Response {
        Response {
            url: Url::parse("https://lite.duckduckgo.com/lite/").unwrap(),
            media_type: "text/html; charset=utf-8".into(),
            bytes: body.as_bytes().into(),
            clipped: false,
        }
    }

    #[test]
    fn reports_keep_infobox_facts_but_drop_navigation() {
        let doc="<html><body><main><nav>Menu</nav><table class='infobox'><tr><th>Launch system</th><td>Example IV</td></tr></table><p>Article body</p></main></body></html>";
        let report=extract_mode(response(doc),1024,true).unwrap();
        assert!(report.text.contains("Example IV") && !report.text.contains("Menu"));
        assert!(!extract(response(doc),1024).unwrap().text.contains("Example IV"));
    }

    #[test]
    fn accepts_markdown_without_interpreting_it_as_html() {
        let mut r = response("# Заголовок\n\n- Один\n- Два");
        r.media_type = "text/markdown; charset=utf-8".into();
        let p = extract(r, 1024).unwrap();
        assert!(p.text.starts_with("# Заголовок") && p.text.contains("- Два"));
    }

    #[test]
    fn extracts_the_article_preserving_inline_text_and_ignoring_hidden_markup() {
        let document = "<title>Вера &amp; Rust</title><nav>Меню</nav><main><h1>Заголовок</h1>
          <p>Обычный <a href='/details'>текст</a> страницы.</p>
          <p hidden>Скрыто</p><script>window.untrusted()</script></main><footer>Подвал</footer>";
        let page = extract(response(document), 800).unwrap();
        assert_eq!(page.title, "Вера & Rust");
        assert!(page.text.contains("# Заголовок"));
        assert!(
            page.text.contains("Обычный текст страницы."),
            "{}",
            page.text
        );
        assert!(
            !page.text.contains("Скрыто")
                && !page.text.contains("window")
                && !page.text.contains("Меню")
        );
    }

    #[test]
    fn search_redirects_are_unwrapped_and_local_targets_are_rejected() {
        let body = r#"<a class="result-link" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.org%2Fproof">Proof</a>
          <a class="result-link" href="http://127.0.0.1/api">Local</a>
          <a class="result-link" href="https://example.org/proof#dup">Duplicate</a>"#;
        let results = hits(response(body), &["a.result-link"], 5);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].url.as_str(), "https://example.org/proof");
    }
}
