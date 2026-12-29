mod applications;
mod files;

pub(crate) use applications::LaunchTarget;
#[cfg(all(windows, not(test), not(feature="web-fixtures")))]
pub(crate) use applications::prewarm as prewarm_apps;

use super::{local_path, ToolResult};
use crate::Profile;
use serde_json::{json, Value};
use std::{
    borrow::Cow,
    collections::VecDeque,
    fs::{self, Metadata},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

const MAX_HITS: usize = 5;
const MAX_ROOTS: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    App,
    File,
    Folder,
    Alias,
    Site,
}

pub(crate) struct Discovery {
    kind: Kind,
    query: String,
}

impl Discovery {
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim_start();
        let text = strip_any(text, &["вера,", "вера ", "vera,", "vera "])
            .unwrap_or(text)
            .trim_start();
        let text = strip_any(text, &["пожалуйста,", "пожалуйста ", "please,", "please "])
            .unwrap_or(text)
            .trim_start();
        let (kind, target) = if let Some(target) = strip_any(
            text,
            &[
                "что означает алиас ",
                "чему соответствует алиас ",
                "разреши алиас ",
                "расшифруй алиас ",
                "какой адрес у алиаса ",
                "resolve alias ", "look up alias ",
            ],
        ) {
            (Kind::Alias, target)
        } else if let Some(target) = strip_any(text, &["какой адрес у сайта ", "адрес сайта ", "site address for ", "website address for "])
        {
            (Kind::Site, target)
        } else {
            let subject = strip_any(
                text,
                &[
                    "проверь, существует ли ",
                    "где находится ",
                    "найди ",
                    "отыщи ",
                    "поищи ",
                    "покажи ",
                    "find ", "locate ", "show ",
                ],
            )?;
            [
                (
                    Kind::App,
                    &["приложение ", "программу ", "app ", "application "][..],
                ),
                (Kind::File, &["файл ", "файлы ", "file ", "files "][..]),
                (
                    Kind::Folder,
                    &["папку ", "папка ", "папки ", "каталог ", "каталоги ", "folder ", "folders ", "directory ", "directories "][..],
                ),
                (Kind::Alias, &["алиас ", "alias "][..]),
                (Kind::Site, &["адрес сайта ", "алиас сайта "][..]),
            ]
            .into_iter()
            .find_map(|(kind, prefixes)| strip_any(subject, prefixes).map(|name| (kind, name)))?
        };
        let target = strip_any(
            target.trim_start(),
            &["по имени ", "под названием ", "по алиасу ", "called ", "named "],
        )
        .unwrap_or(target)
        .trim_start();
        let extension = kind == Kind::File && strip_any(target, &["с расширением ", "расширения ", "with extension ", "extension "]).is_some();
        let target = if extension {
            strip_any(target, &["с расширением ", "расширения ", "with extension ", "extension "]).unwrap_or(target).trim_start()
        } else { target };
        let quoted = target.chars().next().and_then(local_path::end_quote);
        let (mut name,tail) = match quoted {
            Some(end) => {
                let (name,tail)=target[target.chars().next()?.len_utf8()..].split_once(end)?;
                (name.trim(),tail)
            }
            None => {
                let (name,tail)=target.split_once(". ").unwrap_or((target,""));
                (name.trim_end_matches(['.', '?', '!', ' ']),tail)
            }
        };
        // A direct lookup must not swallow a requested subsequent read/edit/run.
        // Leave compound requests to the existing project/tool planner.
        if matches!(kind,Kind::File|Kind::Folder) &&
            (!name_lookup_tail(tail) || quoted.is_none() && compound_name_request(name)) {
            return None;
        }
        // A scope suffix is not part of an unquoted filename. It does NOT
        // change the configured/workspace roots or authorize a wider search.
        if quoted.is_none() && matches!(kind, Kind::File | Kind::Folder) {
            for suffix in [" на компьютере", " по компьютеру", " на пк", " on my computer", " on this computer", " on the computer"] {
                if name.len() > suffix.len() && name.to_lowercase().ends_with(suffix) {
                    let end = name.len() - suffix.len();
                    if name.is_char_boundary(end) {name=name[..end].trim_end();}
                    break;
                }
            }
        }
        let query = if extension {
            let ext=name.trim_start_matches('.');
            if ext.is_empty() || ext.chars().count()>16 || !ext.chars().all(char::is_alphanumeric) {return None;}
            format!("*.{ext}")
        } else {name.to_owned()};
        let valid = if matches!(kind,Kind::File|Kind::Folder) {
            files::valid_query(&query,kind==Kind::Folder)
        } else {
            !query.is_empty() && query.len()<=320 &&
                !query.chars().any(|ch| ch.is_control() || r#"\/:*?"<>|"#.contains(ch)) &&
                query.chars().any(char::is_alphanumeric)
        };
        if !valid {return None;}
        Some(Self {kind,query})
    }

