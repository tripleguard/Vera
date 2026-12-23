use super::{Extracted, MAX_FILE, MAX_OUTPUT};
use std::{
    io::{Cursor, Read},
    sync::atomic::{AtomicBool, Ordering},
};

const CLX_INDEX: usize = 33;

fn word(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn dword(data: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize)
}

fn stream(container: &mut cfb::CompoundFile<Cursor<&[u8]>>, name: &str) -> Option<Vec<u8>> {
    let stream = container.open_stream(name).ok()?;
    if stream.len() > MAX_FILE {
        return None;
    }
    let mut buffer = Vec::new();
    stream.take(MAX_FILE + 1).read_to_end(&mut buffer).ok()?;
    (buffer.len() as u64 <= MAX_FILE).then_some(buffer)
}

pub(super) fn extract(bytes: &[u8], stop: &AtomicBool) -> Option<Extracted> {
    if bytes.len() as u64 > MAX_FILE || stop.load(Ordering::Acquire) {
        return None;
    }
    let mut container = cfb::CompoundFile::open(Cursor::new(bytes)).ok()?;
    let document = stream(&mut container, "/WordDocument")?;
    if word(&document, 0)? != 0xa5ec || word(&document, 2)? < 0x00c1 {
        return None;
    }
    let flags = word(&document, 10)?;
    if flags & 0x8100 != 0 {
        return None;
    }
    let lw = 34 + usize::from(word(&document, 32)?) * 2;
    let lw_count = usize::from(word(&document, lw)?);
    if lw_count < 4 {
        return None;
    }
    let main_end = dword(&document, lw + 2 + 3 * 4)?;
    if main_end == 0 {
        return Some(Extracted::default());
    }
    let pairs = lw + 2 + lw_count * 4;
    if usize::from(word(&document, pairs)?) <= CLX_INDEX {
        return None;
    }
    let clx_pair = pairs + 2 + CLX_INDEX * 8;
    let start = dword(&document, clx_pair)?;
    let length = dword(&document, clx_pair + 4)?;
    let table = stream(
        &mut container,
        if flags & 0x0200 == 0 {
            "/0Table"
        } else {
            "/1Table"
        },
    )?;
    let mut clx = table.get(start..start.checked_add(length)?)?;
    while clx.first() == Some(&1) {
        clx = clx.get(3 + usize::from(word(clx, 1)?)..)?;
    }
    if clx.first() != Some(&2) {
        return None;
    }
    let length = dword(clx, 1)?;
    let pieces = clx.get(5..5usize.checked_add(length)?)?;
    if length < 4 || (length - 4) % 12 != 0 || dword(pieces, 0)? != 0 {
        return None;
    }
    let count = (length - 4) / 12;
    let offsets = (count + 1) * 4;
    let mut result = Extracted::default();
    let mut position = 0;
    let mut fields = Vec::new();
    for index in 0..count {
        if stop.load(Ordering::Acquire) {
            return None;
        }
        let next = dword(pieces, (index + 1) * 4)?.min(main_end);
        let length = next.checked_sub(position)?;
        let encoded = dword(pieces, offsets + index * 8 + 2)?;
        let compressed = encoded & 0x4000_0000 != 0;
        let offset = encoded & 0x3fff_ffff;
        let (offset, width) = if compressed {
            (offset / 2, 1)
        } else {
            (offset, 2)
        };
        let end = offset.checked_add(length.checked_mul(width)?)?;
        let raw = document.get(offset..end)?;
        if compressed {
            for block in raw.chunks(2048) {
                let (decoded, _) = encoding_rs::WINDOWS_1252.decode_without_bom_handling(block);
                append(decoded.chars(), &mut result, &mut fields);
                if result.partial || stop.load(Ordering::Acquire) {
                    break;
                }
            }
        } else {
            let chars = raw
                .chunks_exact(2)
                .map(|p| u16::from_le_bytes([p[0], p[1]]));
            append(
                char::decode_utf16(chars).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)),
                &mut result,
                &mut fields,
            );
        }
        if stop.load(Ordering::Acquire) {
            return None;
        }
        position = next;
        if result.partial || position == main_end {
            return Some(result);
        }
    }
    None
}

fn append(chars: impl Iterator<Item = char>, result: &mut Extracted, fields: &mut Vec<bool>) {
    for ch in chars {
        let ch = match ch {
            '\u{13}' => {
                if fields.len() == 64 {
                    result.partial = true;
                    return;
                }
                fields.push(false);
                continue;
            }
            '\u{14}' => {
                if let Some(field) = fields.last_mut() {
                    *field = true;
                }
                continue;
            }
            '\u{15}' => {
                fields.pop();
                continue;
            }
            '\r' | '\u{0b}' | '\u{0c}' => '\n',
            '\u{07}' => '\t',
            ch if ch.is_control() && ch != '\t' && ch != '\n' => continue,
            ch => ch,
        };
        if fields.contains(&false) {
            continue;
        }
        if result.text.len() + ch.len_utf8() > MAX_OUTPUT {
            result.partial = true;
            return;
        }
        result.text.push(ch);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn reads_mixed_pieces_only_in_the_main_story() {
        let mut document = vec![0; 448];
        document[..2].copy_from_slice(&0xa5ecu16.to_le_bytes());
        document[2..4].copy_from_slice(&0xc1u16.to_le_bytes());
        document[10..12].copy_from_slice(&0x0200u16.to_le_bytes());
        document[34..36].copy_from_slice(&4u16.to_le_bytes());
        let first = b"Word\r";
        let second: Vec<_> = "Код ЁЖ\u{13}INCLUDETEXT\u{14}42\u{15}END"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let main_end = first.len() + second.len() / 2 - 3;
        document[48..52].copy_from_slice(&(main_end as u32).to_le_bytes());
        document[52..54].copy_from_slice(&34u16.to_le_bytes());
        let pair = 54 + CLX_INDEX * 8;
        document[pair..pair + 4].copy_from_slice(&2u32.to_le_bytes());
        document[pair + 4..pair + 8].copy_from_slice(&33u32.to_le_bytes());
        document[352..352 + first.len()].copy_from_slice(first);
        document[368..368 + second.len()].copy_from_slice(&second);

        let mut table = vec![0, 0, 2];
        table.extend_from_slice(&28u32.to_le_bytes());
        for cp in [0, first.len(), first.len() + second.len() / 2] {
            table.extend_from_slice(&(cp as u32).to_le_bytes());
        }
        for offset in [0x4000_0000u32 | 352 * 2, 368] {
            table.extend_from_slice(&0u16.to_le_bytes());
            table.extend_from_slice(&offset.to_le_bytes());
            table.extend_from_slice(&0u16.to_le_bytes());
        }
        let build = |document: &[u8]| {
            let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
            file.create_stream("/WordDocument")
                .unwrap()
                .write_all(document)
                .unwrap();
            file.create_stream("/1Table")
                .unwrap()
                .write_all(&table)
                .unwrap();
            file.into_inner().into_inner()
        };
        let stop = AtomicBool::new(false);
        let result = extract(&build(&document), &stop).unwrap();
        assert_eq!(result.text, "Word\nКод ЁЖ42");
        assert!(!result.partial);
        document[10..12].copy_from_slice(&0x0300u16.to_le_bytes());
        assert!(extract(&build(&document), &stop).is_none());
    }
}
