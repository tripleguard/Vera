#[cfg(windows)]
mod windows_sources;

use super::{
    checked_roots, configured, configured_roots, normalize, open_path, rank, transliterate, visit,
    Budget, ToolResult, MAX_HITS,
};
use serde_json::Value;
use std::{
    collections::HashMap,
    env, fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

const MAX_APPS: usize = 2048;
const MAX_SCOPES: usize = 4;
const MAX_CANDIDATES: usize = 32;
// Notifications make ordinary installations visible immediately. A bounded TTL
// handles unavailable change notifications, folder redirections and missed events.
const TTL: Duration = Duration::from_secs(300);
const UNWATCHED_TTL: Duration = Duration::from_secs(30);

#[derive(Clone, Debug)]
enum Locator {
    Shortcut(PathBuf),
    SteamShortcut(PathBuf),
    Registered(String),
    Installed,
}

#[derive(Clone, Debug)]
struct AppEntry {
    name: String,
    locator: Locator,
    normalized: String,
    stem: String,
}

impl AppEntry {
    fn new(name: &str, locator: Locator) -> Self {
        let stem = match &locator {
            Locator::Registered(_) => path_stem(name),
            _ => name,
        };
        Self {
            name: name.into(),
            locator,
            normalized: normalize(name),
            stem: normalize(stem),
        }
    }

    fn launchable(&self) -> bool {
        !matches!(self.locator, Locator::Installed)
    }

    fn resolve(&self) -> Vec<LaunchTarget> {
        match &self.locator {
            Locator::Shortcut(path) => shortcut(path).into_iter().collect(),
            Locator::SteamShortcut(path) => steam_shortcut(path).into_iter().collect(),
            #[cfg(windows)]
            Locator::Registered(name) => windows_sources::exact_app_paths(name)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|path| executable(&path))
                .collect(),
            #[cfg(not(windows))]
            Locator::Registered(_) => Vec::new(),
            Locator::Installed => Vec::new(),
        }
    }
}

/// A launchable target is created only by the resolver (never deserialized from
/// model arguments, the old index file, or uninstall DisplayIcon metadata).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LaunchTarget {
    Executable(String),
    Shortcut {
        path: String,
        executable: String,
        bytes: Vec<u8>,
        stable_directory: bool,
    },
    Steam {
        path: String,
        url: String,
    },
}

impl LaunchTarget {
    pub(crate) fn executable_path(&self) -> Option<&str> {
        match self {
            Self::Executable(path) => Some(path),
            Self::Shortcut { executable, .. } => Some(executable),
            Self::Steam { .. } => None,
        }
    }

    fn identity(&self) -> &str {
        match self {
            Self::Executable(path) | Self::Shortcut { path, .. } | Self::Steam { path, .. } => path,
        }
    }

    fn discovery_path(&self) -> &str {
        self.executable_path().unwrap_or_else(|| self.identity())
    }

    pub(crate) fn launch(&self) -> ToolResult {
        use super::super::{
            local_path::{pin_directory_tree, pin_launch_file},
            open_path::windows_open,
        };
        fn pin(path: &str) -> Option<(Vec<fs::File>, fs::File)> {
            let parents = pin_directory_tree(Path::new(path).parent()?).ok()?;
            let file = pin_launch_file(path).ok()?;
            file.metadata().ok()?.is_file().then_some((parents, file))
        }
        let unavailable =
            || ToolResult::error("app_unavailable", "Путь приложения больше недоступен.");
        match self {
            Self::Executable(path) => {
                let Some(_pins) = pin(path) else {
                    return unavailable();
                };
                if executable(path).as_ref() != Some(self) {
                    return unavailable();
                }
                windows_open(path).err().unwrap_or_else(accepted)
            }
            Self::Shortcut {
                path, executable, ..
            } => {
                let (Some(_link), Some(_exe)) = (pin(path), pin(executable)) else {
                    return unavailable();
                };
                // ShellExecute the original verified .lnk, NOT its executable:
                // the installed shortcut's arguments and working directory matter.
                if shortcut(Path::new(path)).as_ref() != Some(self) {
                    return unavailable();
                }
                windows_open(path).err().unwrap_or_else(accepted)
            }
            Self::Steam { path, url } => {
                let Some(_pins) = pin(path) else {
                    return unavailable();
                };
                if steam_shortcut(Path::new(path)).as_ref() != Some(self) {
                    return unavailable();
                }
                // The only URI constructed here is a validated numeric Steam ID.
                windows_open(url).err().unwrap_or_else(accepted)
            }
        }
    }
}