    pub(super) fn resolve_launch(profile:&Path, query:&str, stop:Arc<AtomicBool>, fixture:bool)
        -> Result<LaunchTarget, ToolResult>
    {
        if query.trim().is_empty() || query.len() > 320 ||
            query.chars().any(|ch| ch.is_control() || r#"\/:*?"<>|«»“”"#.contains(ch)) ||
            !query.chars().any(char::is_alphanumeric)
        {
            return Err(ToolResult::error("invalid_application","Некорректное имя приложения."));
        }
        let config=Profile::read_config(profile).map_err(|error|ToolResult::error("profile_read",error))?;
        applications::resolve_launch(profile,&config,query,&Budget::new(stop),fixture)
    }
    pub fn name(&self) -> &'static str {
        match self.kind {
            Kind::App => "search_apps",
            Kind::File | Kind::Folder => "search_local_files",
            Kind::Alias | Kind::Site => "resolve_alias",
        }
    }

    pub fn arguments(&self) -> Value {
        if self.kind == Kind::Folder {
            json!({"query":self.query,"kind":"folder"})
        } else {
            json!({"query":self.query})
        }
    }

    pub fn schema(&self) -> Value {
        let mut properties = json!({"query":{"type":"string","enum":[self.query]}});
        let mut required = vec!["query"];
        if self.kind == Kind::Folder {
            properties["kind"] = json!({"type":"string","enum":["folder"]});
            required.push("kind");
        }
        json!({"type":"function","function":{"name":self.name(),
            "description":"Результат локального поиска по запросу пользователя",
            "parameters":{"type":"object","properties":properties,"required":required,"additionalProperties":false}}})
    }

    pub fn execute(
        self,
        profile: &Path,
        workspace: Option<&Path>,
        stop: Arc<AtomicBool>,
    ) -> ToolResult {
        let config = match Profile::read_config(profile) {
            Ok(config) => config,
            Err(error) => return ToolResult::error("profile_read", error),
        };
        let budget = Budget::new(stop);
        match self.kind {
            Kind::App => applications::search(profile, &config, &self.query, &budget),
            Kind::File | Kind::Folder => files::search(
                profile,
                &config,
                workspace,
                &self.query,
                self.kind == Kind::Folder,
                &budget,
            ),
            Kind::Alias | Kind::Site => {
                resolve_alias(&config, &self.query, self.kind == Kind::Site)
            }
        }
    }
}

