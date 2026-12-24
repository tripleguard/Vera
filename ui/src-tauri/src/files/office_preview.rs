//! Read-only OOXML viewport. Parts are streamed from the local file; never follow
//! hyperlinks, invoke Office, unpack to disk, or pass document contents to the model.
use quick_xml::{
    events::{BytesStart, Event},
    Reader, XmlVersion,
};
use serde::Serialize;
use std::{
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
    path::Path,
    sync::Mutex,
    time::{Duration, Instant},
};
use zip::ZipArchive;

#[path = "office_sheet.rs"]
mod sheet;
const INVALID: &str = "office_invalid";
const LIMIT: &str = "office_limit";
const MAX_FILE: u64 = 32 << 20;
const MAX_PART: u64 = 32 << 20;
const PAGE: usize = 48;
const COLS: usize = 64;
const CELL: usize = 2048;
const CAP: usize = 192 << 10;
static WORKER: Mutex<()> = Mutex::new(());
type Res<T> = Result<T, &'static str>;

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Preview {
    kind: &'static str,
    blocks: Vec<Block>,
    sheets: Vec<String>,
    rows: Vec<SheetRow>,
    more: bool,
    clipped: bool,
}
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Block {
    Paragraph { level: u8, text: String },
    Row { table: u32, cells: Vec<String> },
}
#[derive(Serialize)]
struct SheetRow {
    number: u32,
    cells: Vec<String>,
}

