use super::{
    checked_roots, configured_roots, ignored_name, in_root, normalize, open_path,
    reparse, transliterate, Budget, ToolResult, MAX_HITS, MAX_ROOTS,
};
use crate::Language;
use rusqlite::{params, Connection, OpenFlags};
use serde_json::Value;
use std::{
    borrow::Cow, env, fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const SCAN_ENTRIES: usize = 24_000;
const MAX_DEPTH: usize = 24;
const TRANSLIT: u8 = 150;
const TYPO: u8 = 110;

#[derive(Debug)]
struct Hit {
    path: PathBuf,
    rank: u8,
}

#[derive(Default, Debug)]
struct Scan {
    entries: usize,
    directories: usize,
    max_stack: usize,
    complete: bool,
}

// Names are data, never shell commands or paths to open. Only a final extension
// wildcard is accepted; relative directory components constrain matching.
pub(super) fn valid_query(query: &str, folder: bool) -> bool {
    if query.is_empty() || query.len() > 320 || !query.chars().any(char::is_alphanumeric) {
        return false;
    }
    let parts: Vec<_> = query.split(['\\', '/']).collect();
    if parts.len() > 12 {
        return false;
    }
    parts.iter().enumerate().all(|(i, part)| {
        if i + 1 == parts.len() && !folder && part.strip_prefix("*.").is_some_and(extension_token) {
            return true;
        }
        *part != "." && *part != ".." && crate::windows_name::valid_component(part)
    })
}

fn extension_token(s: &str) -> bool {
    !s.is_empty() && s.chars().count()<=16 && s.chars().all(char::is_alphanumeric)
}
fn extension_matches(raw:&str,wanted:&str)->bool {
    if raw.is_ascii()&&wanted.is_ascii(){raw.eq_ignore_ascii_case(wanted)}
    else{normalize(raw)==wanted}
}
fn component_fold(text:&str)->String {
    // Preserve punctuation and spacing for *exact* basename/path checks. The
    // broader normalize() is deliberately only a lower-ranked equivalence.
    let mut out=String::new();
    for c in super::compatibility_text(text).to_lowercase().chars(){
        match c {'ё'=>out.push('е'),'ς'=>out.push('σ'),'ß'=>out.push_str("ss"),_=>out.push(c)}
    }
    out
}

fn words(text: &str) -> impl Iterator<Item=&str> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty())
}

fn fast_normalize(text:&str)->Cow<'_,str> {
    // The usual ASCII leaf name has no separators that need normalization.
    // Avoid allocating two strings per entry on that hot path.
    if text.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'.'|b'_'|b'-')) {
        return if text.bytes().any(|b|b.is_ascii_uppercase()) {Cow::Owned(text.to_ascii_lowercase())} else {Cow::Borrowed(text)};
    }
    Cow::Owned(normalize(text))
}

fn contains_cyrillic(s: &str) -> bool {
    s.chars().any(|c| ('а'..='я').contains(&c))
}

struct Matcher {
    base: String,
    exact_base: String,
    terms: Vec<String>,
    ext: Option<String>,
    parents: Vec<String>,
    latin: String,
    cyrillic: bool,
    latin_enabled: bool,
    path_terms: bool,
    folder: bool,
    literal_dot_name: Option<String>,
}

impl Matcher {
    fn new(raw: &str, folder: bool) -> Option<Self> {
        if !valid_query(raw, folder) {
            return None;
        }
        let mut parts: Vec<_> = raw.split(['\\', '/']).collect();
        let name = parts.pop()?;
        let (stem, ext) = if folder {
            (name, None)
        } else if let Some(ext) = name.strip_prefix("*.").or_else(|| name.strip_prefix('.')).filter(|ext| extension_token(ext)) {
            ("", Some(normalize(ext)))
        } else if let Some((stem, ext)) = name.rsplit_once('.').filter(|(stem, ext)| !stem.is_empty() && extension_token(ext)) {
            (stem, Some(normalize(ext)))
        } else {
            (name, None)
        };
        let base = normalize(stem);
        let terms = words(&base).map(str::to_owned).collect();
        let parents = parts.into_iter().map(component_fold).collect();
        let cyrillic = contains_cyrillic(&base);
        let latin = transliterate(&base);
        let literal_dot_name=(!folder && name.starts_with('.') && stem.is_empty()).then(||normalize(name));
        let exact_base=component_fold(stem);
        let latin_enabled=base.chars().count()>=4;
        // A hyphenated/underscored name is not an implicit request to scan
        // every ancestor for its pieces; space-separated terms are.
        let path_terms=stem.chars().any(char::is_whitespace);
        Some(Self {base, exact_base, terms, ext, parents, latin, cyrillic, latin_enabled, path_terms, folder, literal_dot_name})
    }

    fn legacy_term(&self) -> String {
        if let Some(ext) = &self.ext {
            if self.base.is_empty() { return String::new(); }
            format!("{}.{}", self.base, ext)
        } else {
            self.base.clone()
        }
    }

    fn parents_match(&self, path: &Path) -> bool {
        if self.parents.is_empty() { return true; }
        let Some(parent) = path.parent() else { return false };
        let mut actual = parent.components().rev();
        self.parents.iter().rev().all(|wanted| {
            actual.next().and_then(|part| part.as_os_str().to_str())
                .is_some_and(|part| component_fold(part) == *wanted)
        })
    }

