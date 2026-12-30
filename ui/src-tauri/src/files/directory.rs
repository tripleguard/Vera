use super::*;
use std::{cmp::Ordering, collections::BinaryHeap, ptr};
use windows_sys::Win32::Globalization::{
    CompareStringEx, NORM_IGNORECASE, NORM_IGNORENONSPACE, SORT_STRINGSORT,
};

const PAGE: usize = 200;

#[derive(Deserialize)]
pub struct Query {
    path: PathBuf,
    boundary: Option<(bool, String)>,
    #[serde(default)]
    previous: bool,
    #[serde(default)]
    inclusive: bool,
}

#[derive(Serialize)]
pub struct Page {
    pub entries: Vec<Entry>,
    previous: bool,
    next: bool,
    skipped: usize,
}

struct Candidate {
    name: Vec<u16>,
    directory: bool,
    size: u64,
    reverse: bool,
}

impl Ord for Candidate {
    fn cmp(&self, other: &Self) -> Ordering {
        let order = other.directory.cmp(&self.directory).then_with(|| {
            // Windows user locale, base sensitivity. Raw UTF-16 breaks collation ties
            // so that equal timestamps or case variants cannot skip a page boundary.
            let cmp = unsafe {
                CompareStringEx(
                    ptr::null(),
                    NORM_IGNORECASE | NORM_IGNORENONSPACE | SORT_STRINGSORT,
                    self.name.as_ptr(),
                    self.name.len() as i32,
                    other.name.as_ptr(),
                    other.name.len() as i32,
                    ptr::null(),
                    ptr::null(),
                    0,
                )
            };
            match cmp {
                1 => Ordering::Less,
                3 => Ordering::Greater,
                _ => self.name.cmp(&other.name),
            }
        });
        if self.reverse {
            order.reverse()
        } else {
            order
        }
    }
}
impl PartialOrd for Candidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl PartialEq for Candidate {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Candidate {}

fn collect(
    query: Query,
    entries: impl Iterator<Item = std::io::Result<(String, bool, u64)>>,
) -> Result<Page, String> {
    let reverse = query.previous;
    let boundary = match query.boundary {
        Some((directory, name)) if !name.is_empty() && name.len() <= 1024 => Some(Candidate {
            name: name.encode_utf16().collect(),
            directory,
            size: 0,
            reverse,
        }),
        Some(_) => return Err("invalid_file_cursor".into()),
        None => None,
    };
    let mut heap = BinaryHeap::with_capacity(PAGE);
    let mut before = false;
    let mut more = false;
    let mut skipped = 0;
    for result in entries {
        let Ok((name, directory, size)) = result else {
            skipped += 1;
            continue;
        };
        let row = Candidate {
            name: name.encode_utf16().collect(),
            directory,
            size,
            reverse,
        };
        if boundary
            .as_ref()
            .is_some_and(|b| row < *b || (!query.inclusive && row == *b))
        {
            before = true;
            continue;
        }
        if heap.len() < PAGE {
            heap.push(row);
        } else {
            more = true;
            if &row < heap.peek().unwrap() {
                *heap.peek_mut().unwrap() = row;
            }
        }
    }
    let mut sorted = heap.into_sorted_vec();
    if reverse {
        sorted.reverse();
    }
    let entries = sorted
        .into_iter()
        .map(|row| {
            let name = String::from_utf16_lossy(&row.name);
            Entry {
                path: query.path.join(&name),
                name,
                is_directory: row.directory,
                size: row.size,
            }
        })
        .collect();
    Ok(Page {
        entries,
        previous: if reverse { more } else { before },
        next: if reverse { before } else { more },
        skipped,
    })
}

pub fn page(query: Query) -> Result<Page, String> {
    let entries = fs::read_dir(absolute(&query.path)?)
        .map_err(error)?
        .map(|item| {
            let item = item?;
            let meta = item.metadata()?;
            let name = item
                .file_name()
                .into_string()
                .map_err(|_| std::io::Error::from(ErrorKind::InvalidData))?;
            Ok((
                name,
                meta.is_dir(),
                if meta.is_file() { meta.len() } else { 0 },
            ))
        });
    collect(query, entries)
}

pub fn first(path: PathBuf) -> Result<Page, String> {
    page(Query {
        path,
        boundary: None,
        previous: false,
        inclusive: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_globally_sorted_pages() {
        for n in [20, 200, 1000, 10000, 50000] {
            let start = std::time::Instant::now();
            let load = |boundary, previous, inclusive| {
                let names = (0..n)
                    .rev()
                    .map(|i| Ok((format!("Файл-{i:05}.txt"), i % 5 == 0, 1)));
                collect(
                    Query {
                        path: "C:\\test".into(),
                        boundary,
                        previous,
                        inclusive,
                    },
                    names.chain([Err(std::io::Error::from(ErrorKind::PermissionDenied))]),
                )
                .unwrap()
            };
            let first = load(None, false, false);
            let elapsed = start.elapsed();
            let bytes = serde_json::to_vec(&first).unwrap().len();
            println!("DIRECTORY {n} elapsed={elapsed:?} bytes={bytes}");
            assert_eq!(first.entries.len(), n.min(PAGE));
            assert_eq!(first.skipped, 1);
            assert_eq!(first.next, n > PAGE);
            assert_eq!(first.entries[0].name, "Файл-00000.txt");
            if n > PAGE {
                let key = |e: &Entry| Some((e.is_directory, e.name.clone()));
                let second = load(key(first.entries.last().unwrap()), false, false);
                let back = load(key(&second.entries[0]), true, false);
                assert_eq!(
                    serde_json::to_value(first).unwrap(),
                    serde_json::to_value(back).unwrap()
                );
                let last = load(Some((false, format!("Файл-{:05}.txt", n - 1))), false, true);
                assert_eq!(last.entries.len(), 1);
                assert!(last.previous && !last.next);
            }
        }
    }
}
