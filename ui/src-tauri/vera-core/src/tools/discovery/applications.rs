#[cfg(windows)]
mod windows_sources;

use super::{
    checked_roots, configured, configured_roots, normalize, open_path, rank, transliterate, visit,
    Budget, ToolResult, MAX_HITS,
};
use crate::profile::atomic_write;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    env, fs,
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

const MAX_CACHE: u64 = 1024 * 1024;
const MAX_APPS: usize = 2048;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct AppEntry {
    display_name: String,
    exe_path: String,
    exe_name: String,
    lnk_path: String,
    source: String,
}

impl AppEntry {
    fn new(name: &str, target: Option<String>, shortcut: Option<&Path>, source: &str) -> Self {
        let exe_path = target.unwrap_or_default();
        let exe_name = Path::new(&exe_path)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .into();
        Self {
            display_name: name.into(),
            exe_path,
            exe_name,
            lnk_path: shortcut.and_then(Path::to_str).unwrap_or_default().into(),
            source: source.into(),
        }
    }

    fn label(&self) -> &str {
        if self.display_name.is_empty() {
            &self.exe_name
        } else {
            &self.display_name
        }
    }

    fn verified_target(&self) -> Option<&str> {
        let exe = self.exe_path.as_str();
        if !exe.is_empty() && regular_file(Path::new(exe)) {
            return Some(exe);
        }
        let link = self.lnk_path.as_str();
        if !link.is_empty() && regular_file(Path::new(link)) {
            return Some(link);
        }
        None
    }

    fn score(&self, query: &str, latin: &str) -> u8 {
        [
            self.display_name.as_str(),
            self.exe_name.as_str(),
            path_stem(&self.lnk_path),
        ]
        .into_iter()
        .map(|name| rank(query, latin, &normalize(name), &normalize(path_stem(name))))
        .max()
        .unwrap_or_default()
    }
}

pub(super) fn command_target(value: Option<&Value>) -> Option<String> {
    let open = value?.get("open")?;
    let raw = if let Some(argv) = open.as_array() {
        argv.first()?.as_str()?.trim()
    } else {
        open.as_str()?.trim()
    };
    let program = if let Some(quoted) = raw.strip_prefix('"') {
        quoted.split_once('"')?.0
    } else if open.is_array() {
        raw
    } else {
        let lower = raw.to_ascii_lowercase();
        let end = [".exe", ".com", ".cmd", ".bat", ".ps1"]
            .iter()
            .filter_map(|suffix| {
                lower.match_indices(suffix).find_map(|(i, suffix)| {
                    let end = i + suffix.len();
                    raw[end..]
                        .chars()
                        .next()
                        .is_none_or(char::is_whitespace)
                        .then_some(end)
                })
            })
            .min()?;
        raw.get(..end)?
    };
    let program = if let Ok(user) = env::var("USERNAME") {
        program.replace("${USER}", &user)
    } else {
        program.to_owned()
    };
    safe_program(&program, &["exe", "com", "cmd", "bat", "ps1"])
}

fn safe_program(program: &str, extensions: &[&str]) -> Option<String> {
    let value = program.trim();
    if value.is_empty()
        || value.len() > 1024
        || value
            .chars()
            .any(|ch| ch.is_control() || r#""<>|*?"#.contains(ch))
        || !Path::new(value)
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                extensions
                    .iter()
                    .any(|allowed| ext.eq_ignore_ascii_case(allowed))
            })
    {
        return None;
    }
    Some(value.into())
}

fn path_stem(path: &str) -> &str {
    Path::new(path)
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or(path)
}

fn regular_file(path: &Path) -> bool {
    open_path(path)
        .and_then(|file| file.metadata().ok())
        .is_some_and(|metadata| metadata.is_file())
}

pub(super) fn search(profile: &Path, config: &Value, query: &str, budget: &Budget) -> ToolResult {
    if let Some(target) = command_target(configured(config, "commands", query)) {
        return ToolResult::resource(format!("Алиас приложения «{query}» → {target}"), target);
    }
    let requested = configured_roots(config, "app_roots");
    let cache = profile.join("app_index.json");
    let normalized = normalize(query);
    let latin = transliterate(&normalized);
    if requested.is_none() {
        if let Some(index) = read_cache(&cache) {
            let result = matches(&index, query, &normalized, &latin, true, budget);
            if result.error_code != Some("not_found") || budget.elapsed() {
                return result;
            }
            // A recent cache can predate an installation. Check live sources on a miss.
        }
    }

    let scoped = requested.is_some();
    let roots = checked_roots(requested.unwrap_or_else(default_shortcuts));
    if scoped && roots.is_empty() {
        return ToolResult::needs_input(
            "no_search_root",
            "Выберите локальный каталог ярлыков.".into(),
        );
    }
    let mut index = Vec::new();
    #[cfg(windows)]
    let com = windows_sources::Apartment::enter();
    let complete = visit(&roots, budget, 12_000, |path, metadata| {
        if !metadata.is_file()
            || index.len() >= MAX_APPS
            || !path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"))
        {
            return;
        }
        let Some(name) = path
            .file_stem()
            .and_then(|name| name.to_str())
            .filter(|name| name.len() <= 320)
        else {
            return;
        };
        if metadata.len() > 128 * 1024 || !regular_file(path) {
            return;
        }
        #[cfg(windows)]
        let target = com.as_ref().and_then(|com| com.shortcut_target(path));
        #[cfg(not(windows))]
        let target = None;
        index.push(AppEntry::new(name, target, Some(path), "start_menu"));
    });
    #[cfg(windows)]
    let registry_complete = scoped || windows_sources::registry_apps(&mut index, budget);
    #[cfg(not(windows))]
    let registry_complete = scoped;
    let complete = complete && registry_complete && index.len() < MAX_APPS && !budget.elapsed();
    if !scoped && complete {
        if let Ok(bytes) = serde_json::to_vec(&index) {
            if bytes.len() as u64 <= MAX_CACHE && !budget.elapsed() {
                let _ = atomic_write(&cache, &bytes);
            }
        }
    }
    matches(&index, query, &normalized, &latin, complete, budget)
}

