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

mod deck;
mod docx_report;
pub(super) use deck::grounded_chart;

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

pub(super) fn valid_text(text: &str) -> bool {
    text.chars().all(|ch| {
        matches!(ch, '\t' | '\r' | '\n')
            || !ch.is_control() && !matches!(ch, '\u{fffe}' | '\u{ffff}')
    })
}

pub(super) fn write(
    format: Format,
    body: &str,
    structured: bool,
    report: bool,
    workspace: &std::path::Path,
    user: &str,
) -> Option<Vec<u8>> {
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
        (Format::Pptx, _) => return deck::write(body, structured, workspace, user, report),
        (Format::Pdf | Format::Doc, _) => return None,
    };
    pack(package, Vec::new())
}

fn pack(package: Package, binary: Vec<(String, Vec<u8>)>) -> Option<Vec<u8>> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, body) in package {
        zip.start_file(name, options).ok()?;
        zip.write_all(body.as_bytes()).ok()?;
    }
    for (name, bytes) in binary {
        zip.start_file(name, options).ok()?;
        zip.write_all(&bytes).ok()?;
    }
    Some(zip.finish().ok()?.into_inner())
}

pub(super) fn empty_xlsx_parts() -> Vec<(String, String)> {
    package("xl/workbook.xml", "spreadsheetml.sheet.main", &[])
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
    let mut xml = format!(r#"<w:document xmlns:w="{WORD}" xmlns:r="{REL}"><w:body>"#);
    if !title.is_empty() {
        xml.push_str(&format!(r#"<w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:b/><w:sz w:val="36"/></w:rPr><w:t xml:space="preserve">{}</w:t></w:r></w:p>"#, escape(title)));
    }
    let lines:Vec<_>=body.lines().collect();
    let mut at=0;
    let mut source_links=docx_report::Sources::default();
    let mut bibliography=false;
    while at<lines.len() {
        let line=lines[at];at+=1;
        if report {
            let line = line.trim();
            if line.starts_with('|') {
                let consumed=docx_report::table(&lines[at-1..],&mut xml);
                if consumed>0 {at+=consumed-1;continue;}
            }
            if line.starts_with('#') {
                let heading=line.trim_start_matches('#').trim();
                bibliography=heading.eq_ignore_ascii_case("Sources")||heading=="Источники"||heading.eq_ignore_ascii_case("References");
            }
            if bibliography && source_links.paragraph(line,&mut xml) {continue;}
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
    source_links.finish(&mut files);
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
