use super::*;
type Box4 = [u32; 4]; // points on a 960×540 canvas
const TREE: &str =
    r#"<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>"#;
fn emu(n: u32) -> u32 {
    n * 12700
}
fn xf(b: Box4, tag: &str) -> String {
    let [x, y, w, h] = b.map(emu);
    format!(r#"<{tag}:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{w}" cy="{h}"/></{tag}:xfrm>"#)
}
struct Canvas {
    next: u32,
    xml: String,
}
impl Canvas {
    fn id(&mut self) -> u32 {
        self.next += 1;
        self.next
    }
    fn shape(&mut self, box_: Box4, fill: &str, kind: &str, line: Option<&str>) {
        let id = self.id();
        let x = xf(box_, "a");
        let paint = if fill.is_empty() {
            "<a:noFill/>".into()
        } else {
            format!(r#"<a:solidFill><a:srgbClr val="{fill}"/></a:solidFill>"#)
        };
        let stroke = line
            .map(|c| format!(r#"<a:solidFill><a:srgbClr val="{c}"/></a:solidFill>"#))
            .unwrap_or_else(|| "<a:noFill/>".into());
        self.xml += &format!(
            r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="Shape {id}"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{x}<a:prstGeom prst="{kind}"><a:avLst/></a:prstGeom>{paint}<a:ln w="19050">{stroke}</a:ln></p:spPr></p:sp>"#
        );
    }
    fn text(&mut self, b: Box4, lines: &[&str], font: &str, color: &str, size: u32, bold: bool) {
        if lines.is_empty() {
            return;
        }
        let id = self.id();
        let x = xf(b, "a");
        let size = fitted(lines, b, size) * 100;
        let weight = if bold { "1" } else { "0" };
        let mut body = String::new();
        for line in lines {
            let t = escape(*line);
            body += &format!(
                r#"<a:p><a:pPr><a:lnSpc><a:spcPct val="100000"/></a:lnSpc></a:pPr><a:r><a:rPr sz="{size}" b="{weight}"><a:solidFill><a:srgbClr val="{color}"/></a:solidFill><a:latin typeface="{font}"/><a:ea typeface="{font}"/><a:cs typeface="{font}"/></a:rPr><a:t>{t}</a:t></a:r><a:endParaRPr sz="{size}"/></a:p>"#
            )
        }
        self.xml += &format!(
            r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="Text {id}"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr>{x}<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/><a:ln><a:noFill/></a:ln></p:spPr><p:txBody><a:bodyPr wrap="square" lIns="0" rIns="0" tIns="0" bIns="0"><a:normAutofit/></a:bodyPr><a:lstStyle/>{body}</p:txBody></p:sp>"#
        );
    }
    fn chart(&mut self, b: Box4) {
        let id = self.id();
        let x = xf(b, "p");
        self.xml += &format!(
            r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="{id}" name="Data chart"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>{x}<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" r:id="rId2"/></a:graphicData></a:graphic></p:graphicFrame>"#
        );
    }
    fn picture(&mut self, b: Box4, (w, h): (u32, u32), caption: &str) {
        let scale = (b[2] as f64 / f64::from(w)).min(b[3] as f64 / f64::from(h));
        let w = (f64::from(w) * scale).round().max(1.) as u32;
        let h = (f64::from(h) * scale).round().max(1.) as u32;
        let id = self.id();
        let x = xf([b[0] + (b[2] - w) / 2, b[1] + (b[3] - h) / 2, w, h], "a");
        let alt = escape(caption);
        self.xml += &format!(
            r#"<p:pic><p:nvPicPr><p:cNvPr id="{id}" name="Illustration" descr="{alt}"/><p:cNvPicPr><a:picLocks noChangeAspect="1"/></p:cNvPicPr><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="rId2"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>{x}<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr></p:pic>"#
        );
    }
}
fn fitted(lines: &[&str], b: Box4, max: u32) -> u32 {
    for s in (11..=max).rev() {
        let cap = (b[2] as f64 / (s as f64 * 0.57)).max(1.) as usize;
        let used: usize = lines
            .iter()
            .map(|line| {
                let mut n = 1;
                let mut pos = 0;
                for word in line.split_whitespace() {
                    let len = word.chars().count();
                    if pos > 0 && pos + len + 1 > cap {
                        n += 1;
                        pos = 0
                    }
                    n += len.saturating_sub(1) / cap;
                    pos = if len > cap {
                        (len - 1) % cap + 1
                    } else {
                        pos + len + usize::from(pos > 0)
                    }
                }
                n
            })
            .sum();
        if used as f64 * s as f64 * 1.25 <= b[3] as f64 {
            return s;
        }
    }
    11
}
fn auto_layout(s: &Slide, lines: &[&str], idx: usize, style: &Style) -> &'static str {
    let t = s.title.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|k| t.contains(k));
    if s.visual == "sources" || matches!(t.as_str(), "источники" | "sources" | "references")
    {
        return "sources";
    }
    if s.visual == "cover" || idx == 0 && lines.is_empty() {
        return "cover";
    }
    if lines.len() == 1 || s.visual == "focus" || lines.is_empty() {
        return "focus";
    }
    if s.visual == "process"
        || has(&[
            "этап",
            "процесс",
            "порядок",
            "маршрут",
            "цикл",
            "workflow",
            "process",
            "steps",
            "sequence",
            "cycle",
        ])
    {
        return "process";
    }
    if matches!(s.visual.as_str(), "comparison" | "numbers")
        || has(&[
            "сравн",
            "вариант",
            "compare",
            "contrast",
            "alternativ",
            "versus",
        ])
    {
        return "compare";
    }
    if s.visual == "cards" {
        return "cards";
    }
    if lines.len() == 2 {
        return "compare";
    }
    if lines.len() == 3 && (style.seed as usize + idx) % 2 == 0 {
        return "cards";
    }
    "editorial"
}
pub(super) fn slide(s: &Slide, style: &Style, index: usize, image: Option<(u32, u32)>) -> String {
    let mut c = Canvas {
        next: 1,
        xml: String::new(),
    };
    let a = style.accent.as_str();
    let tit = &s.title[..];
    let lines: Vec<&str> = s
        .content
        .lines()
        .chain(s.bullets.iter().map(String::as_str))
        .filter(|l| !l.trim().is_empty())
        .collect();
    let mut layout = auto_layout(s, &lines, index, style);
    if s.chart.is_some() {
        layout = "chart"
    } else if image.is_some() {
        layout = "image"
    }
    let sans = "Segoe UI";
    let bg = style.bg;
    match layout {
        "cover" => {
            // Different compositions, not a single recolored cover. Motifs are abstract
            // and decorative; never manufacture quantitative graphics without data.
            match style.family {
                "ocean" | "midnight" => {
                    let (dark, light, trim) = if style.family == "midnight" {
                        (style.bg, style.ink, a)
                    } else {
                        (style.ink, style.bg, "91CFD6")
                    };
                    c.shape([0, 0, 960, 540], dark, "rect", None);
                    c.shape([48, 54, 104, 4], trim, "rect", None);
                    c.shape([694, 60, 1, 415], trim, "rect", None);
                    for j in 0..4 {
                        for k in 0..5 {
                            let x = 724 + j * 60;
                            let y = 106 + k * 65;
                            c.shape([x, y, 6, 6], trim, "rect", None);
                        }
                    }
                    let x = 738 + style.seed % 25;
                    c.shape([x, 206, 117, 117], "", "rect", Some(trim));
                    c.shape([x + 23, 229, 71, 71], "", "rect", Some(trim));
                    c.text([50, 116, 611, 205], &[tit], style.display, light, 54, true);
                    c.text([54, 363, 576, 113], &lines, sans, light, 23, false);
                }
                "sand" => {
                    c.shape([0, 413, 960, 127], style.ink, "rect", None);
                    c.shape([45, 52, 134, 3], a, "rect", None);
                    c.shape([680, 74, 175, 240], style.panel, "rect", None);
                    c.shape([708, 115, 158, 158], a, "ellipse", None);
                    c.shape([812, 190, 103, 140], style.muted, "rect", None);
                    c.shape([716, 282, 62, 8], style.ink, "rect", None);
                    c.text(
                        [46, 114, 604, 250],
                        &[tit],
                        style.display,
                        style.ink,
                        53,
                        true,
                    );
                    c.text([50, 439, 845, 80], &lines, sans, style.bg, 23, false);
                }
                "forest" => {
                    c.shape([0, 0, 960, 40], style.panel, "rect", None);
                    c.shape([704, 52, 214, 431], style.panel, "roundRect", None);
                    for i in 0..3 {
                        c.shape(
                            [732 + i * 25, 161 + i * 27, 127 - i * 24, 127 - i * 24],
                            "",
                            "ellipse",
                            Some(a),
                        )
                    }
                    c.text(
                        [55, 109, 590, 216],
                        &[tit],
                        style.display,
                        style.ink,
                        51,
                        true,
                    );
                    c.shape([58, 342, 58, 4], a, "rect", None);
                    c.text([58, 370, 610, 108], &lines, sans, style.muted, 23, false);
                }
                _ => {
                    c.shape([0, 0, 960, 94], style.panel, "rect", None);
                    for j in 0..3 {
                        c.shape(
                            [790 + j * 42, 34, 25, 25],
                            if j == 1 { a } else { style.muted },
                            "ellipse",
                            None,
                        )
                    }
                    c.text(
                        [55, 149, 830, 180],
                        &[tit],
                        style.display,
                        style.ink,
                        53,
                        true,
                    );
                    c.shape([56, 347, 120, 5], a, "rect", None);
                    c.text([57, 385, 800, 102], &lines, sans, style.muted, 23, false);
                }
            }
        }
        "focus" => {
            c.shape([0, 0, 18, 540], a, "rect", None);
            c.text(
                [66, 69, 824, 125],
                &[tit],
                style.display,
                style.ink,
                39,
                true,
            );
            c.text([72, 220, 810, 248], &lines, style.display, a, 37, false);
        }
        _ => {
            // Long, wrapped headlines never collide with content beginning at y=155.
            c.text(
                [52, 40, 850, 102],
                &[tit],
                style.display,
                style.ink,
                38,
                true,
            );
            match layout {
                "chart" => {
                    let unit = &s.chart.as_ref().unwrap().unit;
                    if !unit.is_empty() {
                        c.text([55, 147, 788, 30], &[unit], sans, style.muted, 17, false)
                    }
                    let wide = lines.is_empty();
                    c.chart([45, 183, if wide { 858 } else { 536 }, 312]);
                    if !wide {
                        c.shape([615, 198, 5, 280], a, "rect", None);
                        c.text([645, 205, 256, 269], &lines, sans, style.ink, 22, false)
                    }
                }
                "image" => {
                    let wide = lines.is_empty();
                    let w = if wide { 850 } else { 520 };
                    c.shape([53, 150, w, 310], style.panel, "rect", None);
                    c.picture([63, 160, w - 20, 290], image.unwrap(), &s.caption);
                    if !s.caption.is_empty() {
                        c.text(
                            [55, 474, w, 50],
                            &[&s.caption],
                            sans,
                            style.muted,
                            15,
                            false,
                        )
                    }
                    if !wide {
                        c.text([607, 170, 295, 320], &lines, sans, style.ink, 24, false)
                    }
                }
                "compare" => {
                    let middle = lines.len().div_ceil(2);
                    for (i, column) in [&lines[..middle], &lines[middle..]].into_iter().enumerate()
                    {
                        let x = 53 + i as u32 * 442;
                        c.shape(
                            [x, 156, 412, 330],
                            if i == 0 { style.panel } else { bg },
                            "rect",
                            if i == 0 { None } else { Some(style.muted) },
                        );
                        c.shape([x + 22, 182, 32, 5], a, "rect", None);
                        c.text([x + 25, 211, 361, 250], column, sans, style.ink, 27, false);
                    }
                }
                "process" if (2..=4).contains(&lines.len()) => {
                    let w = 850 / lines.len() as u32;
                    c.shape(
                        [75, 195, w * (lines.len() as u32 - 1), 3],
                        style.muted,
                        "rect",
                        None,
                    );
                    for (i, line) in lines.iter().enumerate() {
                        let x = 56 + i as u32 * w;
                        c.shape([x, 180, 34, 34], a, "ellipse", None);
                        c.text([x, 242, w - 23, 218], &[line], sans, style.ink, 23, false)
                    }
                }
                "cards" if (2..=3).contains(&lines.len()) => {
                    let step = 864 / lines.len() as u32;
                    for (i, line) in lines.iter().enumerate() {
                        let x = 54 + i as u32 * step;
                        c.shape([x, 166, step - 14, 315], style.panel, "rect", None);
                        c.shape([x + 21, 191, 36, 6], a, "rect", None);
                        c.text(
                            [x + 22, 233, step - 59, 215],
                            &[line],
                            sans,
                            style.ink,
                            23,
                            false,
                        )
                    }
                }
                "sources" => {
                    c.shape([53, 158, 5, 321], a, "rect", None);
                    c.text([79, 158, 815, 340], &lines, sans, style.ink, 21, false)
                }
                _ => {
                    if lines.len() > 5 {
                        let m = lines.len().div_ceil(2);
                        c.text([54, 154, 405, 337], &lines[..m], sans, style.ink, 20, false);
                        c.text(
                            [499, 154, 406, 337],
                            &lines[m..],
                            sans,
                            style.ink,
                            20,
                            false,
                        )
                    } else if !lines.is_empty() {
                        let step = 334 / lines.len() as u32;
                        for (i, line) in lines.iter().enumerate() {
                            let y = 167 + i as u32 * step;
                            c.shape([61, y + 8, 13, 13], a, "ellipse", None);
                            c.text([98, y, 800, step - 9], &[line], sans, style.ink, 25, false);
                        }
                    }
                }
            }
        }
    }
    let elements = c.xml;
    format!(
        r#"<p:sld xmlns:p="{PPT}" xmlns:a="{DRAW}" xmlns:r="{REL}"><p:cSld><p:bg><p:bgPr><a:solidFill><a:srgbClr val="{bg}"/></a:solidFill><a:effectLst/></p:bgPr></p:bg><p:spTree>{TREE}{elements}</p:spTree></p:cSld></p:sld>"#
    )
}
