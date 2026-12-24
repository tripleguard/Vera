//! Word structures for renderer-generated research reports. Literal documents keep literal text.
use super::{escape, Package, PKG_REL, REL};

fn cells(line: &str) -> Option<Vec<&str>> {
    let line = line.trim().strip_prefix('|')?.strip_suffix('|')?;
    if line.contains("\\|") {
        return None;
    } // Do not reinterpret escaped literal pipes.
    let row: Vec<_> = line.split('|').map(str::trim).collect();
    (2..=6).contains(&row.len()).then_some(row)
}

pub(super) fn table(lines: &[&str], xml: &mut String) -> usize {
    if lines.len() < 3 {
        return 0;
    }
    let Some(header) = cells(lines[0]) else {
        return 0;
    };
    let width = header.len();
    let Some(sep) = cells(lines[1]) else { return 0 };
    if sep.len() != width
        || !sep.iter().all(|v| {
            let v = v.trim_matches(':');
            v.len() >= 3 && v.bytes().all(|b| b == b'-')
        })
    {
        return 0;
    }
    let mut rows = vec![header];
    for line in &lines[2..] {
        let line = line.trim();
        if !line.starts_with('|') {
            break;
        }
        let Some(row) = cells(line) else { return 0 };
        if row.len() != width || rows.len() >= 100 {
            return 0;
        }
        rows.push(row);
    }
    if rows.len() < 2 {
        return 0;
    }
    let cell_width = 9000 / width;
    xml.push_str(r#"<w:tbl><w:tblPr><w:tblW w:w="5000" w:type="pct"/><w:tblBorders><w:top w:val="single" w:sz="6" w:color="CBD5E1"/><w:bottom w:val="single" w:sz="6" w:color="CBD5E1"/><w:insideH w:val="single" w:sz="4" w:color="DAE1E9"/></w:tblBorders><w:tblLayout w:type="fixed"/><w:tblCellMar><w:top w:w="70" w:type="dxa"/><w:left w:w="75" w:type="dxa"/><w:bottom w:w="70" w:type="dxa"/><w:right w:w="75" w:type="dxa"/></w:tblCellMar></w:tblPr><w:tblGrid>"#);
    for _ in 0..width {
        xml.push_str(&format!(r#"<w:gridCol w:w="{cell_width}"/>"#));
    }
    xml.push_str("</w:tblGrid>");
    for (idx, row) in rows.iter().enumerate() {
        xml.push_str("<w:tr>");
        if idx == 0 {
            xml.push_str("<w:trPr><w:tblHeader/></w:trPr>");
        }
        for cell in row {
            let fill = if idx == 0 {
                r#"<w:shd w:val="clear" w:fill="E7EDF3"/>"#
            } else {
                ""
            };
            let bold = if idx == 0 { "<w:b/>" } else { "" };
            xml.push_str(&format!(r#"<w:tc><w:tcPr><w:tcW w:w="{cell_width}" w:type="dxa"/>{fill}</w:tcPr><w:p><w:pPr><w:spacing w:after="45"/></w:pPr><w:r><w:rPr>{bold}<w:sz w:val="21"/></w:rPr><w:t xml:space="preserve">{}</w:t></w:r></w:p></w:tc>"#,escape(*cell)));
        }
        xml.push_str("</w:tr>");
    }
    xml.push_str("</w:tbl>");
    rows.len() + 1
}

#[derive(Default)]
pub(super) struct Sources(Vec<String>);

impl Sources {
    // Produced by the report writer as "[n] public-url". Only HTTP(S) sources
    // are active; no file/UNC, shell, document templates or embedded media.
    pub(super) fn paragraph(&mut self, line: &str, xml: &mut String) -> bool {
        if self.0.len() >= 64 {
            return false;
        }
        let Some((number, url)) = line.trim().split_once(char::is_whitespace) else {
            return false;
        };
        let Some(n) = number
            .strip_prefix('[')
            .and_then(|n| n.strip_suffix(']'))
            .and_then(|n| n.parse::<u16>().ok())
        else {
            return false;
        };
        if n == 0
            || url.chars().any(char::is_whitespace)
            || crate::tools::web::public_url(url).is_none()
        {
            return false;
        }
        self.0.push(url.into());
        let id = self.0.len();
        xml.push_str(&format!(r#"<w:p><w:pPr><w:spacing w:after="100"/></w:pPr><w:r><w:t xml:space="preserve">{number} </w:t></w:r><w:hyperlink r:id="rId{id}"><w:r><w:rPr><w:color w:val="285E81"/><w:u w:val="single"/><w:sz w:val="21"/></w:rPr><w:t xml:space="preserve">{}</w:t></w:r></w:hyperlink></w:p>"#,escape(url)));
        true
    }
    pub(super) fn finish(self, files: &mut Package) {
        if self.0.is_empty() {
            return;
        }
        let mut rels = format!(r#"<Relationships xmlns="{PKG_REL}">"#);
        for (i, u) in self.0.iter().enumerate() {
            rels.push_str(&format!(r#"<Relationship Id="rId{}" Type="{REL}/hyperlink" Target="{}" TargetMode="External"/>"#,i+1,escape(u)));
        }
        rels.push_str("</Relationships>");
        files.push(("word/_rels/document.xml.rels".into(), rels));
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn word_comparison_table_and_citations_are_native_only_in_reports() {
        let text="# Scope\n| Device | Cost |\n|:---|---:|\n| A < B | $7 |\n| B | $8 |\n## Sources\n[1] https://example.com/report?a=1&b=2\n[2] file:///C:/test.docx";
        let pkg = super::super::document(text, "", "", true);
        let xml = &pkg.iter().find(|f| f.0 == "word/document.xml").unwrap().1;
        assert!(xml.contains("<w:tbl>"));
        assert_eq!(xml.matches("<w:tc>").count(), 6);
        assert!(xml.contains("A &lt; B"));
        assert!(!xml.contains("|:---"));
        assert_eq!(xml.matches("<w:hyperlink ").count(), 1);
        let rels = &pkg
            .iter()
            .find(|f| f.0 == "word/_rels/document.xml.rels")
            .unwrap()
            .1;
        assert!(rels.contains("a=1&amp;b=2"));
        assert!(!rels.contains("file:"));
        let literal = super::super::document(text, "", "", false);
        let plain = &literal
            .iter()
            .find(|f| f.0 == "word/document.xml")
            .unwrap()
            .1;
        assert!(plain.contains("|:---"));
        assert!(!plain.contains("<w:tbl>"));
        assert!(!plain.contains("<w:hyperlink "));
    }
}