    fn score(&self, path: &Path, floor: u8) -> u8 {
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else { return 0; };
        let ext = if self.folder { None } else { path.extension().and_then(|s| s.to_str()) };
        if self.literal_dot_name.as_ref().is_some_and(|wanted| normalize(name)==*wanted)
            && self.parents_match(path) {return 250;}
        if let Some(expected) = &self.ext {
            if !ext.is_some_and(|e| extension_matches(e,expected)) { return 0; }
        }
        if !self.parents_match(path) { return 0; }
        if self.base.is_empty() {
            return if self.ext.is_some() { 220 } else { 0 };
        }

        // Derive the stem from the actual filesystem name; normalize it only
        // once. Extension matches are checked before expensive Unicode/fuzzy work.
        let stem = if self.folder { name } else {
            path.file_stem().and_then(|s| s.to_str()).unwrap_or(name)
        };
        let candidate = fast_normalize(stem);
        let candidate=candidate.as_ref();
        if candidate == self.base {
            let exact=component_fold(stem)==self.exact_base;
            let base=if self.folder || self.ext.is_some() || ext.is_none() {250}else{240};
            return if exact{base}else{base-4};
        }
        if candidate.starts_with(&self.base) { return 216; }
        if !self.terms.is_empty() && self.terms.len() > 1
            && self.terms.iter().all(|t| words(candidate).any(|w| w == t.as_str())) {
            return 208;
        }
        if candidate.contains(&self.base) { return 196; }

        // A multi-word query may put a directory term before/after the filename.
        // Require at least one real basename token and all terms; a directory
        // alone must not match every file under it.
        if self.path_terms && self.terms.len() > 1 && self.parents.is_empty()
            && self.terms.iter().any(|t| t.chars().count() >= 3 && words(candidate).any(|w| w == t.as_str())) {
            if let Some(parent) = path.parent().and_then(Path::to_str) {
                let parent = normalize(parent);
                if self.terms.iter().all(|t| words(candidate).chain(words(&parent)).any(|w| w == t.as_str())) {
                    return 185;
                }
            }
        }

        // Plain "pdf" also finds exactly that extension, below basename/stem matches.
        if self.ext.is_none() && self.parents.is_empty() && ext.is_some_and(|e| extension_matches(e,&self.base)) {
            return 178;
        }
        if floor > TRANSLIT { return 0; }
        if self.latin_enabled && (self.cyrillic || !candidate.is_ascii() && contains_cyrillic(candidate)) {
            let latin = transliterate(candidate);
            if latin == self.latin { return TRANSLIT; }
            if latin.starts_with(&self.latin) { return TRANSLIT - 8; }
            if latin.contains(&self.latin) { return TRANSLIT - 16; }
        }
        if floor > TYPO { return 0; }

        // A single edit (including adjacent transposition), >=4 characters.
        // Restrict to basename tokens; match every requested token, never
        // arbitrary nearby paths. No retained corpus or content reads.
        if self.terms.len() == 1 && near_word(&self.base, candidate) { return TYPO; }
        if !self.terms.is_empty() && self.terms.len() <= 6 {
            let mut used_typo = false;
            for term in &self.terms {
                if words(candidate).any(|w| w == term.as_str()) { continue; }
                if !used_typo && words(candidate).any(|w| near_word(term, w)) {
                    used_typo = true;
                } else { return 0; }
            }
            if used_typo { return TYPO; }
        }
        0
    }
}

fn near_seq<T:Eq>(a:&[T],b:&[T])->bool {
    let an=a.len(); let bn=b.len();
    if !(4..=64).contains(&an) || !(3..=65).contains(&bn) || an.abs_diff(bn)>1 || a==b {return false;}
    let first=a.iter().zip(b).position(|(a,b)|a!=b).unwrap_or(an.min(bn));
    if an==bn {
        a[first+1..]==b[first+1..] ||
            (first+1<an && a[first]==b[first+1] && a[first+1]==b[first] && a[first+2..]==b[first+2..])
    } else if an>bn {a[first+1..]==b[first..]}
    else {a[first..]==b[first+1..]}
}

fn near_word(a:&str,b:&str)->bool {
    // ASCII candidates need no token allocations; Unicode paths use bounded
    // scalar comparisons (the compatibility/case normalization already ran).
    if a.is_ascii()&&b.is_ascii(){return near_seq(a.as_bytes(),b.as_bytes());}
    let an=a.chars().count();let bn=b.chars().count();
    if !(4..=64).contains(&an)||an.abs_diff(bn)>1{return false;}
    near_seq(&a.chars().collect::<Vec<_>>(),&b.chars().collect::<Vec<_>>())
}

