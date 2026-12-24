//! Content-aware 16:9 slides. Plain text, checked model drafts and the legacy JSON
//! contract use the same renderer. No new model call or network I/O.
use super::*;
use std::path::Path;

mod chart;
mod media;
mod package;
mod render;
mod style;
use style::Style;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Deck {
    slides: Vec<Slide>,
    title: String,
    subtitle: String,
    theme: String,
    sources: Vec<String>,
}
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Slide {
    title: String,
    content: String,
    bullets: Vec<String>,
    visual: String,
    chart: Option<Chart>,
    image: Option<String>,
    caption: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Chart {
    #[serde(default)]
    unit: String,
    labels: Vec<String>,
    values: Vec<f64>,
}
impl Chart {
    fn valid(&self) -> bool {
        (2..=8).contains(&self.labels.len())
            && self.labels.len() == self.values.len()
            && short(&self.unit, 36)
            && self
                .labels
                .iter()
                .all(|l| !l.trim().is_empty() && short(l, 42))
            && self.values.iter().all(|v| v.is_finite() && v.abs() <= 1e15)
            && self
                .labels
                .iter()
                .enumerate()
                .all(|(i, l)| !self.labels[..i].contains(l))
    }
}
fn short(s: &str, max: usize) -> bool {
    valid_text(s) && s.chars().count() <= max
}
fn read_chart(directive: &str) -> Option<Chart> {
    let mut fields = directive.split('|').map(str::trim);
    let mut c = Chart {
        unit: fields.next()?.to_owned(),
        labels: vec![],
        values: vec![],
    };
    for f in fields {
        let (name, v) = f.rsplit_once('=')?;
        c.labels.push(name.trim().to_owned());
        c.values.push(v.trim().replace(',', ".").parse().ok()?);
    }
    c.valid().then_some(c)
}
/// Match each labelled value and its unit in the evidence. Unrelated numbers
/// elsewhere in a prompt/report are not a series.
pub(crate) fn grounded_chart(spec: &str, evidence: &str) -> bool {
    let Some(c) = read_chart(spec) else {
        return false;
    };
    for line in evidence.lines() {
        let v = line.trim().trim_end_matches(['»', '"', '.']).trim();
        if v == spec.trim()
            || v.strip_prefix("@chart:")
                .is_some_and(|s| s.trim() == spec.trim())
        {
            return true;
        }
    }
    if c.unit.trim().is_empty() {
        return false;
    }
    c.labels.iter().zip(&c.values).all(|(label,value)|{
        let number=regex::escape(&value.to_string()).replace(r"\.",r"[.,]");
        let label=regex::escape(label.trim());let unit=regex::escape(c.unit.trim());
        let target=format!(r"(?i)(?:^|[^\p{{L}}\p{{N}}_]){label}\s*(?:[:=–—]\s*|\s+){number}\s*{unit}(?:$|[^\p{{L}}\p{{N}}_])");
        regex::Regex::new(&target).is_ok_and(|r|r.is_match(evidence))
    })
}
fn named_image(user: &str, path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    user.contains(&format!("]({path})"))
        || user
            .split(|c: char| c.is_whitespace() || ",;:()[]«»\"'".contains(c))
            .any(|t| t.trim_end_matches('.') == path)
        || ['"', '«']
            .iter()
            .any(|q| user.contains(&format!("{q}{path}{}", if *q == '«' { '»' } else { '"' })))
}
fn parse(body: &str, user: &str, checked_report: bool) -> Option<Deck> {
    let mut d = Deck::default();
    for line in body.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let title = line.strip_prefix("## ").or_else(|| line.strip_prefix("# "));
        if title.is_some() || d.slides.is_empty() {
            d.slides.push(Slide {
                title: title.unwrap_or(line).to_owned(),
                ..Slide::default()
            });
            continue;
        }
        let s = d.slides.last_mut()?;
        if line == "@cover" {
            s.visual = "cover".into();
            continue;
        }
        if let Some(role) = line.strip_prefix("@layout:") {
            s.visual = role.trim().to_ascii_lowercase();
            continue;
        }
        if let Some(spec) = line.strip_prefix("@chart:") {
            // Generated charts must reproduce a data row supplied in the current request.
            // A model guess (even a plausible number) is not evidence.
            if checked_report || grounded_chart(spec, user) {
                s.chart = read_chart(spec)
            }
            continue;
        }
        if let Some((caption, path)) = line
            .strip_prefix("![")
            .and_then(|s| s.strip_suffix(')'))
            .and_then(|s| s.split_once("]("))
        {
            if named_image(user, path) {
                s.image = Some(path.to_owned());
                s.caption = caption.to_owned()
            }
            continue;
        }
        let p = line.trim_start_matches(['•', '-', '*', ' ']).trim();
        if !p.is_empty() {
            s.bullets.push(p.to_owned())
        }
    }
    Some(d)
}
fn override_type(files: &mut Package, name: &str, kind: &str) {
    let xml = &mut files[0].1;
    xml.insert_str(
        xml.len() - "</Types>".len(),
        &format!(r#"<Override PartName="/{name}" ContentType="{kind}"/>"#),
    );
}
pub(super) fn write(
    body: &str,
    structured: bool,
    root: &Path,
    user: &str,
    checked_report: bool,
) -> Option<Vec<u8>> {
    let mut d = if structured {
        serde_json::from_str::<Deck>(body).ok()?
    } else {
        parse(body, user, checked_report)?
    };
    if !d.title.trim().is_empty() {
        d.slides.insert(
            0,
            Slide {
                title: d.title,
                content: d.subtitle,
                visual: "cover".into(),
                ..Slide::default()
            },
        );
    } else if !d.subtitle.is_empty() {
        return None;
    }
    if !d.sources.is_empty() {
        if d.sources.len() > 12 || !d.sources.iter().all(|s| short(s, 300)) {
            return None;
        }
        let ru = d
            .slides
            .iter()
            .any(|s| s.title.chars().any(|c| ('А'..='я').contains(&c)));
        d.slides.push(Slide {
            title: if ru { "Источники" } else { "Sources" }.into(),
            bullets: d.sources,
            visual: "sources".into(),
            ..Slide::default()
        });
    }
    if d.slides.is_empty() || d.slides.len() > 12 {
        return None;
    }
    for s in &d.slides {
        if !short(&s.title, 240)
            || s.title.trim().is_empty()
            || !short(&s.content, 3600)
            || s.bullets.len() > 16
            || !s.bullets.iter().all(|l| short(l, 550))
            || !short(&s.caption, 200)
            || s.chart.as_ref().is_some_and(|c| !c.valid())
            || s.chart.is_some() && s.image.is_some()
        {
            return None;
        }
    }
    let style = Style::choose(&d.theme, &d.slides)?;
    let mut pkg = package::base(&d.slides, &style);
    let mut binary = Vec::new();
    let mut media_bytes = 0usize;
    for (i, s) in d.slides.iter().enumerate() {
        let n = i + 1;
        let mut targets = vec![(
            1,
            "slideLayout",
            "../slideLayouts/slideLayout1.xml".to_owned(),
        )];
        let image = if let Some(path) = &s.image {
            let item = media::load(root, path)?;
            media_bytes = media_bytes.checked_add(item.bytes.len())?;
            if media_bytes > 10 * 1024 * 1024 {
                return None;
            }
            let name = format!("ppt/media/image{n}.png");
            override_type(&mut pkg, &name, "image/png");
            targets.push((2, "image", format!("../media/image{n}.png")));
            binary.push((name, item.bytes));
            Some((item.width, item.height))
        } else {
            None
        };
        if let Some(c) = &s.chart {
            chart::add(&mut pkg, &mut binary, c, n, &style)?;
            targets.push((2, "chart", format!("../charts/chart{n}.xml")));
        }
        pkg.push((
            format!("ppt/slides/slide{n}.xml"),
            render::slide(s, &style, i, image),
        ));
        pkg.push((
            format!("ppt/slides/_rels/slide{n}.xml.rels"),
            relationships(
                targets
                    .iter()
                    .map(|(i, t, target)| (*i, *t, target.as_str())),
            ),
        ));
    }
    pack(pkg, binary)
}

#[cfg(test)]
mod tests;
