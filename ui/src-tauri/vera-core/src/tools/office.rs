use super::documents::Format;
use quick_xml::escape::escape;
use serde::Deserialize;
use std::io::{Cursor, Write};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

const TYPES: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const PKG_REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const SHEET: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const PPT: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const DRAW: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";

type Package = Vec<(String, String)>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    content: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    author: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Cell {
    Text(String),
    Number(serde_json::Number),
    Bool(bool),
    Empty(()),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Workbook {
    data: Vec<Vec<Cell>>,
    #[serde(default)]
    headers: Vec<String>,
    #[serde(default = "default_sheet_name")]
    sheet_name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Deck {
    slides: Vec<Slide>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    subtitle: String,
    #[serde(default)]
    theme: String,
    #[serde(default)]
    sources: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Slide {
    title: String,
    #[serde(default)]
    content: String,
    #[serde(default)]
    bullets: Vec<String>,
    #[serde(default)]
    visual: String,
}

fn valid_text(text: &str) -> bool {
    text.chars().all(|ch| {
        matches!(ch, '\t' | '\r' | '\n')
            || !ch.is_control() && !matches!(ch, '\u{fffe}' | '\u{ffff}')
    })
}

pub(super) fn write(format: Format, body: &str, structured: bool, report: bool) -> Option<Vec<u8>> {
    if !valid_text(body) {
        return None;
    }
    let package = match (format, structured) {
        (Format::Docx, true) => {
            let args: Document = serde_json::from_str(body).ok()?;
            if args.content.trim().is_empty()
                || ![&args.content, &args.title, &args.author]
                    .into_iter()
                    .all(|text| valid_text(text))
            {
                return None;
            }
            document(&args.content, &args.title, &args.author, false)
        }
        (Format::Docx, false) => document(body, "", "", report),
        (Format::Xlsx, true) => workbook(serde_json::from_str(body).ok()?)?,
        (Format::Xlsx, false) => workbook(parse_table(body))?,
        (Format::Pptx, true) => presentation(prepare_deck(serde_json::from_str(body).ok()?)?)?,
        (Format::Pptx, false) => presentation(parse_deck(body))?,
        (Format::Pdf | Format::Doc, _) => return None,
    };
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, body) in package {
        zip.start_file(name, options).ok()?;
        zip.write_all(body.as_bytes()).ok()?;
    }
    Some(zip.finish().ok()?.into_inner())
}

fn package(main_name: &str, main: &str, extras: &[(&str, &str)]) -> Package {
    let mut content = format!(
        r#"<Types xmlns="{TYPES}"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>"#
    );
    for (name, suffix) in std::iter::once((main_name, main)).chain(extras.iter().copied()) {
        content.push_str(&format!(r#"<Override PartName="/{name}" ContentType="application/vnd.openxmlformats-officedocument.{suffix}+xml"/>"#));
    }
    content.push_str("</Types>");
    vec![
        ("[Content_Types].xml".into(), content),
        (
            "_rels/.rels".into(),
            relationships([(1, "officeDocument", main_name)]),
        ),
    ]
}

fn relationships<'a>(items: impl IntoIterator<Item = (usize, &'a str, &'a str)>) -> String {
    let mut xml = format!(r#"<Relationships xmlns="{PKG_REL}">"#);
    for (id, kind, target) in items {
        xml.push_str(&format!(
            r#"<Relationship Id="rId{id}" Type="{REL}/{kind}" Target="{target}"/>"#
        ));
    }
    xml.push_str("</Relationships>");
    xml
}

fn core_properties(files: &mut Package, title: &str, author: &str) {
    if title.is_empty() && author.is_empty() {
        return;
    }
    let types = &mut files[0].1;
    types.insert_str(types.len() - "</Types>".len(),
        r#"<Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>"#);
    let relationships = &mut files[1].1;
    relationships.insert_str(relationships.len() - "</Relationships>".len(), &format!(
        r#"<Relationship Id="rId2" Type="{PKG_REL}/metadata/core-properties" Target="docProps/core.xml"/>"#));
    files.push(("docProps/core.xml".into(), format!(
        r#"<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>{}</dc:title><dc:creator>{}</dc:creator></cp:coreProperties>"#,
        escape(title), escape(author))));
}

fn document(body: &str, title: &str, author: &str, report: bool) -> Package {
    let path = "word/document.xml";
    let mut files = package(path, "wordprocessingml.document.main", &[]);
    core_properties(&mut files, title, author);
    let mut xml = format!(r#"<w:document xmlns:w="{WORD}"><w:body>"#);
    if !title.is_empty() {
        xml.push_str(&format!(r#"<w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:b/><w:sz w:val="36"/></w:rPr><w:t xml:space="preserve">{}</w:t></w:r></w:p>"#, escape(title)));
    }
    for line in body.lines() {
        if report {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let (value, size, level) = if let Some(title) = line.strip_prefix("# ") {
                (title, 38, Some(0))
            } else if let Some(title) = line.strip_prefix("## ") {
                (title, 29, Some(1))
            } else {
                (line, 23, None)
            };
            let heading = level
                .map(|n| format!(r#"<w:outlineLvl w:val="{n}"/>"#))
                .unwrap_or_default();
            let (keep, bold, before, color) = if level.is_some() {
                ("<w:keepNext/>", "<w:b/>", 240, "203954")
            } else {
                ("", "", 0, "252C34")
            };
            let text = value
                .strip_prefix("- ")
                .map(|s| format!("• {s}"))
                .unwrap_or_else(|| value.to_owned());
            xml.push_str(&format!(r#"<w:p><w:pPr>{keep}<w:spacing w:before="{before}" w:after="140" w:line="300" w:lineRule="auto"/>{heading}</w:pPr><w:r><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri"/>{bold}<w:color w:val="{color}"/><w:sz w:val="{size}"/></w:rPr><w:t xml:space="preserve">{}</w:t></w:r></w:p>"#,escape(&text)));
            continue;
        }
        xml.push_str(&format!(
            r#"<w:p><w:r><w:t xml:space="preserve">{}</w:t></w:r></w:p>"#,
            escape(line)
        ));
    }
    xml.push_str("</w:body></w:document>");
    files.push((path.into(), xml));
    files
}

fn default_sheet_name() -> String {
    "Лист1".into()
}

fn parse_table(body: &str) -> Workbook {
    let data = body
        .lines()
        .map(|line| {
            let separator = if line.contains('\t') {
                '\t'
            } else if line.contains(';') {
                ';'
            } else {
                '\u{1f}'
            };
            line.split(separator)
                .map(|field| {
                    let field = field.trim();
                    serde_json::from_str::<serde_json::Number>(field)
                        .ok()
                        .map_or_else(|| Cell::Text(field.into()), Cell::Number)
                })
                .collect()
        })
        .collect();
    Workbook {
        data,
        headers: Vec::new(),
        sheet_name: default_sheet_name(),
    }
}

fn workbook(args: Workbook) -> Option<Package> {
    if args.data.is_empty()
        || args.data.len() > 1000
        || args.headers.len() > 256
        || args.data.iter().any(|row| row.len() > 256)
        || !(1..=31).contains(&args.sheet_name.chars().count())
        || args
            .sheet_name
            .contains(['\\', '/', '?', '*', ':', '[', ']'])
        || args.sheet_name.starts_with('\'')
        || args.sheet_name.ends_with('\'')
        || !valid_text(&args.sheet_name)
        || args.headers.iter().any(|text| !valid_text(text))
        || args
            .data
            .iter()
            .flatten()
            .any(|cell| matches!(cell, Cell::Text(text) if !valid_text(text)))
    {
        return None;
    }
    let path = "xl/workbook.xml";
    let sheet = "xl/worksheets/sheet1.xml";
    let mut files = package(
        path,
        "spreadsheetml.sheet.main",
        &[
            (sheet, "spreadsheetml.worksheet"),
            ("xl/styles.xml", "spreadsheetml.styles"),
        ],
    );
    files.push((path.into(), format!(r#"<workbook xmlns="{SHEET}" xmlns:r="{REL}"><sheets><sheet name="{}" sheetId="1" r:id="rId1"/></sheets></workbook>"#, escape(&args.sheet_name))));
    files.push((
        "xl/_rels/workbook.xml.rels".into(),
        relationships([
            (1, "worksheet", "worksheets/sheet1.xml"),
            (2, "styles", "styles.xml"),
        ]),
    ));
    files.push(("xl/styles.xml".into(), format!(r#"<styleSheet xmlns="{SHEET}"><fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border/></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="0" fontId="1" fillId="0" borderId="0" xfId="0" applyFont="1"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#)));
    let mut xml = format!(r#"<worksheet xmlns="{SHEET}"><sheetData>"#);
    if !args.headers.is_empty() {
        xml.push_str("<row>");
        for header in args.headers {
            xml.push_str(&inline_cell(&header, r#" s="1""#));
        }
        xml.push_str("</row>");
    }
    for row in args.data {
        xml.push_str("<row>");
        for cell in row {
            match cell {
                Cell::Text(text) => xml.push_str(&inline_cell(&text, "")),
                Cell::Number(number) => xml.push_str(&format!("<c><v>{number}</v></c>")),
                Cell::Bool(value) => {
                    xml.push_str(&format!(r#"<c t="b"><v>{}</v></c>"#, u8::from(value)))
                }
                Cell::Empty(()) => xml.push_str("<c/>"),
            }
        }
        xml.push_str("</row>");
    }
    xml.push_str("</sheetData></worksheet>");
    files.push((sheet.into(), xml));
    Some(files)
}

fn inline_cell(text: &str, style: &str) -> String {
    format!(
        r#"<c t="inlineStr"{style}><is><t xml:space="preserve">{}</t></is></c>"#,
        escape(text)
    )
}

fn parse_deck(body: &str) -> Deck {
    let mut slides = Vec::<Slide>::new();
    for line in body.lines().filter(|line| !line.trim().is_empty()) {
        let title = line
            .trim()
            .strip_prefix("# ")
            .or_else(|| line.trim().strip_prefix("## "));
        if title.is_some() || slides.is_empty() {
            slides.push(Slide {
                title: title.unwrap_or(line).into(),
                content: String::new(),
                bullets: Vec::new(),
                visual: String::new(),
            });
        } else if let Some(slide) = slides.last_mut() {
            slide.bullets.push(line.into());
        }
    }
    Deck {
        slides,
        title: String::new(),
        subtitle: String::new(),
        theme: String::new(),
        sources: Vec::new(),
    }
}

fn prepare_deck(mut deck: Deck) -> Option<Deck> {
    if deck.sources.len() > 12
        || !deck
            .sources
            .iter()
            .all(|source| valid_text(source) && source.chars().count() <= 300)
        || !valid_text(&deck.title)
        || !valid_text(&deck.subtitle)
    {
        return None;
    }
    if !deck.title.is_empty() {
        deck.slides.insert(
            0,
            Slide {
                title: deck.title.clone(),
                content: std::mem::take(&mut deck.subtitle),
                bullets: Vec::new(),
                visual: "cover".into(),
            },
        );
    } else if !deck.subtitle.is_empty() {
        return None;
    }
    if !deck.sources.is_empty() {
        deck.slides.push(Slide {
            title: "Источники".into(),
            content: String::new(),
            bullets: std::mem::take(&mut deck.sources),
            visual: String::new(),
        });
    }
    Some(deck)
}

fn presentation(deck: Deck) -> Option<Package> {
    let slides = deck.slides;
    if slides.is_empty()
        || slides.len() > 12
        || slides.iter().any(|slide| {
            slide.title.trim().is_empty()
                || !valid_text(&slide.title)
                || !valid_text(&slide.content)
                || slide.bullets.iter().any(|bullet| !valid_text(bullet))
        })
    {
        return None;
    }
    let palette = Palette::from_name(&deck.theme)?;
    let main = "ppt/presentation.xml";
    let master = "ppt/slideMasters/slideMaster1.xml";
    let layout = "ppt/slideLayouts/slideLayout1.xml";
    let theme = "ppt/theme/theme1.xml";
    let names: Vec<_> = (1..=slides.len())
        .map(|index| format!("ppt/slides/slide{index}.xml"))
        .collect();
    let mut entries = vec![
        (master, "presentationml.slideMaster"),
        (layout, "presentationml.slideLayout"),
        (theme, "theme"),
    ];
    entries.extend(
        names
            .iter()
            .map(|name| (name.as_str(), "presentationml.slide")),
    );
    let mut files = package(main, "presentationml.presentation.main", &entries);
    core_properties(&mut files, &deck.title, "");
    let mut ids = String::new();
    for index in 1..=slides.len() {
        ids.push_str(&format!(
            r#"<p:sldId id="{}" r:id="rId{}"/>"#,
            255 + index,
            index + 1
        ));
    }
    files.push((main.into(), format!(r#"<p:presentation xmlns:p="{PPT}" xmlns:r="{REL}"><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst><p:sldIdLst>{ids}</p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/><p:notesSz cx="6858000" cy="9144000"/></p:presentation>"#)));
    let targets: Vec<_> = names
        .iter()
        .map(|name| name.trim_start_matches("ppt/"))
        .collect();
    files.push((
        "ppt/_rels/presentation.xml.rels".into(),
        relationships(
            std::iter::once((1, "slideMaster", "slideMasters/slideMaster1.xml")).chain(
                targets
                    .iter()
                    .enumerate()
                    .map(|(index, path)| (index + 2, "slide", *path)),
            ),
        ),
    ));
    let tree = r#"<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>"#;
    let color_map = r#"<p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/>"#;
    files.push((master.into(), format!(r#"<p:sldMaster xmlns:p="{PPT}" xmlns:r="{REL}"><p:cSld><p:spTree>{tree}</p:spTree></p:cSld>{color_map}<p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/></p:sldLayoutIdLst></p:sldMaster>"#)));
    files.push((
        "ppt/slideMasters/_rels/slideMaster1.xml.rels".into(),
        relationships([
            (1, "slideLayout", "../slideLayouts/slideLayout1.xml"),
            (2, "theme", "../theme/theme1.xml"),
        ]),
    ));
    files.push((layout.into(), format!(r#"<p:sldLayout xmlns:p="{PPT}" type="blank"><p:cSld><p:spTree>{tree}</p:spTree></p:cSld></p:sldLayout>"#)));
    files.push((
        "ppt/slideLayouts/_rels/slideLayout1.xml.rels".into(),
        relationships([(1, "slideMaster", "../slideMasters/slideMaster1.xml")]),
    ));
    files.push((theme.into(), slide_theme(&palette)));
    for (offset, slide) in slides.into_iter().enumerate() {
        let number = offset + 1;
        let cover = slide.visual == "cover";
        let heading_bounds = if cover {
            [600000, 1440000, 10900000, 1750000]
        } else {
            [600000, 420000, 10900000, 960000]
        };
        let heading = slide_text(
            2,
            heading_bounds,
            if cover { 4200 } else { 3000 },
            palette.accent,
            [slide.title.as_str()].into_iter(),
        );
        let lines: Vec<_> = slide
            .content
            .lines()
            .chain(slide.bullets.iter().map(String::as_str))
            .collect();
        let body = match slide.visual.as_str() {
            "comparison" | "numbers" if lines.len() > 1 => {
                let midpoint = lines.len().div_ceil(2);
                let (left, right) = lines.split_at(midpoint);
                slide_text(
                    3,
                    [600000, 1570000, 5000000, 4780000],
                    1900,
                    palette.ink,
                    left.iter().copied(),
                ) + &slide_text(
                    4,
                    [6400000, 1570000, 5000000, 4780000],
                    1900,
                    palette.ink,
                    right.iter().copied(),
                )
            }
            _ => slide_text(
                3,
                [
                    600000,
                    if cover { 3300000 } else { 1570000 },
                    10900000,
                    if cover { 2400000 } else { 4780000 },
                ],
                1900,
                palette.ink,
                lines.into_iter(),
            ),
        };
        let background = palette.background;
        files.push((names[offset].clone(), format!(r#"<p:sld xmlns:p="{PPT}" xmlns:a="{DRAW}"><p:cSld><p:bg><p:bgPr><a:solidFill><a:srgbClr val="{background}"/></a:solidFill><a:effectLst/></p:bgPr></p:bg><p:spTree>{tree}{heading}{body}</p:spTree></p:cSld></p:sld>"#)));
        files.push((
            format!("ppt/slides/_rels/slide{number}.xml.rels"),
            relationships([(1, "slideLayout", "../slideLayouts/slideLayout1.xml")]),
        ));
    }
    Some(files)
}

fn slide_text<'a>(
    id: u32,
    [x, y, width, height]: [u32; 4],
    size: u32,
    color: &str,
    lines: impl Iterator<Item = &'a str>,
) -> String {
    let mut xml = format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="Text {id}"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{width}" cy="{height}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/></p:spPr><p:txBody><a:bodyPr/><a:lstStyle/>"#
    );
    let mut lines = lines.peekable();
    if lines.peek().is_none() {
        xml.push_str("<a:p/>");
    }
    for line in lines {
        xml.push_str(&format!(
            r#"<a:p><a:r><a:rPr sz="{size}"><a:solidFill><a:srgbClr val="{color}"/></a:solidFill></a:rPr><a:t>{}</a:t></a:r></a:p>"#,
            escape(line)
        ));
    }
    xml.push_str("</p:txBody></p:sp>");
    xml
}

struct Palette {
    background: &'static str,
    ink: &'static str,
    accent: &'static str,
}

impl Palette {
    fn from_name(name: &str) -> Option<Self> {
        let (background, ink, accent) = match name {
            "" | "auto" | "ocean" | "white" | "light_blue" => ("F5F8FC", "122033", "177DDC"),
            "midnight" => ("101724", "F7FAFF", "65C4FF"),
            "forest" | "mint" => ("F5F7F2", "183126", "23856D"),
            "violet" | "lavender" => ("F8F6FC", "231C35", "7657D6"),
            "sand" | "beige" => ("FBF7EF", "30271F", "D56B3F"),
            _ => return None,
        };
        Some(Self {
            background,
            ink,
            accent,
        })
    }
}

fn slide_theme(palette: &Palette) -> String {
    let mut colors = String::new();
    for (role, color) in [
        ("dk1", "111111"),
        ("lt1", "FFFFFF"),
        ("dk2", "263348"),
        ("lt2", "F2F4F7"),
        ("accent1", palette.accent),
        ("accent2", "8A5E44"),
        ("accent3", "457963"),
        ("accent4", "73578A"),
        ("accent5", "B77924"),
        ("accent6", "5B6A81"),
        ("hlink", "1450A0"),
        ("folHlink", "634685"),
    ] {
        colors.push_str(&format!(
            r#"<a:{role}><a:srgbClr val="{color}"/></a:{role}>"#
        ));
    }
    let fonts = r#"<a:latin typeface="Arial"/><a:ea typeface=""/><a:cs typeface=""/>"#;
    let fill = r#"<a:solidFill><a:schemeClr val="phClr"/></a:solidFill>"#;
    let line = format!("<a:ln>{fill}</a:ln>");
    let effect = "<a:effectStyle><a:effectLst/></a:effectStyle>";
    format!(
        r#"<a:theme xmlns:a="{DRAW}" name="Vera"><a:themeElements><a:clrScheme name="Vera">{colors}</a:clrScheme><a:fontScheme name="Arial"><a:majorFont>{fonts}</a:majorFont><a:minorFont>{fonts}</a:minorFont></a:fontScheme><a:fmtScheme name="Vera"><a:fillStyleLst>{fill}{fill}{fill}</a:fillStyleLst><a:lnStyleLst>{line}{line}{line}</a:lnStyleLst><a:effectStyleLst>{effect}{effect}{effect}</a:effectStyleLst><a:bgFillStyleLst>{fill}{fill}{fill}</a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>"#
    )
}