pub(super) fn search(
    profile: &Path,
    config: &Value,
    workspace: Option<&Path>,
    query: &str,
    folder: bool,
    budget: &Budget,
) -> ToolResult {
    let language = Language::from_config(config);
    let Some(matcher) = Matcher::new(query, folder) else {
        return ToolResult::needs_input("invalid_name", language.pick("Уточните имя, расширение или относительный путь.","Specify a name, extension, or relative path.").into());
    };
    let configured=workspace.is_some() || configured_roots(config,"file_roots").is_some();
    let roots = match workspace {
        Some(path) => vec![path.to_path_buf()],
        None => configured_roots(config, "file_roots").unwrap_or_else(default_roots),
    };
    let requested_roots=roots.len();
    let roots = checked_roots(roots);
    let omitted_explicit_root=configured && requested_roots>roots.len();
    if roots.is_empty() {
        return ToolResult::needs_input(
            "no_search_root",
            language.pick("Выберите доступную локальную папку для поиска.","Choose an accessible local folder to search.").into(),
        );
    }

    let start = Instant::now();
    let mut hits = Vec::new();
    let term = matcher.legacy_term();
    for path in indexed_paths(
        &profile.join("file_index.db"), &term, &transliterate(&term), folder, budget,
    ) {
        if budget.elapsed() { break; }
        if allowed_path(&path, &roots) && verified(&path, folder) {
            add(&mut hits, &path, &matcher);
        }
    }
    let mut stats = scan(&roots, budget, &matcher, &mut hits);
    stats.complete &= !omitted_explicit_root;
    // Inspect the opened object again. Index rows and directory walk entries
    // can go stale. If one disappeared, do not claim a definitive no-match.
    let before = hits.len();
    hits.retain(|hit| verified(&hit.path, folder));
    if before != hits.len() { stats.complete = false; }
    crate::perf::mark("file_search_entries", 0, Some(stats.entries));
    crate::perf::mark("file_search_directories", 0, Some(stats.directories));
    crate::perf::mark("file_search_elapsed_us", 0, Some(start.elapsed().as_micros().min(usize::MAX as u128) as usize));
    if budget.stop.load(std::sync::atomic::Ordering::Acquire) {
        return ToolResult::error("cancelled", language.pick("Поиск отменён.","Search cancelled."));
    }

    let kind=if folder { language.pick("Папка","Folder") } else { language.pick("Файл","File") };
    let ru=!language.is_en();
    let incomplete=if stats.complete { "" } else { language.pick("\nПросмотр не полный: достигнут лимит или часть папок недоступна.","\nSearch incomplete: limit reached or some directories were inaccessible.") };
    match hits.as_slice() {
        [] if stats.complete => ToolResult::error("not_found", if ru {format!("{kind} «{query}» не найден в выбранных папках.")} else {format!("{kind} \"{query}\" was not found in the selected folders.")}),
        [] => ToolResult::partial("search_limit", if ru {format!("В просмотренной части папок совпадений для «{query}» нет. Уточните папку или имя.{incomplete}")} else {format!("No match for \"{query}\" in the scanned part. Narrow the folder or name.{incomplete}")}),
        [_, ..] if matcher.base.is_empty() && matcher.literal_dot_name.is_none() => {
            let paths=hits.iter().map(|h|h.path.display().to_string()).collect::<Vec<_>>().join("\n");
            let label=language.pick("Файлы с указанным расширением (до пяти результатов):","Files with the specified extension (up to five results):");
            let text=format!("{label}\n{paths}{incomplete}");
            if stats.complete {ToolResult::ok(text)} else {ToolResult::partial("search_limit",text)}
        }
        [best, next, ..] if best.rank == next.rank => {
            let candidates=hits.iter().take_while(|hit| hit.rank==best.rank).map(|h|h.path.display().to_string()).collect::<Vec<_>>().join("\n");
            let label=if ru {format!("Для «{query}» есть несколько совпадений. Уточните путь.")} else {format!("Several matches for \"{query}\". Specify a path.")};
            ToolResult::needs_input("ambiguous_resource",format!("{label}\n{candidates}{incomplete}"))
        }
        [best,..] => {
            let similar=best.rank<=TRANSLIT;
            let lead=if similar {language.pick("Похожее имя","Similar name")} else {language.pick("Найдено по имени","Found by name")};
            let text=format!("{lead}: {}{incomplete}",best.path.display());
            if stats.complete {
                ToolResult::resource(text,best.path.display().to_string())
            } else {
                ToolResult::partial("search_limit", text)
            }
        }
    }
}

fn verified(path: &Path, folder: bool) -> bool {
    open_path(path).and_then(|file| file.metadata().ok())
        .is_some_and(|meta| if folder {meta.is_dir()} else {meta.is_file()})
}

fn add(hits: &mut Vec<Hit>, path: &Path, matcher: &Matcher) {
    if path.as_os_str().len() > 1024 { return; }
    let floor=if hits.len()==MAX_HITS {hits.last().map_or(0,|h|h.rank)} else {0};
    let score=matcher.score(path,floor);
    if score==0 || score<floor || hits.iter().any(|hit| hit.path.to_str().zip(path.to_str())
        .is_some_and(|(a,b)| super::local_path::same_path(a,b))) {return;}
    hits.push(Hit{path:path.to_path_buf(),rank:score});
    hits.sort_unstable_by(|a,b| b.rank.cmp(&a.rank).then_with(|| a.path.cmp(&b.path)));
    hits.truncate(MAX_HITS);
}