fn name_lookup_tail(tail:&str)->bool {
    if tail.trim().is_empty(){return true;}
    // A qualified name can be followed by directions for presenting its
    // location, but not a second action. Quoted new operands never count.
    if tail.chars().any(|c|local_path::end_quote(c).is_some()) || tail.contains(['\\','/']){return false;}
    let words=super::words_outside_quotes(tail);
    words.iter().all(|w| matches!(w.as_str(),
        "и"|"назови"|"укажи"|"покажи"|"напиши"|"выведи"|"сообщи"|"скажи"|"путь"|"пути"|"адрес"|"полный"|"полные"|"точный"|"точные"|"абсолютный"|"абсолютные"|"к"|"файлу"|"файлам"|"папке"|"папкам"|"где"|"находится"|"лежат"|"расположен"|"в"|"на"|"по"|"моем"|"моём"|"компьютере"|"компьютеру"|"пк"|"текущей"|"рабочей"|"каталоге"|"всем"|"всех"|"дискам"|"дисках"|"пожалуйста"|
        "and"|"show"|"state"|"tell"|"give"|"return"|"print"|"me"|"the"|"full"|"absolute"|"exact"|"path"|"paths"|"to"|"file"|"folder"|"where"|"it"|"is"|"located"|"in"|"on"|"my"|"this"|"computer"|"current"|"workspace"|"all"|"drives"|"please"))
}

fn compound_name_request(name:&str)->bool {
    let words=super::words_outside_quotes(name);
    words.windows(2).any(|p|matches!(p[0].as_str(),"и"|"затем"|"потом"|"and"|"then") &&
        matches!(p[1].as_str(),"прочитай"|"прочти"|"открой"|"удали"|"измени"|"отредактируй"|"запусти"|"создай"|"отправь"|"скопируй"|"перемести"|"проанализируй"|"сравни"|"read"|"open"|"delete"|"edit"|"run"|"create"|"send"|"copy"|"move"|"analyze"|"compare"))
}

fn strip_any<'a>(text: &'a str, prefixes: &[&str]) -> Option<&'a str> {
    let folded = text.to_lowercase();
    prefixes.iter().find_map(|prefix| {
        folded
            .starts_with(prefix)
            .then(|| text.get(prefix.len()..))
            .flatten()
    })
}

fn configured<'a>(config: &'a Value, section: &str, name: &str) -> Option<&'a Value> {
    let name = name.trim().to_lowercase();
    config
        .get(section)?
        .as_object()?
        .iter()
        .find_map(|(alias, value)| (alias.trim().to_lowercase() == name).then_some(value))
}

fn resolve_alias(config: &Value, query: &str, site_only: bool) -> ToolResult {
    let site = configured(config, "sites", query)
        .and_then(Value::as_str)
        .or(match query.to_lowercase().as_str() {
            "ютуб" => Some("https://www.youtube.com/"),
            "хабр" => Some("https://habr.com/ru/"),
            "вк" => Some("https://vk.com/"),
            _ => None,
        })
        .and_then(|raw| reqwest::Url::parse(raw.trim()).ok())
        .filter(|url| {
            matches!(url.scheme(), "http" | "https")
                && url.host_str().is_some()
                && url.username().is_empty()
                && url.password().is_none()
                && url.as_str().len() <= 1024
        });
    let app = if site_only {
        None
    } else {
        applications::command_target(configured(config, "commands", query))
    };
    match (site, app) {
        (Some(site), Some(app)) => ToolResult::needs_input(
            "ambiguous_alias",
            format!("«{query}» настроен и для сайта {site}, и для приложения {app}. Уточните тип."),
        ),
        (Some(site), None) => {
            ToolResult::resource(format!("Алиас «{query}» → {site}"), site.to_string())
        }
        (None, Some(app)) => {
            ToolResult::resource(format!("Алиас приложения «{query}» → {app}"), app)
        }
        _ => ToolResult::error("not_found", format!("Алиас «{query}» не найден.")),
    }
}

fn normalize(text: &str) -> String {
    let folded = compatibility_text(text).to_lowercase();
    let mut name = String::new();
    let mut separator = false;
    for ch in folded.chars() {
        if ch.is_alphanumeric() || matches!(ch, '.' | '-' | '_') {
            if separator && !name.is_empty() {
                name.push(' ');
            }
            separator = false;
            match ch {
                'ё' => name.push('е'),
                'ς' => name.push('σ'),
                'ß' => name.push_str("ss"),
                _ => name.push(ch),
            }
        } else {
            separator = true;
        }
    }
    name
}

