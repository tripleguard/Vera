use super::{
    local_path::{path_quote_at, local_path, open_error, open_local, quoted_literal},
    ToolResult,
};
use quick_xml::{
    events::{BytesStart, Event},
    Reader, XmlVersion,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{Cursor, Read},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use zip::ZipArchive;

mod legacy_word;

pub(crate) const NAME: &str = "read_document";
pub(crate) const MAX_FILE: u64 = 20 * 1024 * 1024;
const MAX_PART: usize = 2 * 1024 * 1024;
const MAX_OUTPUT: usize = 6000;
const MAX_PAGES: usize = 12;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    Doc,
    Docx,
    Xlsx,
    Pptx,
    Pdf,
}

impl Format {
    pub fn from_name(name: &str) -> Option<Self> {
        let extension = Path::new(name).extension()?.to_str()?.to_ascii_lowercase();
        Some(match extension.as_str() {
            "doc" => Self::Doc,
            "docx" => Self::Docx,
            "xlsx" => Self::Xlsx,
            "pptx" => Self::Pptx,
            "pdf" => Self::Pdf,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Doc => "DOC",
            Self::Docx => "DOCX",
            Self::Xlsx => "XLSX",
            Self::Pptx => "PPTX",
            Self::Pdf => "PDF",
        }
    }
}

pub(crate) struct Request {
    path: String,
    format: Format,
}

impl Request {
    pub(crate) fn for_path(path: &str) -> Option<Self> {
        Some(Self {
            path: path.into(),
            format: Format::from_name(path)?,
        })
    }
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let at = text.char_indices().find(|&(at,ch)| path_quote_at(text, at, ch).is_some())?.0;
        if !matches!(
            text[..at].trim_end().to_lowercase().as_str(),
            "прочитай"
                | "прочитай файл"
                | "прочитай документ"
                | "извлеки текст из документа"
                | "прочитай презентацию"
                | "прочитай таблицу"
                | "прочитай pdf" | "read" | "read file" | "read document" | "extract text from document" | "read presentation" | "read spreadsheet" | "read pdf"
        ) {
            return None;
        }
        let (path, tail) = quoted_literal(&text[at..])?;
        if !matches!(tail.trim(), "" | ".") {
            return None;
        }
        Some(Self {
            path: path.into(),
            format: Format::from_name(path)?,
        })
    }

    pub fn arguments(&self) -> Value {
        json!({"path": self.path, "format": self.format.label()})
    }

    pub fn execute(&self, stop: &AtomicBool) -> ToolResult {
        let cancelled = || ToolResult::error("cancelled", "Чтение документа отменено.");
        if stop.load(Ordering::Acquire) { return cancelled(); }
        let Some(path) = local_path(&self.path) else {
            return ToolResult::needs_input(
                "invalid_path",
                "Укажите полный локальный путь к документу.".into(),
            );
        };
        let unreadable = || ToolResult::error("document_unreadable", "Файл документа недоступен.");
        let file = match open_local(&path, true) {
            Ok(f) => f,
            Err(e) => return open_error(&e, "not_found", "Документ по указанному пути не найден."),
        };
        let Ok(metadata) = file.metadata() else {
            return unreadable();
        };
        if !metadata.is_file() {
            return ToolResult::error("not_a_file", "Нужен файл документа, а не каталог.");
        }
        if metadata.len() > MAX_FILE {
            return limit();
        }
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        if file.take(MAX_FILE + 1).read_to_end(&mut bytes).is_err() {
            return unreadable();
        }
        if bytes.len() as u64 > MAX_FILE {
            return limit();
        }
        if stop.load(Ordering::Acquire) { return cancelled(); }
        let result = extract(&bytes, self.format, stop);
        if stop.load(Ordering::Acquire) { return cancelled(); }
        let Some(result) = result else {
            return ToolResult::error(
                "document_invalid",
                "Не удалось прочитать структуру документа.",
            );
        };
        let heading = format!("{} · {path}", self.format.label());
        if result.partial {
            return ToolResult::partial(
                "document_partial",
                format!(
                    "{heading}\n\n{}\n\nДокумент прочитан частично.",
                    result.text.trim()
                ),
            );
        }
        if result.text.trim().is_empty() {
            return ToolResult::ok(format!("{heading}\n\nТекст в документе не найден."));
        }
        ToolResult::ok(format!("{heading}\n\n{}", result.text.trim()))
    }
}