fn allowed_path(path: &Path, roots: &[PathBuf]) -> bool {
    roots.iter().any(|root| in_root(path,root) &&
        path.components().skip(root.components().count()).all(|part|
            part.as_os_str().to_str().is_some_and(|part| !ignored_name(part))))
}

// Depth-first traversal holds only a bounded stack of directory streams and
// pinned handles. Ancestors stay pinned (no delete/rename sharing); each child
// handle is independently checked for reparse points and its exact final path.
// This removes the old 512-directory queue that silently skipped wide branches.
#[cfg(windows)]
fn scan(roots: &[PathBuf], budget: &Budget, matcher: &Matcher, hits: &mut Vec<Hit>) -> Scan {
    struct Frame {
        entries: fs::ReadDir,
        _pin: Option<fs::File>,
        depth: usize,
    }
    struct Walk {
        root: PathBuf,
        _pins: Vec<fs::File>,
        stack: Vec<Frame>,
    }
    let mut stats=Scan{complete:true,..Scan::default()};
    let mut walks=std::collections::VecDeque::new();
    let mut searchable=Vec::new();
    for root in roots {
        if budget.elapsed() {stats.complete=false;break;}
        // Root may be a volume root, in which case pin_directory_tree is empty.
        let Ok(mut pins)=super::local_path::pin_directory_tree(root) else {stats.complete=false;continue;};
        if pins.is_empty() {
            let Ok(root_pin)=super::local_path::pin_directory(root) else {stats.complete=false;continue;};
            pins.push(root_pin);
        }
        let Ok(entries)=fs::read_dir(root) else {stats.complete=false;continue;};
        walks.push_back(Walk{root:root.clone(),_pins:pins,stack:vec![Frame{entries,_pin:None,depth:0}]});
        searchable.push(root.clone());
        stats.directories+=1;
        stats.max_stack=stats.max_stack.max(1);
    }
    // Give each accessible root a bounded slice before continuing a deep
    // branch, so one large launch/project directory cannot monopolize all
    // computer-search time. No unbounded queue of directory paths.
    while let Some(mut walk)=walks.pop_front() {
        let mut slice=0;
        while !walk.stack.is_empty() && slice<128 {
            if budget.elapsed() || stats.entries>=SCAN_ENTRIES {stats.complete=false;return stats;}
            let next=walk.stack.last_mut().unwrap().entries.next();
            let Some(entry)=next else {walk.stack.pop();continue;};
            stats.entries+=1; slice+=1;
            let Ok(entry)=entry else {stats.complete=false;continue;};
            // Windows read_dir yields cached directory-entry metadata. No file
            // contents are read, and a reparse entry is never opened/traversed.
            let Ok(meta)=entry.metadata() else {stats.complete=false;continue;};
            if reparse(&meta) {continue;}
            let name=entry.file_name();
            if meta.is_dir() && name.to_str().is_some_and(ignored_name) {continue;}
            if meta.is_file() && !matcher.folder {
                // For explicit extension queries the large majority can fail
                // without constructing the full PathBuf or normalizing names.
                if let Some(ext)=&matcher.ext {
                    if matcher.literal_dot_name.is_none() &&
                        !Path::new(&name).extension().and_then(|e|e.to_str()).is_some_and(|e|extension_matches(e,ext)) {
                        continue;
                    }
                }
            }
            let path=entry.path();
            if (matcher.folder && meta.is_dir()) || (!matcher.folder && meta.is_file()) {
                add(hits,&path,matcher);
            }
            if !meta.is_dir() {continue;}
            // A separately pinned descendant root has its own walk. Never visit
            // the same subtree twice through overlapping default/configured roots.
            if searchable.iter().any(|other| other!=&walk.root && in_root(other,&walk.root)
                && in_root(&path,other)) {continue;}
            let depth=walk.stack.last().unwrap().depth;
            if depth>=MAX_DEPTH {stats.complete=false;continue;}
            let Ok(pin)=pin_child(&path) else {stats.complete=false;continue;};
            let Ok(entries)=fs::read_dir(&path) else {stats.complete=false;continue;};
            walk.stack.push(Frame{entries,_pin:Some(pin),depth:depth+1});
            stats.directories+=1;
            stats.max_stack=stats.max_stack.max(walk.stack.len());
        }
        if !walk.stack.is_empty(){walks.push_back(walk);}
    }
    stats
}

#[cfg(not(windows))]
fn scan(_: &[PathBuf], _: &Budget, _: &Matcher, _: &mut Vec<Hit>) -> Scan {
    Scan::default()
}

