//! YAML 1.2 scalars (including literal/folded blocks), sequences and mappings.
//! Pull events before constructing nodes: no expansion of anchors, tags or merges.
use serde_json::{Map, Value};
use yaml_rust2::parser::{Event, Parser};

pub(super) fn split(text: &str) -> Option<(Map<String, Value>, &str)> {
    let text = text.trim_start_matches('\u{feff}').trim_start();
    let Some(rest) = text
        .strip_prefix("---\r\n")
        .or_else(|| text.strip_prefix("---\n"))
    else {
        return Some((Map::new(), text.trim()));
    };
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end_matches(['\r', '\n']) == "---" {
            let header = &rest[..at];
            let mut parser = Parser::new_from_str(header);
            let mut nodes = 0;
            let mut next = || {
                nodes += 1;
                if nodes > 512 {
                    return None;
                }
                parser.next_token().ok().map(|(event, _)| event)
            };
            if next()? != Event::StreamStart || next()? != Event::DocumentStart {
                return None;
            }
            let first = next()?;
            let Value::Object(map) = read(first, &mut next, 0)? else {
                return None;
            };
            if next()? != Event::DocumentEnd || next()? != Event::StreamEnd {
                return None;
            }
            return Some((map, rest[at + line.len()..].trim()));
        }
        at += line.len();
        if at > 16 * 1024 {
            break;
        }
    }
    None
}

fn read(event: Event, next: &mut impl FnMut() -> Option<Event>, depth: u8) -> Option<Value> {
    if depth > 8 {
        return None;
    }
    match event {
        Event::Scalar(s, _, 0, None) => Some(Value::String(s)),
        Event::MappingStart(0, None) => {
            let mut out = Map::new();
            loop {
                let key = match next()? {
                    Event::MappingEnd => break,
                    Event::Scalar(key, _, 0, None)
                        if !key.is_empty() && key.len() <= 128 && key != "<<" =>
                    {
                        key
                    }
                    _ => return None,
                };
                if out.contains_key(&key) {
                    return None;
                }
                let event = next()?;
                out.insert(key, read(event, next, depth + 1)?);
            }
            Some(Value::Object(out))
        }
        Event::SequenceStart(0, None) => {
            let mut out = Vec::new();
            loop {
                let event = next()?;
                if event == Event::SequenceEnd {
                    break;
                }
                out.push(read(event, next, depth + 1)?);
            }
            Some(Value::Array(out))
        }
        _ => None,
    }
}