struct Package {
    zip: ZipArchive<File>,
    deadline: Instant,
    consumed: u64,
}
impl Package {
    fn open(mut file: File) -> Res<Self> {
        let n = file.metadata().map_err(|_| INVALID)?.len();
        if n > MAX_FILE {
            return Err(LIMIT);
        }
        if n < 22 {
            return Err(INVALID);
        }
        // Bound the central directory before the general ZIP parser allocates metadata.
        // Office packages here never need ZIP64, split archives or self-extracting stubs.
        let len = n.min(65557) as usize;
        file.seek(SeekFrom::End(-(len as i64)))
            .map_err(|_| INVALID)?;
        let mut tail = vec![0; len];
        file.read_exact(&mut tail).map_err(|_| INVALID)?;
        let e = (0..=len - 22)
            .rev()
            .find(|&i| {
                tail[i..].starts_with(b"PK\x05\x06")
                    && i + 22 + u16::from_le_bytes([tail[i + 20], tail[i + 21]]) as usize == len
            })
            .ok_or(INVALID)?;
        let count = u16::from_le_bytes([tail[e + 10], tail[e + 11]]);
        let cd_len = u32::from_le_bytes(tail[e + 12..e + 16].try_into().unwrap());
        if count > 4096 || cd_len > 1 << 20 {
            return Err(LIMIT);
        }
        if tail[e + 4..e + 8] != [0; 4] || tail[e + 8..e + 10] != tail[e + 10..e + 12] {
            return Err(INVALID);
        }
        file.rewind().map_err(|_| INVALID)?;
        let zip = ZipArchive::new(file).map_err(|_| INVALID)?;
        if zip.len() > 4096 {
            return Err(LIMIT);
        }
        Ok(Self {
            zip,
            deadline: Instant::now() + Duration::from_secs(3),
            consumed: 0,
        })
    }
    fn has(&self, part: &str) -> bool {
        self.zip.index_for_name(part).is_some()
    }
    fn scan(
        &mut self,
        part: &str,
        max: u64,
        mut visit: impl FnMut(&Event<'_>) -> Res<bool>,
    ) -> Res<()> {
        let f = self.zip.by_name(part).map_err(|_| INVALID)?;
        let size = f.size();
        if size > max || size > MAX_PART || self.consumed > 48 << 20 {
            return Err(LIMIT);
        }
        let mut xml = Reader::from_reader(BufReader::new(f.take(size + 1)));
        xml.config_mut().expand_empty_elements = true;
        let mut buf = Vec::with_capacity(4096);
        let mut depth = 0u32;
        for i in 0..1_000_000 {
            if i % 512 == 0 && Instant::now() > self.deadline {
                return Err(LIMIT);
            }
            let ev = xml.read_event_into(&mut buf).map_err(|_| INVALID)?;
            let at = xml.buffer_position();
            if at > size || at + self.consumed > 48 << 20 || buf_limit(&ev) {
                return Err(LIMIT);
            }
            match &ev {
                Event::Start(_) => {
                    depth += 1;
                    if depth > 96 {
                        return Err(LIMIT);
                    }
                }
                Event::End(_) => {
                    depth = depth.checked_sub(1).ok_or(INVALID)?;
                }
                Event::DocType(_) => return Err(INVALID),
                Event::Eof => {
                    if depth != 0 {
                        return Err(INVALID);
                    }
                    self.consumed += at;
                    return Ok(());
                }
                _ => (),
            }
            if !visit(&ev)? {
                self.consumed += at;
                return Ok(());
            }
            buf.clear();
        }
        Err(LIMIT)
    }
}
fn buf_limit(ev: &Event<'_>) -> bool {
    match ev {
        Event::Start(t) => t.len() > 65536,
        Event::Text(t) => t.len() > 1 << 20,
        Event::CData(t) => t.len() > 1 << 20,
        _ => false,
    }
}
fn attr(t: &BytesStart<'_>, k: &str) -> Option<String> {
    t.attributes()
        .filter_map(Result::ok)
        .find(|a| a.key.local_name().as_ref() == k)
        .and_then(|a| {
            a.normalized_value(XmlVersion::Implicit1_0)
                .ok()
                .map(|s| s.into_owned())
        })
}
fn fragment<'a>(e: &Event<'a>) -> Res<std::borrow::Cow<'a, str>> {
    use std::borrow::Cow;
    Ok(match e {
        Event::Text(v) => v.xml10_content(),
        Event::CData(v) => v.xml10_content(),
        Event::GeneralRef(r) => match r.as_ref() {
            "amp" => Cow::Borrowed("&"),
            "lt" => Cow::Borrowed("<"),
            "gt" => Cow::Borrowed(">"),
            "quot" => Cow::Borrowed("\""),
            "apos" => Cow::Borrowed("'"),
            _ => Cow::Owned(
                r.resolve_char_ref()
                    .map_err(|_| INVALID)?
                    .ok_or(INVALID)?
                    .to_string(),
            ),
        },
        _ => Cow::Borrowed(""),
    })
}
fn append(s: &mut String, add: &str, cap: usize, clipped: &mut bool) {
    let left = cap.saturating_sub(s.len());
    let mut take = add.len().min(left);
    while !add.is_char_boundary(take) {
        take -= 1
    }
    s.push_str(&add[..take]);
    *clipped |= take != add.len();
}
fn heading(name: &str) -> u8 {
    let s = name.trim().to_ascii_lowercase();
    if s == "title" {
        return 1;
    }
    s.strip_prefix("heading")
        .and_then(|n| n.trim().parse::<u8>().ok())
        .filter(|n| (1..=6).contains(n))
        .unwrap_or(0)
}
fn word_styles(pkg: &mut Package) -> Res<std::collections::HashMap<String, u8>> {
    let mut result = std::collections::HashMap::new();
    if !pkg.has("word/styles.xml") {
        return Ok(result);
    }
    let (mut id, mut level) = (None, 0);
    pkg.scan("word/styles.xml", 2 << 20, |e| {
        match e {
            Event::Start(t) => match t.local_name().as_ref() {
                "style" => {
                    id = if attr(t, "type").as_deref() == Some("paragraph") {
                        attr(t, "styleId")
                    } else {
                        None
                    };
                    level = 0
                }
                "name" if id.is_some() => level = attr(t, "val").map_or(0, |v| heading(&v)),
                "outlineLvl" if id.is_some() => {
                    if let Some(n) = attr(t, "val")
                        .and_then(|v| v.parse::<u8>().ok())
                        .filter(|n| *n < 6)
                    {
                        level = n + 1;
                    }
                }
                _ => (),
            },
            Event::End(t) if t.local_name().as_ref() == "style" => {
                if let Some(key) = id.take() {
                    if level > 0 {
                        if result.len() >= 1024 {
                            return Err(LIMIT);
                        }
                        result.insert(key, level);
                    }
                }
            }
            _ => (),
        }
        Ok(true)
    })?;
    Ok(result)
}
fn word(pkg: &mut Package, page: usize) -> Res<Preview> {
    let styles = word_styles(pkg)?;
    let mut out = Preview {
        kind: "word",
        ..Default::default()
    };
    let (mut text, mut cell) = (String::new(), String::new());
    let mut cells = Vec::new();
    let (mut tbl, mut id, mut in_cell, mut in_text, mut level) = (0u32, 0, false, false, 0u8);
    let (mut index, mut bytes) = (0usize, 0usize);
    let mut body = false;
    pkg.scan("word/document.xml", MAX_PART, |ev| {
        let record = index / PAGE == page;
        match ev {
            Event::Start(t) => match t.local_name().as_ref() {
                "body" => body = true,
                "tbl" => {
                    tbl += 1;
                    if tbl == 1 {
                        id += 1
                    }
                }
                "tr" if tbl == 1 => cells.clear(),
                "tc" if tbl == 1 => {
                    cell.clear();
                    in_cell = true;
                }
                "p" => {
                    text.clear();
                    level = 0
                }
                "t" => in_text = true,
                "pStyle" if record => {
                    let s = attr(t, "val").unwrap_or_default();
                    level = styles.get(&s).copied().unwrap_or_else(|| heading(&s));
                }
                "outlineLvl" if record => {
                    level = attr(t, "val")
                        .and_then(|v| v.parse::<u8>().ok())
                        .filter(|n| *n < 6)
                        .map_or(0, |n| n + 1);
                }
                "tab" | "br" | "cr" if record => append(
                    &mut text,
                    if t.local_name().as_ref() == "tab" {
                        "\t"
                    } else {
                        "\n"
                    },
                    8192,
                    &mut out.clipped,
                ),
                _ => (),
            },
            Event::End(t) => {
                let n = t.local_name();
                let k = n.as_ref();
                if k == "t" {
                    in_text = false;
                }
                if k == "tc" && tbl == 1 {
                    if record {
                        if cells.len() < COLS {
                            cells.push(std::mem::take(&mut cell))
                        } else {
                            out.clipped = true
                        }
                    }
                    in_cell = false;
                }
                if k == "p" && in_cell && record {
                    if !cell.is_empty() {
                        append(&mut cell, "\n", CELL, &mut out.clipped)
                    }
                    append(&mut cell, &text, CELL, &mut out.clipped);
                }
                if (k == "p" && tbl == 0 && body) || (k == "tr" && tbl == 1) {
                    if index / PAGE > page {
                        out.more = true;
                        return Ok(false);
                    }
                    if record {
                        if k == "p" {
                            bytes += text.len();
                            out.blocks.push(Block::Paragraph {
                                level,
                                text: std::mem::take(&mut text),
                            });
                        } else {
                            bytes += cells.iter().map(String::len).sum::<usize>();
                            out.blocks.push(Block::Row {
                                table: id,
                                cells: std::mem::take(&mut cells),
                            });
                        }
                    }
                    index += 1;
                }
                if k == "tbl" {
                    tbl = tbl.saturating_sub(1);
                }
            }
            Event::Text(_) | Event::CData(_) | Event::GeneralRef(_) if record && in_text => {
                let cap = 8192.min(CAP.saturating_sub(bytes));
                append(&mut text, &fragment(ev)?, cap, &mut out.clipped)
            }
            _ => (),
        }
        Ok(true)
    })?;
    if !body {
        return Err(INVALID);
    }
    Ok(out)
}