fn compatibility_text(text: &str) -> Cow<'_, str> {
    #[cfg(windows)]
    if !text.is_ascii() {
        use windows_sys::Win32::Globalization::{NormalizationKC, NormalizeString};
        let input: Vec<_> = text.encode_utf16().collect();
        let count = input.len() as i32;
        let needed = unsafe {
            NormalizeString(
                NormalizationKC,
                input.as_ptr(),
                count,
                std::ptr::null_mut(),
                0,
            )
        };
        if needed > 0 {
            let mut output = vec![0u16; needed as usize];
            let written = unsafe {
                NormalizeString(
                    NormalizationKC,
                    input.as_ptr(),
                    count,
                    output.as_mut_ptr(),
                    needed,
                )
            };
            if written > 0 {
                if let Ok(result) = String::from_utf16(&output[..written as usize]) {
                    return Cow::Owned(result);
                }
            }
        }
    }
    Cow::Borrowed(text)
}

fn transliterate(text: &str) -> String {
    const LATIN: [&str; 32] = [
        "a", "b", "v", "g", "d", "e", "zh", "z", "i", "i", "k", "l", "m", "n", "o", "p", "r", "s",
        "t", "u", "f", "h", "c", "ch", "sh", "sch", "", "y", "", "e", "yu", "ya",
    ];
    let mut result = String::with_capacity(text.len());
    for ch in text.chars() {
        if ('а'..='я').contains(&ch) {
            result.push_str(LATIN[ch as usize - 'а' as usize]);
        } else {
            result.push(ch);
        }
    }
    result
}

fn rank(query: &str, variants: &str, name: &str, stem: &str) -> u8 {
    if query.is_empty() || name.is_empty() {
        return 0;
    }
    if name == query {
        return 100;
    }
    if stem == query {
        return 98;
    }
    if name.starts_with(query) || stem.starts_with(query) {
        return 86;
    }
    if name.contains(query) || stem.contains(query) {
        return 72;
    }
    if variants.is_empty() {
        return 0;
    }
    let latin_name = transliterate(name);
    let latin_stem = transliterate(stem);
    if latin_name == variants || latin_stem == variants {
        96
    } else if latin_name.starts_with(variants) || latin_stem.starts_with(variants) {
        82
    } else if variants.chars().count() > 2 && latin_name.contains(variants) {
        68
    } else {
        0
    }
}

struct Budget {
    stop: Arc<AtomicBool>,
    end: Instant,
}

impl Budget {
    fn new(stop: Arc<AtomicBool>) -> Self {
        Self {
            stop,
            end: Instant::now() + Duration::from_secs(2),
        }
    }

    fn elapsed(&self) -> bool {
        self.stop.load(Ordering::Relaxed) || Instant::now() >= self.end
    }
}

fn configured_roots(config: &Value, name: &str) -> Option<Vec<PathBuf>> {
    let roots = config.get("discovery")?.get(name)?.as_array()?;
    Some(
        roots
            .iter()
            .filter_map(Value::as_str)
            .take(MAX_ROOTS)
            .map(PathBuf::from)
            .collect(),
    )
}

fn checked_roots(roots: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut checked: Vec<PathBuf> = Vec::new();
    for root in roots.into_iter().take(MAX_ROOTS) {
        let Some(path) = root.to_str().and_then(local_path::local_path) else {
            continue;
        };
        if local_path::open_local(&path, false)
            .and_then(|file| file.metadata())
            .is_ok_and(|metadata| metadata.is_dir())
            && !checked.iter().any(|existing| {
                existing
                    .to_str()
                    .is_some_and(|existing| local_path::same_path(existing, &path))
            })
        {
            checked.push(path.into());
        }
    }
    checked
}

fn in_root(path: &Path, root: &Path) -> bool {
    let mut path = path.components();
    root.components().all(|root| {
        let Some((a, b)) = path
            .next()
            .and_then(|part| part.as_os_str().to_str().zip(root.as_os_str().to_str()))
        else {
            return false;
        };
        local_path::same_path(a, b)
    })
}