// Caller retains root ancestor pins and every parent frame. Unlike open_local,
// this does not repeat a metadata walk of all already-pinned ancestors.
#[cfg(windows)]
fn pin_child(path: &Path) -> std::io::Result<fs::File> {
    use std::{io,os::windows::{fs::{MetadataExt,OpenOptionsExt},io::AsRawHandle}};
    use windows_sys::Win32::Storage::FileSystem::{
        GetFinalPathNameByHandleW, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    let denied=||io::Error::from(io::ErrorKind::PermissionDenied);
    let raw=path.to_str().and_then(super::local_path::local_path).ok_or_else(denied)?;
    let handle=fs::OpenOptions::new().access_mode(FILE_LIST_DIRECTORY)
        .share_mode(FILE_SHARE_READ|FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS|FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&raw)?;
    let meta=handle.metadata()?;
    if !meta.is_dir() || meta.file_attributes()&FILE_ATTRIBUTE_REPARSE_POINT!=0 {
        return Err(denied());
    }
    let mut actual=[0u16;1032];
    let count=unsafe{GetFinalPathNameByHandleW(handle.as_raw_handle(),actual.as_mut_ptr(),actual.len() as u32,0)} as usize;
    if count==0 || count>=actual.len() {return Err(denied());}
    let actual=String::from_utf16(&actual[..count]).map_err(|_|denied())?;
    if !super::local_path::same_path(actual.strip_prefix(r"\\?\").unwrap_or(&actual),&raw) {
        return Err(denied());
    }
    Ok(handle)
}

fn indexed_paths(
    database: &Path, query: &str, latin: &str, folder: bool, budget: &Budget,
) -> Vec<PathBuf> {
    if query.is_empty() || !database.is_file() {return Vec::new();}
    let Ok(mut db)=Connection::open_with_flags(database,OpenFlags::SQLITE_OPEN_READ_ONLY) else {return Vec::new();};
    let _=db.busy_timeout(Duration::from_millis(100));
    let deadline=budget.end.min(Instant::now()+Duration::from_millis(180));
    let stop=budget.stop.clone();
    if db.progress_handler(2000,Some(move||Instant::now()>=deadline || stop.load(std::sync::atomic::Ordering::Relaxed))).is_err() {return Vec::new();}
    let mut found=Vec::new();
    for term in [query,latin] {
        if term.is_empty() || Instant::now()>=deadline {break;}
        let upper=format!("{term}\u{ffff}");
        // Read exact rows first; a long list of prefixes must not displace
        // an exact legacy index hit. Live traversal is still authoritative.
        for sql in [
            "SELECT path FROM paths WHERE is_dir=?1 AND (name_norm=?2 OR stem_norm=?2) LIMIT 40",
            "SELECT path FROM paths WHERE is_dir=?1 AND name_norm>=?2 AND name_norm<?3 UNION SELECT path FROM paths WHERE is_dir=?1 AND stem_norm>=?2 AND stem_norm<?3 LIMIT 80"
        ] {
            if Instant::now()>=deadline {break;}
            let Ok(mut stmt)=db.prepare_cached(sql) else {break;};
            let mut rows=if stmt.parameter_count()==2 {stmt.query(params![folder,term])} else {stmt.query(params![folder,term,upper])};
            if let Ok(ref mut rows)=rows {
                while let Ok(Some(row))=rows.next() {
                    if let Ok(path)=row.get::<_,String>(0) {if path.len()<=1024 {found.push(path.into());}}
                }
            }
        }
        if term==latin {break;}
    }
    found
}

fn default_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = env::var_os("USERPROFILE").map(PathBuf::from) {
        roots.extend(["Desktop", "Documents", "Downloads", "OneDrive"].map(|name| home.join(name)));
        roots.push(home);
    }
    if let Ok(cwd) = env::current_dir() {
        roots.insert(0, cwd);
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::{
            Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives},
            System::WindowsProgramming::DRIVE_FIXED,
        };
        let system = env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        let mask = unsafe { GetLogicalDrives() };
        for index in 0..26 {
            let letter = b'A' + index;
            if mask & (1 << index) == 0
                || system
                    .as_bytes()
                    .first()
                    .is_some_and(|system| system.eq_ignore_ascii_case(&letter))
            {
                continue;
            }
            let root = [letter as u16, b':' as u16, b'\\' as u16, 0];
            if unsafe { GetDriveTypeW(root.as_ptr()) } == DRIVE_FIXED {
                roots.push(PathBuf::from(format!("{}:\\", char::from(letter))));
            }
        }
    }
    roots.truncate(MAX_ROOTS);
    roots
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::{
        fs,
        sync::{atomic::AtomicBool, Arc},
    };

    #[test]
    fn ambiguous_scopes_and_stale_index_rows_are_resolved_without_guessing() {
        let profile = tempfile::tempdir().unwrap();
        let root = profile.path().join("workspace");
        let first = root.join("первый");
        let second = root.join("второй");
        fs::create_dir_all(&first).unwrap();
        fs::create_dir_all(&second).unwrap();
        let missing = root.join("deleted").join("Отчёт.txt");
        let db_path = profile.path().join("file_index.db");
        let db = Connection::open(db_path).unwrap();
        db.execute_batch(
            "CREATE TABLE paths(path TEXT, name_norm TEXT, stem_norm TEXT, is_dir INTEGER)",
        )
        .unwrap();
        db.execute(
            "INSERT INTO paths VALUES (?, 'отчет.txt', 'отчет', 0)",
            [missing.to_str().unwrap()],
        )
        .unwrap();
        let budget = || Budget::new(Arc::new(AtomicBool::new(false)));
        let search = |query| {
            search(
                profile.path(),
                &Value::Null,
                Some(&root),
                query,
                false,
                &budget(),
            )
        };
        assert_eq!(search("отчёт.txt").error_code, Some("not_found"));
        let file = first.join("Отчёт.txt");
        fs::write(&file, "fixture").unwrap();
        fs::write(profile.path().join("Отчёт.txt"), "outside workspace").unwrap();
        assert!(search("otchet").message.contains(file.to_str().unwrap()));
        fs::write(second.join("Отчёт.txt"), "duplicate").unwrap();
        let ambiguous = search("отчет.txt");
        assert_eq!(ambiguous.outcome, "needs_input");
        assert_eq!(ambiguous.message.matches("Отчёт.txt").count(), 2);
    }


    fn budget() -> Budget { Budget::new(Arc::new(AtomicBool::new(false))) }

    #[test]
    fn ranking_extension_path_unicode_and_typo() {
        let q=|v:&str| Matcher::new(v,false).unwrap();
        let correct=Path::new(r"D:\workspace\Finance\2026\budget-final.xlsx");
        let collide=Path::new(r"D:\workspace\Other\2026\budget-final.xlsx");
        let backup=Path::new(r"D:\workspace\Finance\2026\budget-final.xlsx.bak");
        let typo=Path::new(r"D:\workspace\Finance\2026\budegt-final.xlsx");
        assert!(q("BUDGET-FINAL.XLSX").score(correct,0)>q("budget-final.xlsx").score(typo,0));
        assert_eq!(q("budget-final.xlsx").score(backup,0),0);
        let path=q(r"finance\2026\budget-final.xlsx");
        assert_eq!(path.score(correct,0),250);
        assert_eq!(path.score(collide,0),0);
        let terms=q("2026 finance budget");
        assert!(terms.score(correct,0)>0);
        assert_eq!(terms.score(collide,0),0);
        // Hyphens belong to leaf names; whitespace opts into path-word search.
        assert_eq!(q("2026-finance-budget").score(correct,0),0);
        assert!(q("budegt-final.xlsx").score(correct,0)>0);
        assert_eq!(q("zzzzz-final.xlsx").score(correct,0),0);
        assert!(q("*.xlsx").score(correct,0)>0);
        assert_eq!(q("*.xlsx").score(backup,0),0);
        assert_eq!(q("PDF").score(Path::new(r"D:\workspace\sample.pdf"),0),178);
        assert!(q("A+B.txt").score(Path::new(r"D:\workspace\A+B.txt"),0)>q("A+B.txt").score(Path::new(r"D:\workspace\A B.txt"),0));
        assert_eq!(q("Документ.ТЕСТ").score(Path::new(r"D:\workspace\документ.тест"),0),250);
        assert_eq!(q(r"A+B\file.txt").score(Path::new(r"D:\workspace\A B\file.txt"),0),0);
        assert_eq!(q(".gitignore").score(Path::new(r"D:\workspace\.gitignore"),0),250);
        let ru=Path::new(r"D:\workspace\Отчёт-май.txt");
        assert_eq!(q("отчет-МАЙ.TXT").score(ru,0),250);
        assert_eq!(q("otchet-mai.txt").score(ru,0),TRANSLIT);
        assert_eq!(q("отчт-май.txt").score(ru,0),TYPO);
        assert_eq!(q("Café.txt").score(Path::new("D:\\workspace\\Cafe\u{301}.txt"),0),250);
        assert_eq!(Matcher::new("чЕРНОВИКИ",true).unwrap().score(Path::new(r"D:\workspace\Черновики"),0),250);
        assert!(!valid_query(r"D:\workspace\file.txt",false));
        assert!(!valid_query(r"..\secret.txt",false));
        assert!(!valid_query(r"\\server\share\file.txt",false));
        assert!(!valid_query("*report*",false));
        assert!(near_word("budget","budegt"));
        assert!(near_word("отчёт","отчт"));
        assert!(!near_word("abc","acb"));
    }

    #[test]
    fn configured_scope_wide_tree_partial_and_cancellation() {
        let profile=tempfile::tempdir().unwrap();
        let root=profile.path().join("workspace");
        let outside=profile.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join(".git").join("secret.txt"),"hidden").unwrap();
        fs::write(outside.join("not-visible.txt"),"outside").unwrap();
        // The previous breadth queue skipped directories after its first 512.
        for n in 0..530 {fs::create_dir_all(root.join(format!("dir{n:04}"))).unwrap();}
        let deep=root.join("dir0529").join("nested");
        fs::create_dir_all(&deep).unwrap();
        let hit=deep.join("target-unique.xlsx");
        fs::write(&hit,"synthetic").unwrap();
        let conf=serde_json::json!({"discovery":{"file_roots":[root.to_str().unwrap()]}});
        let get=|q|search(profile.path(),&conf,None,q,false,&budget());
        assert_eq!(get("not-visible.txt").error_code,Some("not_found"));
        assert_eq!(get("secret.txt").error_code,Some("not_found"));
        let target=get("target-unique.xlsx");
        assert_eq!(target.reference.as_deref(),hit.to_str());
        // Selected workspace stays authoritative even if config has another root.
        let nope=search(profile.path(),&conf,Some(&outside),"target-unique.xlsx",false,&budget());
        assert_eq!(nope.error_code,Some("not_found"));
        let cancelled=Budget::new(Arc::new(AtomicBool::new(true)));
        assert_eq!(search(profile.path(),&conf,None,"target-unique.xlsx",false,&cancelled).error_code,Some("cancelled"));
        let incomplete=serde_json::json!({"discovery":{"file_roots":[root.to_str().unwrap(),root.join("missing").to_str().unwrap()]}});
        assert_eq!(search(profile.path(),&incomplete,None,"missing.txt",false,&budget()).outcome,"partial");
    }

    // Before path from the previous production algorithm, including old breadth
    // traversal, two normalizations, rank/translit and bounded sorted top-k.
    fn legacy(roots:&[PathBuf],query:&str,folder:bool)->(Vec<Hit>,usize,bool) {
        let old=normalize(query);
        let latin=transliterate(&old);
        let mut hits=Vec::new();
        let mut count=0;
        let complete=super::super::visit(roots,&budget(),SCAN_ENTRIES,|path,meta|{
            count+=1;
            if (folder && !meta.is_dir())||(!folder && !meta.is_file()){return;}
            let Some(name)=path.file_name().and_then(|n|n.to_str()) else{return;};
            let stem=if folder{name}else{path.file_stem().and_then(|n|n.to_str()).unwrap_or(name)};
            let score=super::super::rank(&old,&latin,&normalize(name),&normalize(stem));
            if score==0||path.as_os_str().len()>1024||hits.last().is_some_and(|h:&Hit|hits.len()==MAX_HITS&&score<h.rank)
                ||hits.iter().any(|h|h.path.to_str().zip(path.to_str()).is_some_and(|(a,b)|super::super::local_path::same_path(a,b))){return;}
            hits.push(Hit{path:path.to_path_buf(),rank:score});
            hits.sort_unstable_by(|a,b|b.rank.cmp(&a.rank).then_with(||a.path.cmp(&b.path)));
            hits.truncate(MAX_HITS);
        });
        (hits,count,complete)
    }

    fn rss_kib()->(usize,usize) {
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        #[repr(C)]
        struct Counter {
            cb:u32, faults:u32, peak_ws:usize, ws:usize,
            peak_paged:usize,paged:usize,peak_nonpaged:usize,nonpaged:usize,
            pagefile:usize,peak_pagefile:usize,private:usize,
        }
        #[link(name="kernel32")]
        extern "system" {fn K32GetProcessMemoryInfo(process:windows_sys::Win32::Foundation::HANDLE,counters:*mut Counter,size:u32)->i32;}
        let mut c:Counter=unsafe{std::mem::zeroed()};
        c.cb=std::mem::size_of::<Counter>() as u32;
        let size=c.cb;
        let _ok=unsafe{K32GetProcessMemoryInfo(GetCurrentProcess(),&mut c,size)};
        (c.ws/1024,c.peak_ws/1024)
    }

    #[test]
    #[ignore="10k+ file synthetic CPU/IO benchmark; run explicitly"]
    fn benchmark_file_search_before_after() {
        use std::{hint::black_box,time::{Duration,Instant}};
        let dir=tempfile::tempdir().unwrap();
        let root=dir.path().join("synthetic");
        fs::create_dir(&root).unwrap();
        for n in 0..120 {
            let folder=root.join(format!("area{:02}",n/12)).join("records").join(format!("segment{n:03}"));
            fs::create_dir_all(&folder).unwrap();
            for i in 0..100 {fs::write(folder.join(format!("fixture-{n:03}-{i:03}.txt")),b"").unwrap();}
        }
        let finance=root.join("Finance").join("2026");
        let other=root.join("Other"); let ru=root.join("Документы");
        for folder in [&finance,&other,&ru]{fs::create_dir_all(folder).unwrap();}
        let budget_file=finance.join("budget-final.xlsx");
        let duplicate=other.join("budget-final.xlsx");
        let report=ru.join("Отчёт-май.txt");
        let pdf=finance.join("overview.pdf");
        for path in [&budget_file,&duplicate,&report,&pdf,&finance.join("budget-final.xlsx.bak"),&finance.join("budegt-final.xlsx")] {
            fs::write(path,b"").unwrap();
        }
        let roots=checked_roots(vec![root]);
        let cases=[
            ("budget-final.xlsx",vec![budget_file.as_path(),duplicate.as_path()]),
            ("Finance/2026/budget-final.xlsx",vec![budget_file.as_path()]),
            ("2026 finance budget",vec![budget_file.as_path()]),
            ("budegt-final.xslx",vec![]), // explicit wrong extension must not guess
            ("budge-final.xlsx",vec![budget_file.as_path(),duplicate.as_path()]),
            ("otchet-mai.txt",vec![report.as_path()]),
            ("отчт-май.txt",vec![report.as_path()]),
            ("*.pdf",vec![pdf.as_path()]),
        ];
        let score=|hits:&[Hit],want:&[&Path]| {
            if want.is_empty(){return (usize::from(hits.is_empty()),1,usize::from(hits.is_empty()));}
            let recovered=want.iter().filter(|w|hits.iter().any(|h|h.path==**w)).count();
            let top=usize::from(hits.first().is_some_and(|h|want.iter().any(|w|h.path==*w)));
            (recovered,want.len(),top)
        };
        let mut old_tp=0;let mut new_tp=0;let mut total=0;let mut old_top=0;let mut new_top=0;
        for (query,want) in cases {
            let (before,bn,bc)=legacy(&roots,query,false);
            let mut after=vec![];
            let stats=scan(&roots,&budget(),&Matcher::new(query,false).unwrap(),&mut after);
            let b=score(&before,&want);let a=score(&after,&want);
            old_tp+=b.0;new_tp+=a.0;total+=a.1;old_top+=b.2;new_top+=a.2;
            println!("case={query:?} old_recall={}/{} old_top1={} new_recall={}/{} new_top1={} old_scanned={bn} new_scanned={} old_complete={bc} new_complete={}",b.0,b.1,b.2,a.0,a.1,a.2,stats.entries,stats.complete);
            assert!(stats.complete);
            assert_eq!(a.0,a.1,"missed ground truth: {query}");
            assert_eq!(a.2,1,"incorrect top1: {query}");
        }
        println!("overall old_recall={old_tp}/{total} new_recall={new_tp}/{total} old_top1={old_top}/8 new_top1={new_top}/8");
        let query="budget-final.xlsx";
        let matcher=Matcher::new(query,false).unwrap();
        let run=|cached:bool| {
            let start=Instant::now();
            let (hits,count,complete,stack)=if cached{
                let mut hits=Vec::new();
                let stats=scan(&roots,&budget(),&matcher,&mut hits);
                (hits,stats.entries,stats.complete,stats.max_stack)
            }else{let(hits,n,c)=legacy(&roots,query,false);(hits,n,c,0)};
            let elapsed=start.elapsed();
            black_box(hits);
            let mem=rss_kib();
            (elapsed,count,complete,stack,mem.0,mem.1)
        };
        // Same tree, warm OS filesystem cache, no cache flush or user files.
        for _ in 0..3{run(false);run(true);}
        let mut old:Vec<Duration>=vec![]; let mut new=vec![];
        let mut old_rss=0;let mut new_rss=0;let mut peak=0;let mut old_n=0;let mut new_n=0;let mut stack=0;
        for i in 0..20 {
            for cached in if i%2==0{[false,true]}else{[true,false]} {
                let (t,n,c,s,r,p)=run(cached);
                assert!(c);
                if cached {new.push(t);new_n=n;new_rss=new_rss.max(r);stack=stack.max(s)}
                else {old.push(t);old_n=n;old_rss=old_rss.max(r)}
                peak=peak.max(p);
            }
        }
        old.sort();new.sort();
        println!("file_search old_median_us={} new_median_us={} old_p95_us={} new_p95_us={} old_entries={} new_entries={} max_stack={} old_max_observed_rss_kib={} new_max_observed_rss_kib={} process_lifetime_peak_rss_kib={}",old[10].as_micros(),new[10].as_micros(),old[18].as_micros(),new[18].as_micros(),old_n,new_n,stack,old_rss,new_rss,peak);
        // Also measure a common name without an explicit extension, where
        // directory walking, token/fuzzy matching and ASCII fast path all run.
        let broad_query="fixture-119-099";
        let broad=Matcher::new(broad_query,false).unwrap();
        let extra=|optimized:bool|{
            let start=Instant::now();
            let (hits,count,complete)=if optimized{
                let mut hits=vec![];
                let stats=scan(&roots,&budget(),&broad,&mut hits);
                (hits,stats.entries,stats.complete)
            }else{legacy(&roots,broad_query,false)};
            let elapsed=start.elapsed();
            assert!(complete&&count==new_n);
            assert!(hits.first().is_some_and(|h|h.path.file_name().unwrap()=="fixture-119-099.txt"));
            (elapsed,rss_kib().0)
        };
        for _ in 0..3{extra(false);extra(true);}
        let mut broad_old=vec![]; let mut broad_new=vec![];
        let mut rss_old=0;let mut rss_new=0;
        for i in 0..20 {
            for optimized in if i%2==0{[false,true]}else{[true,false]} {
                let (t,r)=extra(optimized);
                if optimized{broad_new.push(t);rss_new=rss_new.max(r)}
                else{broad_old.push(t);rss_old=rss_old.max(r)}
            }
        }
        broad_old.sort();broad_new.sort();
        println!("file_search_no_extension old_median_us={} new_median_us={} old_p95_us={} new_p95_us={} entries={} old_max_observed_rss_kib={} new_max_observed_rss_kib={}",broad_old[10].as_micros(),broad_new[10].as_micros(),broad_old[18].as_micros(),broad_new[18].as_micros(),new_n,rss_old,rss_new);

        let stop=Arc::new(AtomicBool::new(false));
        let token=stop.clone();
        let ready=std::sync::Barrier::new(2);
        let start=Instant::now();
        std::thread::scope(|s|{
            s.spawn(||{
                ready.wait();
                std::thread::sleep(Duration::from_millis(5));
                token.store(true,std::sync::atomic::Ordering::Release);
            });
            ready.wait();
            let mut hits=vec![];
            let stopped=scan(&roots,&Budget::new(stop),&matcher,&mut hits);
            assert!(!stopped.complete && stopped.entries<new_n);
            println!("cancelled_scan_entries={} total_entries={} elapsed_us={}",stopped.entries,new_n,start.elapsed().as_micros());
        });
    }

}