// Check the opened Windows object itself as well as the pre-open canonical path:
// a replaced junction during the open cannot redirect a read outside the root.
fn final_path(file: &File) -> Res<std::path::PathBuf> {
    use std::{
        ffi::OsString,
        os::windows::{ffi::OsStringExt, io::AsRawHandle},
    };
    use windows_sys::Win32::Storage::FileSystem::GetFinalPathNameByHandleW;
    let handle = file.as_raw_handle();
    let mut buffer = vec![0u16; 512];
    loop {
        let n = unsafe {
            GetFinalPathNameByHandleW(handle, buffer.as_mut_ptr(), buffer.len() as u32, 0)
        } as usize;
        if n == 0 || n > 32768 {
            return Err("office_path");
        }
        if n < buffer.len() {
            return Ok(OsString::from_wide(&buffer[..n]).into());
        }
        buffer.resize(n + 1, 0);
    }
}
pub(super) fn load(root: &Path, path: &Path, sheet: usize, page: usize) -> Result<Preview, String> {
    let work = || -> Res<Preview> {
        if page > 2047 || sheet >= 256 {
            return Err(LIMIT);
        }
        super::folder_browser::validate(root).map_err(|_| "office_path")?;
        super::folder_browser::validate(path).map_err(|_| "office_path")?;
        let root = root.canonicalize().map_err(|_| "office_missing")?;
        let path = path.canonicalize().map_err(|_| "office_missing")?;
        if !path.starts_with(&root) || path == root {
            return Err("office_path");
        }
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext == "doc" || ext == "xls" {
            return Err("office_legacy");
        }
        if ext != "docx" && ext != "xlsx" {
            return Err("office_invalid");
        }
        let _worker = WORKER.lock().map_err(|_| INVALID)?;
        let file = File::open(&path).map_err(|_| "office_missing")?;
        if !final_path(&file)?.starts_with(&root) {
            return Err("office_path");
        }
        if !file.metadata().map_err(|_| INVALID)?.is_file() {
            return Err(INVALID);
        }
        let mut pkg = Package::open(file)?;
        if ext == "docx" {
            word(&mut pkg, page)
        } else {
            self::sheet::read(&mut pkg, sheet, page)
        }
    };
    work().map_err(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::{write::SimpleFileOptions, ZipWriter};
    fn fixture(root: &Path, name: &str, entries: &[(&str, &str)]) -> std::path::PathBuf {
        let path = root.join(name);
        let mut zip = ZipWriter::new(File::create(&path).unwrap());
        for &(key, xml) in entries {
            zip.start_file(key, SimpleFileOptions::default()).unwrap();
            zip.write_all(xml.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        path
    }
    #[test]
    fn styles_unicode_and_word_boundaries() {
        let root = tempfile::tempdir().unwrap();
        let styles = r#"<styles><style type="paragraph" styleId="custom"><name val="heading 2"/></style></styles>"#;
        let text=format!("<document><body><p><pStyle val=\"custom\"/><t>Тест &amp; привет</t></p>{}</body></document>","<p><t>A</t></p>".repeat(PAGE));
        let path = fixture(
            root.path(),
            "notes.docx",
            &[("word/document.xml", &text), ("word/styles.xml", styles)],
        );
        let p = load(root.path(), &path, 0, 0).unwrap();
        assert!(matches!(&p.blocks[0],Block::Paragraph{level:2,text} if text=="Тест & привет"));
        assert_eq!(p.blocks.len(), PAGE);
        assert!(p.more);
        let p = load(root.path(), &path, 0, 1).unwrap();
        assert_eq!(p.blocks.len(), 1);
        assert!(!p.more);
    }
    #[test]
    fn alternate_date_epoch_and_inert_uncached_formula() {
        let root = tempfile::tempdir().unwrap();
        let path = fixture(
            root.path(),
            "book.xlsx",
            &[
                (
                    "xl/workbook.xml",
                    r#"<workbook xmlns:r="rels"><workbookPr date1904="true"/><sheets><sheet name="Notes" r:id="r1"/></sheets></workbook>"#,
                ),
                (
                    "xl/_rels/workbook.xml.rels",
                    r#"<Relationships><Relationship Id="r1" Type="office/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
                ),
                (
                    "xl/styles.xml",
                    r#"<styleSheet><cellXfs><xf numFmtId="0"/><xf numFmtId="14"/></cellXfs></styleSheet>"#,
                ),
                (
                    "xl/worksheets/sheet1.xml",
                    r#"<worksheet><sheetData><row r="7"><c r="B7" s="1"><v>1</v></c><c r="C7"><f>SUM(1,2)</f></c></row></sheetData></worksheet>"#,
                ),
            ],
        );
        let r = load(root.path(), &path, 0, 0).unwrap();
        assert_eq!(r.rows[0].number, 7);
        assert_eq!(r.rows[0].cells, ["", "1904-01-02", "=SUM(1,2)"]);
    }
    #[test]
    fn invalid_packages_and_scope_are_not_viewed() {
        let temp = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let bad = fixture(
            temp.path(),
            "broken.docx",
            &[("word/document.xml", "<document><body><p>")],
        );
        assert_eq!(
            load(temp.path(), &bad, 0, 0).err().as_deref(),
            Some(INVALID)
        );
        assert_eq!(
            load(outside.path(), &bad, 0, 0).err().as_deref(),
            Some("office_path")
        );
        assert_eq!(
            load(temp.path(), &bad, 0, 2048).err().as_deref(),
            Some(LIMIT)
        );
        let doc = fixture(temp.path(), "old.doc", &[]);
        assert_eq!(
            load(temp.path(), &doc, 0, 0).err().as_deref(),
            Some("office_legacy")
        );
    }
}