fn open_path(path: &Path) -> Option<fs::File> {
    let path = path.to_str().and_then(local_path::local_path)?;
    local_path::open_local(&path, false).ok()
}

fn reparse(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

fn ignored_name(name: &str) -> bool {
    name.starts_with('$')
        || matches!(
            name.to_lowercase().as_str(),
            "system volume information"
                | "windows"
                | "program files"
                | "program files (x86)"
                | "programdata"
                | "recovery"
                | "perflogs"
                | "appdata"
                | "node_modules"
                | ".git"
                | ".svn"
                | ".cache"
                | "__pycache__"
        )
}

// Bound both the work and the number of directories retained while visiting.
fn visit(
    roots: &[PathBuf],
    budget: &Budget,
    max_entries: usize,
    mut item: impl FnMut(&Path, &Metadata),
) -> bool {
    let mut pending: VecDeque<_> = roots.iter().map(|root| (root.clone(), 0)).collect();
    let mut entries = 0;
    let mut complete = true;
    while let Some((directory, depth)) = pending.pop_front() {
        if budget.elapsed() || entries >= max_entries {
            return false;
        }
        if !open_path(&directory)
            .is_some_and(|file| file.metadata().is_ok_and(|meta| meta.is_dir()))
        {
            complete = false;
            continue;
        }
        let Ok(contents) = fs::read_dir(&directory) else {
            complete = false;
            continue;
        };
        for entry in contents {
            if budget.elapsed() || entries >= max_entries {
                return false;
            }
            entries += 1;
            let Ok(entry) = entry else {
                complete = false;
                continue;
            };
            let Ok(metadata) = entry.metadata() else {
                complete = false;
                continue;
            };
            if reparse(&metadata) {
                continue;
            }
            let path = entry.path();
            if metadata.is_dir() {
                if entry.file_name().to_str().is_some_and(ignored_name) {
                    continue;
                }
                if depth < 24 && pending.len() < 512 {
                    pending.push_back((path.clone(), depth + 1));
                } else {
                    complete = false;
                }
            }
            item(&path, &metadata);
        }
    }
    complete
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separates_name_search_from_paths_and_quoted_examples() {
        let request =
            Discovery::parse("Вера, найди файл «Отчёт за июнь.txt». Назови полный путь.").unwrap();
        assert_eq!(request.name(), "search_local_files");
        assert_eq!(request.query, "Отчёт за июнь.txt");
        assert!(Discovery::parse(r#"Найди файл «D:\work\заметка.txt»."#).is_none());
        assert_eq!(Discovery::parse(r#"Найди файл «Finance\2026\budget.xlsx»"#).unwrap().query,r"Finance\2026\budget.xlsx");
        assert_eq!(Discovery::parse("Find files with extension PDF").unwrap().query,"*.PDF");
        assert_eq!(Discovery::parse("Найди файл отчет.txt на компьютере").unwrap().query,"отчет.txt");
        assert!(Discovery::parse("Найди файл «отчёт.txt» и прочитай его").is_none());
        assert!(Discovery::parse("Find file report.txt and open it").is_none());
        assert!(Discovery::parse("Find file \"report.txt\". Return the full path.").is_some());
        assert!(Discovery::parse(r#"Find file "..\secret.txt""#).is_none());
        assert!(Discovery::parse(r#"Find file "\\server\share\secret.txt""#).is_none());
        assert!(Discovery::parse("Напиши код, который найдёт файл отчёт.txt").is_none());
        assert!(Discovery::parse("«Найди файл отчёт.txt»").is_none());
        assert_eq!(
            Discovery::parse("Чему соответствует алиас «портал»?")
                .unwrap()
                .name(),
            "resolve_alias"
        );
        assert_eq!(normalize("ОтчЁт__ Straße"), "отчет__ strasse");
        #[cfg(windows)]
        assert_eq!(normalize("Отчёт №１"), "отчет no1");
    }
}