#[cfg(windows)]
#[test]
fn document_cancel_missing_and_invalid_are_distinct() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("document.docx");
    let r = Request::for_path(f.to_str().unwrap()).unwrap();
    assert_eq!(r.execute(&AtomicBool::new(true)).error_code, Some("cancelled"));
    assert_eq!(r.execute(&AtomicBool::new(false)).error_code, Some("not_found"));
    std::fs::write(&f, b"not a zip").unwrap();
    assert_eq!(r.execute(&AtomicBool::new(false)).error_code, Some("document_invalid"));
}

fn limit() -> ToolResult {
    ToolResult::error(
        "document_limit",
        "Поддерживаются документы размером до 20 МиБ.",
    )
}

#[derive(Default)]
pub(crate) struct Extracted {
    pub text: String,
    pub partial: bool,
}

impl Extracted {
    fn append(&mut self, text: &str) {
        self.append_limit(text, MAX_OUTPUT);
    }
    fn append_limit(&mut self, text: &str, max: usize) {
        let limit = max.saturating_sub(self.text.len());
        let mut at = limit.min(text.len());
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        self.text.push_str(&text[..at]);
        self.partial |= at < text.len();
    }
}

pub(crate) fn extract(bytes: &[u8], format: Format, stop: &AtomicBool) -> Option<Extracted> {
    if format == Format::Doc {
        return legacy_word::extract(bytes, stop);
    }
    if format == Format::Pdf {
        return pdf(bytes, stop);
    }
    let mut archive = ZipArchive::new(Cursor::new(bytes)).ok()?;
    if archive.len() > 2048 {
        return None;
    }
    let mut result = Extracted::default();
    if format == Format::Docx {
        let body = part(&mut archive, "word/document.xml")?;
        if let Some(properties) = part(&mut archive, "docProps/core.xml") {
            if let Some(author) =
                xml_parts(&properties, &["creator"], &["creator"], "").map(|parts| parts.join(""))
            {
                if !author.trim().is_empty() {
                    result.append(&format!("Автор: {}\n\n", author.trim()));
                }
            }
        }
        result.append(&xml_parts(&body, &["t"], &["p"], "\n")?.join(""));
        return Some(result);
    }
    let (prefix, heading) = if format == Format::Pptx {
        ("ppt/slides/slide", "Слайд")
    } else {
        ("xl/worksheets/sheet", "Лист")
    };
    let mut items: Vec<_> = archive
        .file_names()
        .flatten()
        .filter_map(|name| {
            let number = name
                .strip_prefix(prefix)?
                .strip_suffix(".xml")?
                .parse::<u32>()
                .ok()?;
            Some((number, name.into_owned()))
        })
        .collect();
    if items.is_empty() {
        return None;
    }
    items.sort_unstable_by_key(|(index, _)| *index);
    result.partial = items.len() > MAX_PAGES;
    let sheet_names = if format == Format::Xlsx {
        workbook_sheet_names(&mut archive).unwrap_or_default()
    } else {
        HashMap::new()
    };
    let shared = if format == Format::Xlsx
        && archive
            .file_names()
            .flatten()
            .any(|name| name == "xl/sharedStrings.xml")
    {
        xml_parts(
            &part(&mut archive, "xl/sharedStrings.xml")?,
            &["t"],
            &["si"],
            "",
        )?
    } else {
        Vec::new()
    };
    for (number, name) in items.into_iter().take(MAX_PAGES) {
        if stop.load(Ordering::Acquire) || result.text.len() == MAX_OUTPUT {
            result.partial = true;
            break;
        }
        let text = part(&mut archive, &name).and_then(|bytes| {
            if format == Format::Xlsx {
                sheet(&bytes, &shared)
            } else {
                Some(xml_parts(&bytes, &["t"], &["p"], "\n")?.join(""))
            }
        });
        if let Some(text) = text {
            let label = sheet_names
                .get(&name)
                .cloned()
                .unwrap_or_else(|| number.to_string());
            result.append(&format!("\n{heading} {label}\n{text}\n"));
        } else {
            result.partial = true;
        }
    }
    Some(result)
}