fn accepted() -> ToolResult {
    ToolResult::ok("Windows приняла запрос на запуск приложения.".into())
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
    safe_program(&expand_user(program), &["exe", "com", "cmd", "bat", "ps1"])
}

fn expand_user(program: &str) -> String {
    env::var("USERNAME").map_or_else(
        |_| program.to_owned(),
        |user| program.replace("${USER}", &user),
    )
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

fn executable(raw: &str) -> Option<LaunchTarget> {
    let target = super::local_path::local_path(&safe_program(raw, &["exe"])?)?;
    let name = Path::new(&target)
        .file_name()?
        .to_str()?
        .to_ascii_lowercase();
    // Generic program lookup must not silently turn a named app into a script host.
    if matches!(
        name.as_str(),
        "cmd.exe"
            | "powershell.exe"
            | "pwsh.exe"
            | "wscript.exe"
            | "cscript.exe"
            | "mshta.exe"
            | "rundll32.exe"
            | "regsvr32.exe"
    ) {
        return None;
    }
    regular_file(Path::new(&target)).then_some(LaunchTarget::Executable(target))
}

fn shortcut(path: &Path) -> Option<LaunchTarget> {
    #[cfg(windows)]
    {
        let path = super::local_path::local_path(&safe_program(path.to_str()?, &["lnk"])?)?;
        fn contents(path: &str) -> Option<Vec<u8>> {
            let file = super::local_path::open_local(path, true).ok()?;
            let metadata = file.metadata().ok()?;
            if !metadata.is_file() || metadata.len() > 128 * 1024 {
                return None;
            }
            let mut bytes = Vec::new();
            file.take(128 * 1024 + 1).read_to_end(&mut bytes).ok()?;
            (bytes.len() <= 128 * 1024).then_some(bytes)
        }
        let bytes = contents(&path)?;
        let apartment = windows_sources::Apartment::enter()?;
        let target = apartment.shortcut_target(Path::new(&path))?;
        let LaunchTarget::Executable(executable) = executable(&target.executable)? else {
            return None;
        };
        // Check the installed shortcut contents before and after the COM read.
        // Contents never reach the model, logs or persisted app index.
        if contents(&path)? != bytes {
            return None;
        }
        Some(LaunchTarget::Shortcut {
            path,
            executable,
            bytes,
            stable_directory: target.stable_directory,
        })
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        None
    }
}

fn steam_shortcut(path: &Path) -> Option<LaunchTarget> {
    let path = super::local_path::local_path(&safe_program(path.to_str()?, &["url"])?)?;
    let file = super::local_path::open_local(&path, true).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(8193).read_to_end(&mut bytes).ok()?;
    let url = super::super::heartbeat::steam::game_url(&bytes)?;
    Some(LaunchTarget::Steam { path, url })
}

/// Preserve punctuation (C and C++ are different names). The fuzzy search
/// may transliterate or normalize separators, but it never authorizes opens.
fn exact_name(raw: &str) -> String {
    super::compatibility_text(raw)
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn exact_keys(entry: &AppEntry) -> Vec<String> {
    let mut keys = vec![exact_name(&entry.name)];
    if let Locator::Registered(_) = &entry.locator {
        let stem = exact_name(path_stem(&entry.name));
        if stem != keys[0] {
            keys.push(stem)
        }
    }
    keys
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Root {
    path: PathBuf,
    recursive: bool,
}
impl Root {
    fn new(path: PathBuf, recursive: bool) -> Self {
        // Match checked_roots and native local_path lexical rules exactly.
        // Tauri profile paths and configured app_roots can contain both slash
        // styles; do not incorrectly mark a valid root incomplete.
        let path = path
            .to_str()
            .and_then(super::local_path::local_path)
            .map(PathBuf::from)
            .unwrap_or(path);
        Self { path, recursive }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Scope {
    roots: Vec<Root>,
    scoped: bool,
}

fn scope(profile: &Path, config: &Value, fixture: bool) -> Scope {
    if let Some(roots) = configured_roots(config, "app_roots") {
        return Scope {
            roots: roots
                .into_iter()
                .map(|path| Root::new(path, true))
                .collect(),
            scoped: true,
        };
    }
    if fixture {
        return Scope {
            roots: vec![Root::new(profile.join("fixture-apps"), true)],
            scoped: true,
        };
    }
    #[cfg(windows)]
    {
        Scope {
            roots: windows_sources::known_roots(),
            scoped: false,
        }
    }
    #[cfg(not(windows))]
    {
        Scope {
            roots: Vec::new(),
            scoped: false,
        }
    }
}

struct Catalog {
    entries: Vec<AppEntry>,
    exact: HashMap<String, Vec<usize>>,
    launch_complete: bool,
    search_complete: bool,
    built: Instant,
    #[cfg(windows)]
    watches: windows_sources::Watches,
}

impl Catalog {
    fn new(
        entries: Vec<AppEntry>,
        launch_complete: bool,
        search_complete: bool,
        #[cfg(windows)] watches: windows_sources::Watches,
    ) -> Self {
        let mut exact: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, entry) in entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.launchable())
        {
            for key in exact_keys(entry) {
                exact.entry(key).or_default().push(i);
            }
        }
        Self {
            entries,
            exact,
            launch_complete,
            search_complete,
            built: Instant::now(),
            #[cfg(windows)]
            watches,
        }
    }

    fn fresh(&self) -> bool {
        #[cfg(windows)]
        {
            let ttl = if self.watches.complete() {
                TTL
            } else {
                UNWATCHED_TTL
            };
            return self.built.elapsed() < ttl && !self.watches.changed();
        }
        #[cfg(not(windows))]
        {
            self.built.elapsed() < UNWATCHED_TTL
        }
    }
}

fn add_shortcut(entries: &mut Vec<AppEntry>, path: &Path, metadata: &fs::Metadata) {
    if !metadata.is_file()
        || entries.len() >= MAX_APPS
        || !path.to_str().is_some_and(|p| p.len() <= 1024)
    {
        return;
    }
    let Some(name) = path
        .file_stem()
        .and_then(|name| name.to_str())
        .filter(|name| {
            !name.is_empty() && name.len() <= 320 && !name.chars().any(char::is_control)
        })
    else {
        return;
    };
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default();
    let locator = match ext.to_ascii_lowercase().as_str() {
        "lnk" if metadata.len() <= 128 * 1024 => Locator::Shortcut(path.to_owned()),
        "url" if metadata.len() <= 8192 => Locator::SteamShortcut(path.to_owned()),
        _ => return,
    };
    // Index only names and locators, not all COM shortcut targets.
    entries.push(AppEntry::new(name, locator));
}

fn collect(scope: &Scope, budget: &Budget) -> Catalog {
    let roots = checked_roots(scope.roots.iter().map(|root| root.path.clone()).collect());
    #[cfg(windows)]
    let watches = windows_sources::Watches::new(&scope.roots, &roots, !scope.scoped);
    let mut entries = Vec::new();
    // Reject incomplete scope, not a random winner from partially scanned roots.
    let mut complete = (!scope.scoped || !roots.is_empty())
        && (scope.scoped || scope.roots.iter().filter(|root| root.recursive).count() == 2)
        && scope.roots.iter().all(|root| {
            roots.iter().any(|path| {
                path.to_str()
                    .zip(root.path.to_str())
                    .is_some_and(|(a, b)| super::local_path::same_path(a, b))
            }) || !scope.scoped
                && (!root.recursive
                    || fs::symlink_metadata(&root.path)
                        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound))
        });
    let (recursive, shallow): (Vec<_>, Vec<_>) = roots.into_iter().partition(|path| {
        scope
            .roots
            .iter()
            .find(|r| {
                r.path
                    .to_str()
                    .zip(path.to_str())
                    .is_some_and(|(a, b)| super::local_path::same_path(a, b))
            })
            .is_some_and(|r| r.recursive)
    });
    complete &= visit(&recursive, budget, 12_000, |path, metadata| {
        add_shortcut(&mut entries, path, metadata)
    });
    // Desktop is a top-level launch source only. Never recurse into personal
    // documents, portable folders or arbitrary drives.
    for root in shallow {
        let Ok(items) = fs::read_dir(root) else {
            complete = false;
            continue;
        };
        for (count, item) in items.enumerate() {
            if count >= 12_000 || budget.elapsed() || entries.len() >= MAX_APPS {
                complete = false;
                break;
            }
            let Ok(item) = item else {
                complete = false;
                continue;
            };
            let path = item.path();
            if !path
                .extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| x.eq_ignore_ascii_case("lnk") || x.eq_ignore_ascii_case("url"))
            {
                continue;
            }
            let Ok(metadata) = item.metadata() else {
                complete = false;
                continue;
            };
            if !super::reparse(&metadata) {
                add_shortcut(&mut entries, &path, &metadata)
            }
        }
    }
    #[cfg(windows)]
    let registry_complete =
        scope.scoped || windows_sources::registry_apps(&mut entries, budget, true);
    #[cfg(not(windows))]
    let registry_complete = scope.scoped;
    let launch_complete =
        complete && registry_complete && entries.len() < MAX_APPS && !budget.elapsed();
    #[cfg(windows)]
    let info_complete = scope.scoped || windows_sources::registry_apps(&mut entries, budget, false);
    #[cfg(not(windows))]
    let info_complete = scope.scoped;
    Catalog::new(
        entries,
        launch_complete,
        launch_complete && info_complete && !budget.elapsed(),
        #[cfg(windows)]
        watches,
    )
}

// At most four immutable bounded snapshots. No on-disk executable catalogue,
// no repeated deserialization, no global disk scan, no resident indexing daemon.
// The cache mutex serializes only short builds/lookups of snapshot pointers.
#[derive(Default)]
struct Cache {
    scopes: Vec<(Scope, Arc<Catalog>)>,
}
static CATALOGS: OnceLock<Mutex<Cache>> = OnceLock::new();

fn catalog(scope: &Scope, budget: &Budget, for_launch: bool) -> Option<Arc<Catalog>> {
    let cache = CATALOGS.get_or_init(Mutex::default);
    let mut guard = loop {
        if budget.elapsed() {
            return None;
        }
        if let Ok(guard) = cache.try_lock() {
            break guard;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    if let Some(i) = guard.scopes.iter().position(|(key, _)| key == scope) {
        let (key, snapshot) = guard.scopes.remove(i);
        // A missing directory watch cannot establish current uniqueness.
        // On launch, rebuild a names-only snapshot instead of trusting its TTL;
        // the read-only finder may still use the bounded stale window.
        #[cfg(windows)]
        let covered = !for_launch || snapshot.watches.covers_launch();
        #[cfg(not(windows))]
        let covered = !for_launch;
        if snapshot.fresh() && covered {
            guard.scopes.push((key, snapshot.clone()));
            return Some(snapshot);
        }
    }
    // Installers and atomic shortcut replacement can leave a burst of pending
    // notifications just before the scan. Debounce only a changed scan, then
    // retry within the original time budget. Unstable results never launch.
    for attempt in 0..3 {
        if attempt != 0 {
            std::thread::sleep(Duration::from_millis(40));
        }
        if budget.elapsed() {
            return None;
        }
        let snapshot = Arc::new(collect(scope, budget));
        if !snapshot.fresh() {
            continue;
        }
        if budget.elapsed() {
            return None;
        }
        if guard.scopes.len() >= MAX_SCOPES {
            guard.scopes.remove(0);
        }
        guard.scopes.push((scope.clone(), snapshot.clone()));
        return Some(snapshot);
    }
    None
}

#[cfg(all(windows, not(test), not(feature = "web-fixtures")))]
pub(crate) fn prewarm(profile: &Path) {
    let Ok(config) = crate::Profile::read_config(profile) else {
        return;
    };
    let budget = Budget::new(Arc::new(std::sync::atomic::AtomicBool::new(false)));
    let _ = catalog(&scope(profile, &config, false), &budget, false);
}

fn unavailable(_query: &str) -> ToolResult {
    ToolResult::needs_input(
        "app_launch_requires_exact",
        "Не удалось однозначно проверить установленное приложение. Уточните точное имя.".into(),
    )
}

fn not_found(query: &str) -> ToolResult {
    ToolResult::error("not_found", format!("Приложение «{query}» не найдено."))
}

fn add_target(targets: &mut Vec<LaunchTarget>, target: LaunchTarget) {
    if targets
        .iter()
        .any(|other| super::local_path::same_path(other.identity(), target.identity()))
    {
        return;
    }
    // A verified installed shortcut with custom arguments wins over the plain
    // App Paths exe of the same program; distinct shortcuts remain distinct.
    if let LaunchTarget::Executable(path) = &target {
        if targets.iter().any(|other| matches!(other, LaunchTarget::Shortcut{executable,..} if super::local_path::same_path(path,executable))) { return }
    }
    if let LaunchTarget::Shortcut {
        executable,
        bytes,
        stable_directory,
        ..
    } = &target
    {
        // A byte-identical copied shortcut with an absolute working directory
        // is the same operation. Other shortcuts must stay distinct, even if
        // their executable is identical (different args/workdir/elevation).
        if *stable_directory
            && targets.iter().any(|other| {
                matches!(other,
            LaunchTarget::Shortcut{executable:other_exe,bytes:other_bytes,stable_directory:true,..}
                if super::local_path::same_path(executable,other_exe) && bytes == other_bytes)
            })
        {
            return;
        }
        targets.retain(|other| !matches!(other, LaunchTarget::Executable(path) if super::local_path::same_path(path,executable)));
    }
    if let LaunchTarget::Steam { url, .. } = &target {
        if targets
            .iter()
            .any(|other| matches!(other, LaunchTarget::Steam{url: u,..} if u==url))
        {
            return;
        }
    }
    targets.push(target);
}

fn unique_target(
    snapshot: &Catalog,
    scope: &Scope,
    query: &str,
    budget: &Budget,
) -> Result<LaunchTarget, ToolResult> {
    if !snapshot.launch_complete || !snapshot.fresh() || budget.elapsed() {
        return Err(unavailable(query));
    }
    let mut targets = Vec::new();
    let key = exact_name(query);
    if let Some(indices) = snapshot.exact.get(&key) {
        if indices.len() > MAX_CANDIDATES {
            return Err(unavailable(query));
        }
        for &i in indices {
            if budget.elapsed() {
                return Err(unavailable(query));
            }
            if matches!(snapshot.entries[i].locator, Locator::Registered(_)) {
                continue;
            }
            for target in snapshot.entries[i].resolve() {
                add_target(&mut targets, target);
            }
        }
    }
    // Query the exact executable registry key even before a fresh index update.
    // These are registered absolute paths, not PATH lookup or ShellExecute name search.
    #[cfg(windows)]
    if !scope.scoped {
        for target in windows_sources::exact_app_paths(query)
            .map_err(|_| unavailable(query))?
            .into_iter()
            .filter_map(|path| executable(&path))
        {
            add_target(&mut targets, target);
        }
    }
    if !snapshot.fresh() || budget.elapsed() {
        return Err(unavailable(query));
    }
    match targets.as_slice() {
        [] => Err(not_found(query)),
        [target] => Ok(target.clone()),
        _ => Err(ToolResult::needs_input(
            "ambiguous_resource",
            "Найдено несколько подходящих приложений. Уточните точное имя.".into(),
        )),
    }
}

/// Resolve exact opening requests independently of the read-only fuzzy finder.
pub(super) fn resolve_launch(
    profile: &Path,
    config: &Value,
    query: &str,
    budget: &Budget,
    fixture: bool,
) -> Result<LaunchTarget, ToolResult> {
    if budget.elapsed() {
        return Err(unavailable(query));
    }
    if let Some(alias) = configured(config, "commands", query) {
        let open = alias.get("open").ok_or_else(|| unavailable(query))?;
        let raw = match open {
            Value::Array(argv) if argv.len() == 1 => argv[0].as_str(),
            Value::String(raw) => Some(raw.as_str()),
            _ => None,
        }
        .ok_or_else(|| unavailable(query))?;
        // Never strip arguments from a configured command and run a different
        // operation. A single explicit absolute exe or shortcut is supported.
        let raw = raw.trim();
        let raw = if raw.starts_with('"') {
            raw.strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .ok_or_else(|| unavailable(query))?
        } else {
            raw
        };
        let expanded = expand_user(raw);
        return executable(&expanded)
            .or_else(|| shortcut(Path::new(&expanded)))
            .or_else(|| steam_shortcut(Path::new(&expanded)))
            .ok_or_else(|| unavailable(query));
    }
    let scope = scope(profile, config, fixture);
    #[cfg(windows)]
    if !scope.scoped {
        let built_in = match exact_name(query).as_str() {
            "блокнот" | "notepad" | "notepad.exe" => Some("notepad.exe"),
            "калькулятор" | "calculator" | "calc" | "calc.exe" => Some("calc.exe"),
            _ => None,
        };
        if let Some(name) = built_in {
            if let Some(target) = crate::tools::system::system_directory()
                .ok()
                .and_then(|dir| executable(dir.join(name).to_str()?))
            {
                return Ok(target);
            }
        }
    }
    let snapshot = catalog(&scope, budget, true).ok_or_else(|| unavailable(query))?;
    unique_target(&snapshot, &scope, query, budget)
}

pub(super) fn search(profile: &Path, config: &Value, query: &str, budget: &Budget) -> ToolResult {
    if let Some(target) = command_target(configured(config, "commands", query)) {
        return ToolResult::resource(format!("Алиас приложения «{query}» → {target}"), target);
    }
    let scope = scope(profile, config, false);
    let Some(snapshot) = catalog(&scope, budget, false) else {
        return ToolResult::partial(
            "search_limit",
            format!("Не удалось завершить поиск для «{query}»."),
        );
    };
    let normalized = normalize(query);
    let latin = transliterate(&normalized);
    let mut candidates: Vec<_> = snapshot
        .entries
        .iter()
        .map(|entry| {
            (
                rank(&normalized, &latin, &entry.normalized, &entry.stem),
                entry,
            )
        })
        .filter(|(score, _)| *score > 0)
        .collect();
    candidates.sort_unstable_by(|(left, a), (right, b)| {
        right
            .cmp(left)
            .then_with(|| b.launchable().cmp(&a.launchable()))
            .then_with(|| a.name.cmp(&b.name))
    });
    let mut found: Vec<(u8, String, Option<String>)> = Vec::new();
    for (score, entry) in candidates.into_iter().take(MAX_CANDIDATES) {
        if budget.elapsed() || found.len() >= MAX_HITS {
            break;
        }
        let targets = entry.resolve();
        let paths: Vec<Option<&str>> = if targets.is_empty() {
            if entry.launchable() {
                continue;
            }
            vec![None]
        } else {
            targets.iter().map(|t| Some(t.discovery_path())).collect()
        };
        for target in paths {
            if found.len() >= MAX_HITS {
                break;
            }
            if found
                .iter()
                .any(|(_, name, path)| match (path.as_deref(), target) {
                    (Some(a), Some(b)) => super::local_path::same_path(a, b),
                    _ => normalize(name) == entry.normalized,
                })
            {
                continue;
            }
            found.push((score, entry.name.clone(), target.map(str::to_owned)));
        }
    }
    let render = |name: &str, target: Option<&str>| {
        target.map_or_else(
            || format!("{name} (запись в списке установленных программ)"),
            |path| format!("{name} - {path}"),
        )
    };
    match found.as_slice() {
        [] if snapshot.search_complete && !budget.elapsed() => not_found(query),
        [] => ToolResult::partial("search_limit", format!("Не завершён поиск для «{query}».")),
        [(best, ..), (next, ..), ..] if best == next => ToolResult::needs_input(
            "ambiguous_resource",
            format!(
                "Найдено несколько приложений для «{query}». Уточни название.\n{}",
                found
                    .iter()
                    .take_while(|(score, ..)| score == best)
                    .map(|(_, name, target)| render(name, target.as_deref()))
                    .collect::<Vec<_>>()
                    .join("\n")
            ),
        ),
        [(_, name, target), ..] => ToolResult::resource(
            format!("Найдено приложение {}", render(name, target.as_deref())),
            target.clone().unwrap_or_else(|| name.clone()),
        ),
    }
}

#[cfg(all(test, windows))]
mod qa;
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn alias_discovery_preserves_path_but_not_argv() {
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
    fn exact_names_do_not_confuse_punctuation_or_fuzzy_names() {
        assert_ne!(exact_name("C++"), exact_name("C"));
        let entry = AppEntry::new("Studio.exe", Locator::Registered("Studio.exe".into()));
        assert_eq!(exact_keys(&entry), ["studio.exe", "studio"]);
        assert_eq!(
            exact_keys(&AppEntry::new(
                "My App.v2",
                Locator::Shortcut("x.lnk".into())
            )),
            ["my app.v2"]
        );
    }

    #[test]
    fn duplicate_paths_do_not_erase_distinct_shortcut_arguments() {
        let mut targets = Vec::new();
        let exe = String::from(r"D:\sample.exe");
        add_target(&mut targets, LaunchTarget::Executable(exe.clone()));
        let first = LaunchTarget::Shortcut {
            path: r"D:\first.lnk".into(),
            executable: exe.clone(),
            bytes: vec![1],
            stable_directory: true,
        };
        let second = LaunchTarget::Shortcut {
            path: r"D:\second.lnk".into(),
            executable: exe.clone(),
            bytes: vec![2],
            stable_directory: true,
        };
        add_target(&mut targets, first.clone());
        add_target(&mut targets, LaunchTarget::Executable(exe));
        add_target(&mut targets, first.clone());
        assert_eq!(targets, [first.clone()]);
        add_target(&mut targets, second.clone());
        assert_eq!(targets, [first, second]);
    }
}