fn matches(
    index: &[AppEntry],
    query: &str,
    normalized: &str,
    latin: &str,
    complete: bool,
    budget: &Budget,
) -> ToolResult {
    let mut candidates: Vec<_> = index
        .iter()
        .map(|entry| (entry.score(normalized, latin), entry))
        .filter(|(score, entry)| *score > 0 && !entry.label().is_empty())
        .collect();
    candidates.sort_unstable_by(|(left, a), (right, b)| {
        right
            .cmp(left)
            .then_with(|| a.lnk_path.is_empty().cmp(&b.lnk_path.is_empty()))
            .then_with(|| a.label().cmp(b.label()))
    });
    let mut found = Vec::new();
    for (score, entry) in candidates {
        if budget.stop.load(std::sync::atomic::Ordering::Relaxed) || found.len() >= MAX_HITS {
            break;
        }
        let target = entry.verified_target();
        if target.is_none() && !entry.lnk_path.is_empty() {
            continue;
        }
        if found.iter().any(
            |(_, label, path): &(u8, &str, Option<&str>)| match (*path, target) {
                (Some(a), Some(b)) => super::local_path::same_path(a, b),
                _ => normalize(label) == normalize(entry.label()),
            },
        ) {
            continue;
        }
        found.push((score, entry.label(), target));
    }
    let render = |name, target: Option<&str>| {
        target.map_or_else(
            || format!("{name} (запись в списке установленных программ)"),
            |path| format!("{name} — {path}"),
        )
    };
    match found.as_slice() {
        [] if complete => {
            ToolResult::error("not_found", format!("Приложение «{query}» не найдено."))
        }
        [] => ToolResult::partial(
            "search_limit",
            format!("В просмотренной части каталога приложений нет «{query}». Уточните имя."),
        ),
        [(best, ..), (next, ..), ..] if best == next => ToolResult::needs_input(
            "ambiguous_resource",
            format!(
                "Найдено несколько приложений для «{query}». Уточните название.\n{}",
                found
                    .iter()
                    .take_while(|(score, ..)| score == best)
                    .map(|(_, name, target)| render(*name, *target))
                    .collect::<Vec<_>>()
                    .join("\n")
            ),
        ),
        [(_, name, target), ..] => ToolResult::resource(
            format!("Найдено приложение {}", render(*name, *target)),
            target.unwrap_or(name).into(),
        ),
    }
}

fn read_cache(path: &Path) -> Option<Vec<AppEntry>> {
    let file = fs::File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if metadata.len() > MAX_CACHE
        || metadata.modified().ok()?.elapsed().ok()? >= Duration::from_secs(86_400)
    {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_CACHE + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_CACHE {
        return None;
    }
    let mut entries: Vec<AppEntry> = serde_json::from_slice(&bytes).ok()?;
    entries.truncate(MAX_APPS);
    entries.retain(|entry| {
        entry.display_name.len() <= 320
            && entry.exe_name.len() <= 320
            && entry.exe_path.len() <= 1024
            && entry.lnk_path.len() <= 1024
    });
    Some(entries)
}

fn default_shortcuts() -> Vec<PathBuf> {
    ["APPDATA", "PROGRAMDATA"]
        .into_iter()
        .filter_map(env::var_os)
        .map(|path| PathBuf::from(path).join("Microsoft/Windows/Start Menu/Programs"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn app_aliases_use_the_executable_field_and_do_not_expand_launch_arguments() {
        let list = json!({"open":["D:\\Demo App\\demo.exe", "--private-argument"]});
        let string = json!({"open":r#""D:\Demo App\demo.exe" --private-argument"#});
        for value in [list, string] {
            assert_eq!(
                command_target(Some(&value)).as_deref(),
                Some(r"D:\Demo App\demo.exe")
            );
        }
        assert!(command_target(Some(&json!({"close":"x.exe"}))).is_none());
    }

    #[test]
    fn reads_python_cache_and_ignores_removed_shortcuts() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("app_index.json");
        let removed = directory.path().join("Удалённый ярлык.lnk");
        let legacy = json!([
            {"display_name":"Тестовый редактор","exe_path":"","exe_name":"","lnk_path":"","source":"registry"},
            {"display_name":"Удалённый ярлык","exe_path":"","exe_name":"","lnk_path":removed,"source":"start_menu"},
        ]);
        fs::write(&path, legacy.to_string()).unwrap();
        let entries = read_cache(&path).unwrap();
        let budget = Budget::new(std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
            false,
        )));
        let lookup = |query| {
            matches(
                &entries,
                query,
                &normalize(query),
                &transliterate(&normalize(query)),
                true,
                &budget,
            )
        };
        assert_eq!(
            lookup("Тестовый редактор").reference.as_deref(),
            Some("Тестовый редактор")
        );
        assert_eq!(lookup("Удалённый ярлык").error_code, Some("not_found"));
    }
}