fn workbook_sheet_names(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
) -> Option<HashMap<String, String>> {
    let relations = part(archive, "xl/_rels/workbook.xml.rels")?;
    let workbook = part(archive, "xl/workbook.xml")?;
    let mut targets = HashMap::new();
    let mut xml = Reader::from_reader(relations.as_slice());
    loop {
        match xml.read_event().ok()? {
            Event::Start(tag) | Event::Empty(tag)
                if tag.local_name().as_ref() == "Relationship" =>
            {
                let (Some(kind), Some(id), Some(target)) = (
                    attribute(&tag, "Type"),
                    attribute(&tag, "Id"),
                    attribute(&tag, "Target"),
                ) else {
                    continue;
                };
                if !kind.ends_with("/worksheet") || attribute(&tag, "TargetMode").is_some() {
                    continue;
                }
                let name = target
                    .strip_prefix('/')
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("xl/{target}"));
                if name.starts_with("xl/worksheets/") {
                    targets.insert(id, name);
                }
            }
            Event::DocType(_) => return None,
            Event::Eof => break,
            _ => {}
        }
    }
    let mut names = HashMap::new();
    let mut xml = Reader::from_reader(workbook.as_slice());
    loop {
        match xml.read_event().ok()? {
            Event::Start(tag) | Event::Empty(tag) if tag.local_name().as_ref() == "sheet" => {
                let id = tag
                    .attributes()
                    .flatten()
                    .find(|attribute| attribute.key.as_ref().ends_with(":id"))
                    .and_then(|attribute| {
                        attribute
                            .normalized_value(XmlVersion::Implicit1_0)
                            .ok()
                            .map(|value| value.into_owned())
                    });
                if let Some((path, name)) = id
                    .as_ref()
                    .and_then(|id| targets.get(id))
                    .zip(attribute(&tag, "name"))
                {
                    names.insert(path.clone(), name);
                }
            }
            Event::DocType(_) => return None,
            Event::Eof => return Some(names),
            _ => {}
        }
    }
}

fn attribute(tag: &BytesStart<'_>, key: &str) -> Option<String> {
    tag.try_get_attribute(key)
        .ok()
        .flatten()?
        .normalized_value(XmlVersion::Implicit1_0)
        .ok()
        .map(|value| value.into_owned())
}

fn part(archive: &mut ZipArchive<Cursor<&[u8]>>, name: &str) -> Option<Vec<u8>> {
    let file = archive.by_name(name).ok()?;
    if file.size() > MAX_PART as u64 || file.is_dir() {
        return None;
    }
    let mut bytes = Vec::with_capacity(file.size() as usize);
    file.take(MAX_PART as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= MAX_PART).then_some(bytes)
}

fn xml_parts(
    bytes: &[u8],
    content: &[&str],
    delimiter: &[&str],
    separator: &str,
) -> Option<Vec<String>> {
    let mut xml = Reader::from_reader(bytes);
    let mut pieces = Vec::new();
    let mut fragment = String::new();
    let mut in_text = false;
    loop {
        match xml.read_event().ok()? {
            Event::Start(tag) => in_text |= content.contains(&tag.local_name().as_ref()),
            Event::End(tag) => {
                let local = tag.local_name();
                in_text &= !content.contains(&local.as_ref());
                if delimiter.contains(&local.as_ref()) {
                    fragment.push_str(separator);
                    pieces.push(std::mem::take(&mut fragment));
                }
            }
            Event::Text(text) if in_text => fragment.push_str(&text.xml10_content()),
            Event::GeneralRef(reference) if in_text => fragment.push(entity(&reference)?),
            Event::DocType(_) => return None,
            Event::Eof => break,
            _ => {}
        }
    }
    if !fragment.is_empty() {
        pieces.push(fragment);
    }
    Some(pieces)
}

fn entity(reference: &quick_xml::events::BytesRef<'_>) -> Option<char> {
    match reference.as_ref() {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => reference.resolve_char_ref().ok().flatten(),
    }
}

fn sheet(bytes: &[u8], shared: &[String]) -> Option<String> {
    let mut output=sheet_bounded(bytes,shared,MAX_OUTPUT)?;
    if output.partial { output.text.push('…'); }
    Some(output.text)
}
fn sheet_bounded(bytes: &[u8], shared: &[String], max:usize) -> Option<Extracted> {
    let mut xml = Reader::from_reader(bytes);
    let mut value = String::new();
    let mut output = Extracted::default();
    let mut kind = None;
    let mut in_value = false;
    loop {
        match xml.read_event().ok()? {
            Event::Start(tag) => match tag.local_name().as_ref() {
                "c" => {
                    value.clear();
                    kind = attribute(&tag, "t");
                }
                "t" | "v" => in_value = true,
                _ => {}
            },
            Event::End(tag) => match tag.local_name().as_ref() {
                "t" | "v" => in_value = false,
                "c" => {
                    let cell = match kind.as_deref() {
                        Some("s") => value
                            .trim()
                            .parse::<usize>()
                            .ok()
                            .and_then(|index| shared.get(index))?,
                        Some("b") if value.trim() == "1" => "TRUE",
                        Some("b") if value.trim() == "0" => "FALSE",
                        _ => &value,
                    };
                    output.append_limit(cell,max);
                    output.append_limit("\t",max);
                }
                "row" => output.append_limit("\n",max),
                _ => {}
            },
            Event::Empty(tag) if tag.local_name().as_ref() == "c" => output.append_limit("\t",max),
            Event::Text(text) if in_value => value.push_str(&text.xml10_content()),
            Event::GeneralRef(reference) if in_value => value.push(entity(&reference)?),
            Event::DocType(_) => return None,
            Event::Eof => break,
            _ => {}
        }
    }
    Some(output)
}

