use super::*;
use std::collections::HashMap;

fn worksheet_target(raw: &str) -> Option<String> {
    let s = if let Some(abs) = raw.strip_prefix('/') {
        abs.into()
    } else {
        format!("xl/{raw}")
    };
    if !s.starts_with("xl/worksheets/")
        || !s.ends_with(".xml")
        || s.contains([':', '\\', '#', '?'])
        || s.split('/').any(|p| p.is_empty() || p == ".." || p == ".")
    {
        return None;
    }
    Some(s)
}
fn workbook(pkg: &mut Package) -> Res<(Vec<(String, String)>, bool)> {
    let mut rels = HashMap::new();
    pkg.scan("xl/_rels/workbook.xml.rels", 1 << 20, |e| {
        if let Event::Start(t) = e {
            if t.local_name().as_ref() == "Relationship"
                && attr(t, "Type").is_some_and(|s| s.ends_with("/worksheet"))
                && !attr(t, "TargetMode").is_some_and(|v| v.eq_ignore_ascii_case("external"))
            {
                if let (Some(key), Some(dest)) = (
                    attr(t, "Id"),
                    attr(t, "Target").and_then(|v| worksheet_target(&v)),
                ) {
                    if rels.len() >= 256 {
                        return Err(LIMIT);
                    }
                    rels.insert(key, dest);
                }
            }
        }
        Ok(true)
    })?;
    let mut sheets = vec![];
    let mut epoch = false;
    pkg.scan("xl/workbook.xml", 1 << 20, |e| {
        if let Event::Start(t) = e {
            match t.local_name().as_ref() {
                "workbookPr" => {
                    epoch = matches!(attr(t, "date1904").as_deref(), Some("1" | "true"))
                }
                "sheet" => {
                    if let (Some(title), Some(path)) = (
                        attr(t, "name"),
                        attr(t, "id").and_then(|k| rels.get(&k).cloned()),
                    ) {
                        if title.len() > 256 || sheets.len() >= 256 {
                            return Err(LIMIT);
                        }
                        if !matches!(attr(t, "state").as_deref(), Some("hidden" | "veryHidden")) {
                            sheets.push((title, path))
                        }
                    }
                }
                _ => (),
            }
        }
        Ok(true)
    })?;
    if sheets.is_empty() {
        return Err(INVALID);
    }
    Ok((sheets, epoch))
}
fn col(raw: &str) -> Option<usize> {
    let mut n: usize = 0;
    let mut it = raw.bytes().peekable();
    while it.peek().is_some_and(u8::is_ascii_alphabetic) {
        n = n
            .checked_mul(26)?
            .checked_add((it.next()?.to_ascii_uppercase() - b'A' + 1) as usize)?
    }
    (n > 0 && it.peek().is_some() && it.all(|c| c.is_ascii_digit())).then(|| n - 1)
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum DateFormat {
    Date,
    Time,
    Both,
}
fn formats(pkg: &mut Package) -> Res<Vec<Option<DateFormat>>> {
    if !pkg.has("xl/styles.xml") {
        return Ok(vec![]);
    }
    let mut types = HashMap::new();
    let mut styles = vec![];
    let mut in_xfs = false;
    pkg.scan("xl/styles.xml", 2 << 20, |e| {
        match e {
            Event::Start(t) => match t.local_name().as_ref() {
                "numFmt" => {
                    if let (Some(id), Some(s)) = (
                        attr(t, "numFmtId").and_then(|x| x.parse::<usize>().ok()),
                        attr(t, "formatCode"),
                    ) {
                        let (mut quote, mut bracket, mut escaped) = (false, false, false);
                        let (mut date, mut time) = (false, false);
                        for ch in s.to_ascii_lowercase().chars() {
                            if escaped {
                                escaped = false;
                                continue;
                            }
                            match ch {
                                '\\' | '_' | '*' if !quote => escaped = true,
                                '"' => quote = !quote,
                                '[' if !quote => bracket = true,
                                ']' if !quote => bracket = false,
                                ';' if !quote && !bracket => break,
                                'd' | 'y' if !quote && !bracket => date = true,
                                'h' | 's' if !quote && !bracket => time = true,
                                _ => (),
                            }
                        }
                        if types.len() >= 2048 {
                            return Err(LIMIT);
                        }
                        types.insert(
                            id,
                            match (date, time) {
                                (true, true) => Some(DateFormat::Both),
                                (true, false) => Some(DateFormat::Date),
                                (false, true) => Some(DateFormat::Time),
                                _ => None,
                            },
                        );
                    }
                }
                "cellXfs" => in_xfs = true,
                "xf" if in_xfs => {
                    if styles.len() >= 8192 {
                        return Err(LIMIT);
                    }
                    styles.push(
                        match attr(t, "numFmtId")
                            .and_then(|v| v.parse::<usize>().ok())
                            .unwrap_or_default()
                        {
                            14..=17 | 27..=31 | 34..=36 | 50..=58 => Some(DateFormat::Date),
                            18..=21 | 32..=33 | 45 | 47 => Some(DateFormat::Time),
                            22 => Some(DateFormat::Both),
                            id => types.get(&id).copied().flatten(),
                        },
                    );
                }
                _ => (),
            },
            Event::End(t) if t.local_name().as_ref() == "cellXfs" => in_xfs = false,
            _ => (),
        }
        Ok(true)
    })?;
    Ok(styles)
}
fn date(value: &str, fmt: DateFormat, epoch: bool) -> Option<String> {
    let n = value.parse::<f64>().ok()?;
    if !(0.0..2958466.0).contains(&n) {
        return None;
    }
    let mut days = n.floor() as i64;
    let secs = (n.fract() * 86400.).round() as i64;
    days += secs / 86400;
    let date = if !epoch && days == 60 {
        "1900-02-29".into()
    } else {
        chrono::NaiveDate::from_ymd_opt(
            if epoch { 1904 } else { 1899 },
            if epoch { 1 } else { 12 },
            if epoch { 1 } else { 31 },
        )?
        .checked_add_days(chrono::Days::new(
            (days - if !epoch && days > 60 { 1 } else { 0 }) as u64,
        ))?
        .to_string()
    };
    let time = format!(
        "{:02}:{:02}:{:02}",
        secs / 3600 % 24,
        secs / 60 % 60,
        secs % 60
    );
    Some(match fmt {
        DateFormat::Time => time,
        DateFormat::Date => date,
        DateFormat::Both => format!("{date} {time}"),
    })
}
pub(super) fn read(pkg: &mut Package, sheet: usize, page: usize) -> Res<Preview> {
    let (meta, epoch) = workbook(pkg)?;
    let target = &meta.get(sheet).ok_or(INVALID)?.1;
    let mut out = Preview {
        kind: "excel",
        sheets: meta.iter().map(|(n, _)| n.clone()).collect(),
        ..Default::default()
    };
    let (mut ordinal, mut row_no, mut col_idx, mut next_col) = (0usize, 0u32, 0usize, 0usize);
    let (mut in_row, mut data, mut in_cell, mut capture, mut worksheet) =
        (false, false, false, "", false);
    let (mut val, mut formula, mut kind) = (String::new(), String::new(), String::new());
    let mut style = 0usize;
    let mut total = 0usize;
    let mut shared = HashMap::<usize, Vec<(usize, usize)>>::new();
    let mut dated = Vec::new();
    pkg.scan(target, MAX_PART, |e| {
        match e {
            Event::Start(t) => match t.local_name().as_ref() {
                "worksheet" => worksheet = true,
                "sheetData" => data = true,
                "row" if data => {
                    in_row = true;
                    row_no = attr(t, "r")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or_else(|| row_no.saturating_add(1));
                    if ordinal / PAGE > page {
                        out.more = true;
                        return Ok(false);
                    }
                    if ordinal / PAGE == page {
                        out.rows.push(SheetRow {
                            number: row_no,
                            cells: vec![],
                        });
                    }
                    next_col = 0;
                }
                "c" if in_row && ordinal / PAGE == page => {
                    col_idx = attr(t, "r").as_deref().and_then(col).unwrap_or(next_col);
                    next_col = col_idx.saturating_add(1);
                    in_cell = col_idx < COLS;
                    out.clipped |= !in_cell;
                    kind = attr(t, "t").unwrap_or_default();
                    style = attr(t, "s").and_then(|s| s.parse().ok()).unwrap_or(0);
                    val.clear();
                    formula.clear();
                }
                "t" | "v" if in_cell => capture = "v",
                "f" if in_cell => capture = "f",
                _ => (),
            },
            Event::End(t) => match t.local_name().as_ref() {
                "sheetData" => data = false,
                "row" if in_row => {
                    in_row = false;
                    ordinal += 1;
                    in_cell = false
                }
                "v" | "t" | "f" => capture = "",
                "c" if in_cell => {
                    in_cell = false;
                    capture = "";
                    let rid = out.rows.len() - 1;
                    let cells = &mut out.rows[rid].cells;
                    if cells.len() <= col_idx {
                        cells.resize(col_idx + 1, String::new())
                    }
                    if kind == "s" {
                        if let Ok(i) = val.trim().parse::<usize>() {
                            shared.entry(i).or_default().push((rid, col_idx));
                        } else {
                            return Err(INVALID);
                        }
                    } else {
                        let val = if kind == "b" {
                            if val == "1" {
                                "TRUE".into()
                            } else {
                                "FALSE".into()
                            }
                        } else if val.is_empty() && !formula.is_empty() {
                            format!("={formula}")
                        } else {
                            std::mem::take(&mut val)
                        };
                        if style != 0 && (kind.is_empty() || kind == "n") {
                            dated.push((rid, col_idx, style));
                        }
                        total += val.len();
                        cells[col_idx] = val;
                    }
                }
                _ => (),
            },
            Event::Text(_) | Event::CData(_) | Event::GeneralRef(_)
                if in_cell && !capture.is_empty() =>
            {
                append(
                    if capture == "f" {
                        &mut formula
                    } else {
                        &mut val
                    },
                    &fragment(e)?,
                    CELL.min(CAP.saturating_sub(total)),
                    &mut out.clipped,
                );
            }
            _ => (),
        }
        Ok(true)
    })?;
    if !worksheet {
        return Err(INVALID);
    }
    if !shared.is_empty() {
        let (mut i, mut listening, mut text, mut phonetic) = (0usize, false, false, false);
        let mut s = String::new();
        pkg.scan("xl/sharedStrings.xml", MAX_PART, |e| {
            match e {
                Event::Start(t) => match t.local_name().as_ref() {
                    "si" => {
                        listening = shared.contains_key(&i);
                        s.clear()
                    }
                    "rPh" => phonetic = true,
                    "t" => text = !phonetic,
                    _ => (),
                },
                Event::End(t) => match t.local_name().as_ref() {
                    "si" => {
                        if let Some(loc) = shared.remove(&i) {
                            for (r, c) in loc {
                                let v = &mut out.rows[r].cells[c];
                                v.clear();
                                append(
                                    v,
                                    &s,
                                    CELL.min(CAP.saturating_sub(total)),
                                    &mut out.clipped,
                                );
                                total += v.len();
                            }
                        }
                        i += 1;
                        if shared.is_empty() {
                            return Ok(false);
                        }
                    }
                    "t" => text = false,
                    "rPh" => phonetic = false,
                    _ => (),
                },
                Event::Text(_) | Event::CData(_) | Event::GeneralRef(_) if listening && text => {
                    append(&mut s, &fragment(e)?, CELL, &mut out.clipped)
                }
                _ => (),
            }
            Ok(true)
        })?;
        if !shared.is_empty() {
            return Err(INVALID);
        }
    }
    if !dated.is_empty() {
        let styles = formats(pkg)?;
        for (r, c, idx) in dated {
            if let Some(fmt) = styles.get(idx).copied().flatten() {
                let v = &mut out.rows[r].cells[c];
                if let Some(s) = date(v, fmt, epoch) {
                    *v = s
                }
            }
        }
    }
    Ok(out)
}