/// Read one section of the original uploaded document. No filesystem paths,
/// links, macros or external relationships are followed. The same compressed
/// part limits as preview extraction apply; the caller slices returned text.
pub(crate) fn attachment_section(bytes:&[u8], format:Format, section:usize, stop:&AtomicBool)
    -> Option<(Extracted,usize)> {
    if section==0 || stop.load(Ordering::Acquire) {return None}
    if format==Format::Pdf {
        let document=lopdf::Document::load_mem_with_options(bytes,lopdf::LoadOptions{
            max_decompressed_size:Some(4*MAX_PART),..Default::default()
        }).ok()?;
        if document.is_encrypted(){return None}
        let total=document.page_iter().count();
        if section>total{return None}
        let page=u32::try_from(section).ok()?;
        let text=document.extract_text_with_limit(&[page],4*MAX_PART).ok()
            .filter(|t|t.chars().any(char::is_alphanumeric))
            .or_else(||super::ocr::pdf_pages(bytes,&[page],stop).into_iter().find(|(p,_)|*p==page).map(|(_,t)|t))?;
        return Some((Extracted{text,partial:false},total))
    }
    if format==Format::Doc {return None}
    let mut archive=ZipArchive::new(Cursor::new(bytes)).ok()?;
    if archive.len()>2048{return None}
    if format==Format::Docx {
        if section!=1{return None}
        let body=part(&mut archive,"word/document.xml")?;
        return Some((Extracted{text:xml_parts(&body,&["t"],&["p"],"\n")?.join(""),partial:false},1))
    }
    let prefix=if format==Format::Pptx{"ppt/slides/slide"}else{"xl/worksheets/sheet"};
    let mut items:Vec<_>=archive.file_names().flatten().filter_map(|name|{
        let ordinal=name.strip_prefix(prefix)?.strip_suffix(".xml")?.parse::<u32>().ok()?;
        Some((ordinal,name.into_owned()))
    }).collect();
    items.sort_unstable_by_key(|(index,_)|*index);
    let total=items.len();
    let (_,name)=items.get(section-1)?;
    let body=part(&mut archive,name)?;
    let result=if format==Format::Pptx {
        Extracted{text:xml_parts(&body,&["t"],&["p"],"\n")?.join(""),partial:false}
    }else{
        let shared=if archive.file_names().flatten().any(|n|n=="xl/sharedStrings.xml"){
            xml_parts(&part(&mut archive,"xl/sharedStrings.xml")?,&["t"],&["si"],"")?
        }else{Vec::new()};
        // A short shared string reference could expand arbitrarily. Keep a
        // safety cap even on a large window and disclose if it was reached.
        sheet_bounded(&body,&shared,512*1024)?
    };
    Some((result,total))
}

fn pdf(bytes: &[u8], stop: &AtomicBool) -> Option<Extracted> {
    let options = lopdf::LoadOptions {
        max_decompressed_size: Some(4 * MAX_PART),
        ..Default::default()
    };
    let document = lopdf::Document::load_mem_with_options(bytes, options).ok()?;
    if document.is_encrypted() {
        return None;
    }
    let pages: Vec<_> = document.page_iter().take(MAX_PAGES + 1).collect();
    let mut result = Extracted {
        partial: pages.len() > MAX_PAGES,
        ..Default::default()
    };
    let mut missing = Vec::new();
    let mut content = Vec::new();
    for page in 1..=pages.len().min(MAX_PAGES) as u32 {
        if stop.load(Ordering::Acquire) {
            return None;
        }
        let text = document
            .extract_text_with_limit(&[page], 4 * MAX_PART)
            .ok()
            .filter(|text| text.chars().any(char::is_alphanumeric));
        if text.is_none() {
            missing.push(page);
        }
        content.push(text);
    }
    if !missing.is_empty() {
        let ocr = super::ocr::pdf_pages(bytes, &missing[..missing.len().min(4)], stop);
        for (page, text) in ocr {
            content[(page - 1) as usize] = Some(text);
        }
    }
    for (index, text) in content.into_iter().enumerate() {
        if let Some(text) = text {
            result.append(&format!("\nСтраница {}\n{}\n", index + 1, text.trim()));
        } else {
            result.partial = true;
            result.append(&format!("\nСтраница {}: текст не извлечён.\n", index + 1));
        }
    }
    Some(result)
}
