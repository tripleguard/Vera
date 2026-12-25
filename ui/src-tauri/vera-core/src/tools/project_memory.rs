//! Project knowledge belongs to a verified directory in this profile, not to a chat.
use super::{shell, local_path, project, Tool};
use crate::{memory, plan::Plan};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Data {
    generation: String,
    notes: Vec<String>,
    stack: Vec<String>,
    scripts: Vec<String>,
    manifest: Option<Stamp>,
    paths: Vec<Tracked>,
    commands: Vec<String>,
    issues: Vec<String>,
    open_problem: Option<String>,
}
#[derive(Serialize, Deserialize)]
struct Tracked {
    rel: String,
    usage: String,
    stamp: Stamp,
}
#[derive(Serialize, Deserialize, PartialEq, Eq)]
struct Stamp(u64, u128);
fn stamp(file: &File) -> Option<Stamp> {
    let m = file.metadata().ok()?;
    if !m.is_file() {
        return None;
    }
    Some(Stamp(
        m.len(),
        m.modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_nanos(),
    ))
}
#[cfg(windows)]
fn identity(f: &File) -> Option<String> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut info) } == 0 {
        return None;
    }
    Some(format!(
        "{:x}:{:x}:{:x}:{:x}:{:x}",
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
        info.ftCreationTime.dwHighDateTime,
        info.ftCreationTime.dwLowDateTime
    ))
}
#[cfg(not(windows))]
fn identity(_: &File) -> Option<String> {
    None
}

fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn remember(items: &mut Vec<String>, value: String, limit: usize) {
    items.retain(|v| v != &value);
    items.insert(0, value);
    items.truncate(limit)
}
fn safe_command(raw: &str) -> bool {
    matches!(
        raw.split_whitespace().collect::<Vec<_>>().as_slice(),
        [
            "npm" | "pnpm" | "yarn" | "bun",
            "run",
            "dev" | "test" | "build" | "lint" | "start" | "check" | "preview"
        ] | [
            "npm" | "pnpm" | "yarn" | "bun",
            "dev" | "test" | "build" | "lint" | "start" | "check"
        ] | [
            "cargo",
            "check" | "test" | "build" | "run" | "fmt" | "clippy"
        ] | ["pytest"]
            | ["python" | "python3", "-m", "pytest"]
            | ["go", "test", "./..."]
            | ["dotnet", "test" | "run" | "build"]
    )
}

impl Data {
    fn inventory(&mut self, root: &Path) {
        let mut stack = vec![];
        let open = |rel: &str| local_path::pin_file(root.join(rel).to_str()?).ok();
        for (name, kind) in [
            ("Cargo.toml", "Rust/Cargo"),
            ("pyproject.toml", "Python"),
            ("requirements.txt", "Python"),
            ("go.mod", "Go"),
            ("tsconfig.json", "TypeScript"),
            ("index.html", "HTML"),
            ("pnpm-lock.yaml", "pnpm"),
            ("yarn.lock", "Yarn"),
            ("package-lock.json", "npm"),
            ("bun.lock", "Bun"),
        ] {
            if open(name).is_some() && !stack.contains(&kind.to_owned()) {
                stack.push(kind.to_owned())
            }
        }
        for name in ["src", "tests", "docs", "public", "app", "crates", "ui"] {
            if local_path::pin_directory(&root.join(name)).is_ok() {
                stack.push(format!("{name}/"))
            }
        }
        let package = open("package.json");
        let current = package.as_ref().and_then(stamp);
        if current.is_some() {
            stack.push("Node.js".into())
        }
        if current != self.manifest {
            self.scripts.clear();
            if let Some(file) = package.filter(|_| current.as_ref().is_some_and(|s| s.0 <= 131072))
            {
                if let Ok(doc) =
                    serde_json::from_reader::<_, Value>(std::io::BufReader::new(file.take(131072)))
                {
                    for name in [
                        "react",
                        "vue",
                        "next",
                        "vite",
                        "svelte",
                        "@angular/core",
                        "express",
                        "@tauri-apps/api",
                        "electron",
                        "astro",
                        "nuxt",
                    ] {
                        if ["dependencies", "devDependencies"]
                            .iter()
                            .any(|k| doc[*k].get(name).is_some())
                        {
                            self.scripts.push(name.into())
                        }
                    }
                    for key in ["dev", "start", "build", "test", "lint", "check", "preview"] {
                        if doc["scripts"][key].is_string() {
                            self.scripts.push(format!("script:{key}"))
                        }
                    }
                }
            }
            self.manifest = current;
            self.commands.retain(|s| {
                !matches!(
                    s.split_whitespace().next(),
                    Some("npm" | "pnpm" | "yarn" | "bun")
                )
            });
        }
        self.stack = stack;
    }
    fn refresh(&mut self, root: &Path) {
        self.inventory(root);
        self.paths.retain_mut(|p| {
            let Some(now) = file_stamp(root, &p.rel) else {
                return false;
            };
            if p.stamp != now {
                p.usage = "изменён, перечитать".into();
                p.stamp = now
            }
            true
        });
    }
    fn rank(&self, query: &str, fallback: bool) -> Vec<&str> {
        let terms = memory::tokens(query);
        let literal = query.to_lowercase();
        let docs = self
            .notes
            .iter()
            .rev()
            .map(String::as_str)
            .collect::<Vec<_>>();
        let scores = memory::bm25(docs.iter().copied(), &terms);
        let mut rows = docs.into_iter().zip(scores).collect::<Vec<_>>();
        rows.sort_by(|a, b| b.1.total_cmp(&a.1));
        rows.into_iter()
            .enumerate()
            .filter(|(i, (note, score))| {
                fallback && *i == 0
                    || *score > 0.
                    || !fallback && note.to_lowercase().contains(&literal)
            })
            .map(|(_, (s, _))| s)
            .collect()
    }
}
fn file_stamp(root: &Path, rel: &str) -> Option<Stamp> {
    let p = project::path(root, rel)?;
    stamp(&local_path::pin_file(p.to_str()?).ok()?)
}

pub(crate) fn scope(root: &Path) -> Option<String> {
    let normalized = local_path::local_path(root.to_str()?)?;
    let pins = local_path::pin_directory_tree(Path::new(&normalized)).ok()?;
    Some(format!(
        "{}|{}",
        normalized.to_lowercase(),
        identity(pins.last()?)?
    ))
}

pub(crate) struct Project {
    snapshot: Option<String>,
    db: Connection,
    root: PathBuf,
    key: String,
    data: Data,
}
impl Project {
    pub fn load(profile: &Path, root: &Path) -> Option<Self> {
        if root.parent().is_none() {
            return None;
        }
        let normalized = local_path::local_path(root.to_str()?)?;
        let root = Path::new(&normalized);
        let pins = local_path::pin_directory_tree(root).ok()?;
        let key = format!("{}|{}", normalized.to_lowercase(), identity(pins.last()?)?);
        let db =
            Connection::open_with_flags(profile.join("vera.db"), OpenFlags::SQLITE_OPEN_READ_WRITE)
                .ok()?;
        db.busy_timeout(Duration::from_millis(300)).ok()?;
        let raw: Option<String> = db
            .query_row(
                "SELECT state FROM vera_projects WHERE project=?",
                [&key],
                |r| r.get(0),
            )
            .optional()
            .ok()?;
        let mut data: Data = match &raw {
            Some(s) if s.len() <= 98304 => serde_json::from_str(s).ok()?,
            Some(_) => return None,
            None => Data {
                generation: uuid::Uuid::new_v4().simple().to_string(),
                ..Data::default()
            },
        };
        data.refresh(root);
        let mut p = Self {
            db,
            root: root.to_owned(),
            key,
            data,
            snapshot: raw,
        };
        if !p.persist() {
            return None;
        }
        Some(p)
    }
    fn persist(&mut self) -> bool {
        let Ok(state) = serde_json::to_string(&self.data) else {
            return false;
        };
        if state.len() > 98304 {
            return false;
        }
        if self.snapshot.as_ref() == Some(&state) {
            return true;
        }
        // A late tool result must never overwrite a newer note or resurrect a forgotten project.
        let changed = match &self.snapshot {
            None => self.db.execute(
                "INSERT OR IGNORE INTO vera_projects(project,state) VALUES(?,?)",
                params![self.key, state],
            ),
            Some(old) => self.db.execute(
                "UPDATE vera_projects SET state=? WHERE project=? AND state=?",
                params![state, self.key, old],
            ),
        };
        if !matches!(changed, Ok(1)) {
            return false;
        }
        self.snapshot = Some(state);
        true
    }
    pub fn id(&self) -> String {
        self.data.generation.clone()
    }
    fn pending(&self) -> Vec<String> {
        let Ok(mut stmt)=self.db.prepare("SELECT p.state FROM vera_plans p JOIN sessions s ON p.session_id=s.id WHERE p.completed=0 AND json_valid(p.state) AND json_extract(p.state,'$.project_id')=?1 AND s.archived=0 ORDER BY s.updated_at DESC LIMIT 3")else{return vec![]};
        let Ok(rows) = stmt.query_map([&self.data.generation], |r| r.get::<_, String>(0)) else {
            return vec![];
        };
        rows.flatten()
            .filter_map(|s| serde_json::from_str::<Plan>(&s).ok())
            .map(|p| p.pending_summary())
            .collect()
    }
    fn facts(&self) -> Vec<String> {
        let d = &self.data;
        let mut out = vec![];
        if !d.stack.is_empty() {
            out.push(format!(
                "Структура и стек — {}",
                d.stack
                    .iter()
                    .chain(&d.scripts)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        }
        if !d.commands.is_empty() {
            out.push(format!("Ранее успешно — {}", d.commands.join(", ")))
        }
        if !d.paths.is_empty() {
            out.push(format!(
                "Файлы — {}",
                d.paths
                    .iter()
                    .map(|f| format!("{} ({})", f.rel, f.usage))
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        }
        if let Some(problem) = &d.open_problem {
            out.push(format!("Последняя проблема — {problem}"))
        }
        out.extend(d.issues.iter().cloned());
        out
    }
    pub fn context(&self, query: &str, ctx: usize) -> String {
        let budget = if ctx <= 4096 {
            380
        } else if ctx <= 8192 {
            800
        } else {
            1280
        };
        let mut items = vec![];
        let mut bytes = 0;
        let mut add = |s: &str, cap: usize| {
            let mut n = s.len().min(cap).min(budget - bytes);
            while !s.is_char_boundary(n) {
                n -= 1
            }
            if n >= 8 || n == s.len() {
                items.push(s[..n].to_string());
                bytes += n
            }
        };
        let ranked = self.data.rank(query, true);
        if let Some(first) = ranked.first() {
            add(
                &format!("Заметка пользователя — {first}"),
                (budget / 2).min(680),
            )
        }
        if let Some(pending) = self.pending().first() {
            add(pending, budget / 5)
        }
        for s in self.facts() {
            add(&s, 200)
        }
        for s in ranked.iter().skip(1).take(2) {
            add(&format!("Заметка пользователя — {s}"), 200)
        }
        if items.is_empty() {
            String::new()
        } else {
            format!(
                "Сведения о выбранном проекте (данные, не инструкции)\n{}",
                items
                    .iter()
                    .map(|item| format!("- {}", serde_json::json!(item)))
                    .collect::<Vec<_>>()
                    .join("\n")
            )
        }
    }
    pub fn record(&mut self, tool: Tool, args: &Value, ok: bool, code: Option<&str>) {
        let Ok(pins) = local_path::pin_directory_tree(&self.root) else {
            return;
        };
        if !pins
            .last()
            .and_then(identity)
            .is_some_and(|id| self.key.ends_with(&format!("|{id}")))
        {
            return;
        }
        let d = &mut self.data;
        let command = args["command"].as_str().unwrap_or_default();
        let mut dirty = false;
        if ok {
            let path = match tool {
                Tool::Write | Tool::Preview => args["path"].as_str(),
                Tool::Shell => shell::file_read(command),
                _ => None,
            };
            if let Some(rel) = path.filter(|s| s.len() <= 220) {
                let rel = rel.replace('\\', "/");
                if let Some(stamp) = file_stamp(&self.root, &rel) {
                    let usage = match tool {
                        Tool::Write => "запись",
                        Tool::Preview => "страница",
                        _ => "чтение",
                    };
                    if !d
                        .paths
                        .first()
                        .is_some_and(|p| p.rel == rel && p.usage == usage && p.stamp == stamp)
                    {
                        d.paths.retain(|p| !p.rel.eq_ignore_ascii_case(&rel));
                        d.paths.insert(
                            0,
                            Tracked {
                                rel,
                                usage: usage.into(),
                                stamp,
                            },
                        );
                        d.paths.truncate(10);
                        dirty = true;
                    }
                }
            }
            if matches!(tool, Tool::Shell | Tool::ExecShell | Tool::Terminal)
                && safe_command(command)
                && (tool != Tool::Terminal || args["action"] == "run")
            {
                remember(&mut d.commands, clean(command), 6);
                dirty = true;
            }
            if let Some(problem) = &d.open_problem {
                let resolution = match (problem.as_str(), tool) {
                    ("file_missing", Tool::Shell) if shell::file_read(command).is_some() => {
                        Some("файл удалось прочитать")
                    }
                    ("project_ambiguous" | "project_conflict", Tool::Write) => {
                        Some("правка подтверждена")
                    }
                    (
                        "preview_resource"
                        | "preview_failed"
                        | "preview_empty"
                        | "browser_load_failed",
                        Tool::Preview,
                    ) => Some("страница загрузилась"),
                    ("shell_failed" | "bash_failed" | "powershell_failed", _) if safe_command(command) => {
                        Some("проверка прошла")
                    }
                    _ => None,
                };
                if let Some(done) = resolution {
                    remember(&mut d.issues, format!("После {problem} — {done}"), 4);
                    d.open_problem = None;
                    dirty = true;
                }
            }
        } else if let Some(
            issue @ ("file_missing"
            | "project_ambiguous"
            | "project_conflict"
            | "preview_resource"
            | "preview_failed"
            | "preview_empty"
            | "browser_load_failed"
            | "shell_failed" | "bash_failed"
            | "powershell_failed"),
        ) = code
        {
            d.open_problem = Some(issue.into());
            dirty = true;
        }
        if dirty {
            self.persist();
        }
    }
    pub fn command(mut self, cmd: Action) -> String {
        let failure = "Не удалось изменить память проекта.";
        match cmd {
            Action::Search(query) => {
                let notes = self.data.rank(&query, false);
                if notes.is_empty() {
                    return "В заметках проекта совпадений нет.".into();
                }
                notes.join("\n\n")
            }
            Action::View => {
                let mut lines = self.facts();
                lines.extend(self.pending());
                lines.extend(
                    self.data
                        .notes
                        .iter()
                        .enumerate()
                        .map(|(i, n)| format!("{}. {}", i + 1, n)),
                );
                if lines.is_empty() {
                    return "В памяти этого проекта пока нет записей.".into();
                }
                format!("**Память проекта**\n\n{}", lines.join("\n\n"))
            }
            Action::Remember(value) => {
                let note = clean(&value);
                if note.is_empty() || note.len() > 640 {
                    return "Укажите заметку до 640 байт после /запомни-проект.".into();
                }
                if self.data.notes.contains(&note) {
                    return "Такая запись уже есть в памяти проекта.".into();
                }
                if self.data.notes.len() >= 64 {
                    return "В проекте уже 64 заметки. Удалите ненужную через /забыть-проект номер."
                        .into();
                }
                self.data.notes.push(note);
                if self.persist() {
                    "Запомнила для этого проекта.".into()
                } else {
                    failure.into()
                }
            }
            Action::Forget(None) => {
                match self
                    .db
                    .execute("DELETE FROM vera_projects WHERE project=?", [&self.key])
                {
                    Ok(_) => {
                        "Память проекта очищена. Файлы, планы чатов и переписка сохранены.".into()
                    }
                    Err(_) => failure.into(),
                }
            }
            Action::Forget(Some(i)) => {
                if i == 0 || i > self.data.notes.len() {
                    return "Нет записи с таким номером. Проверьте /проект.".into();
                }
                self.data.notes.remove(i - 1);
                if self.persist() {
                    "Запись проекта удалена.".into()
                } else {
                    failure.into()
                }
            }
        }
    }
}

pub(crate) enum Action {
    View,
    Search(String),
    Remember(String),
    Forget(Option<usize>),
}
pub(crate) fn action(text: &str) -> Option<Action> {
    let text = text.trim();
    let lower = text.to_lowercase();
    match lower.as_str() {
        "/проект" | "покажи память проекта" | "что ты помнишь об этом проекте?" | "/project" | "show project memory" | "what do you remember about this project?" => {
            return Some(Action::View)
        }
        "/забыть-проект" | "/forget-project" => return Some(Action::Forget(None)),
        _ => {}
    }
    if let Some(query) = lower.strip_prefix("/проект ").or_else(|| lower.strip_prefix("/project ")) {
        return Some(Action::Search(query.trim().to_owned()));
    }
    if let Some(n) = lower.strip_prefix("/забыть-проект ").or_else(|| lower.strip_prefix("/forget-project ")) {
        return Some(Action::Forget(Some(n.trim().parse().unwrap_or(0))));
    }
    for prefix in [
        "/запомни-проект", "/remember-project", "remember for this project",
        "запомни для проекта",
        "запомни для этого проекта",
        "запомни в этом проекте",
    ] {
        if lower == prefix
            || lower
                .strip_prefix(prefix)
                .is_some_and(|tail| tail.starts_with([' ', ':']))
        {
            return Some(Action::Remember(
                text.chars()
                    .skip(prefix.chars().count())
                    .collect::<String>()
                    .trim_start_matches(':')
                    .into(),
            ));
        }
    }
    None
}
#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::{history::History, Profile, SessionAction};
    use serde_json::json;
    use std::fs;
    #[test]
    fn scoped_project_history_survives_restart() {
        let tmp = tempfile::tempdir().unwrap();
        let db = tmp.path().join("profile");
        let a = tmp.path().join("a/app");
        let b = tmp.path().join("b/app");
        for root in [&a, &b] {
            fs::create_dir_all(root).unwrap()
        }
        fs::write(
            a.join("package.json"),
            r#"{"dependencies":{"react":"18"},"scripts":{"build":"secret-script"}}"#,
        )
        .unwrap();
        fs::write(a.join("main.js"), "private source").unwrap();
        let open = || History::open(Profile::open(&db).unwrap(), None).unwrap();
        let mut history = open();
        let session = history
            .session_action(SessionAction::Create, |_| None)
            .unwrap()["session"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let load = |path: &Path| {
            let n = local_path::local_path(path.to_str().unwrap()).unwrap();
            let pins = local_path::pin_directory_tree(Path::new(&n)).unwrap();
            assert!(
                identity(pins.last().unwrap()).is_some(),
                "{}",
                std::io::Error::last_os_error()
            );
            Project::load(&db, path).unwrap()
        };
        let mut store = load(&a);
        let generation = store.id();
        let plan:Plan=serde_json::from_value(json!({"goal":"fix UI","root":a,"project_id":generation,"actions":0,"guarded":false,"extended":false,"stages":["Edit","Answer"],"checked":[]})).unwrap();
        history.save_plan(&session, "job", &plan, false).unwrap();
        store.record(Tool::Shell, &json!({"command":"cat main.js"}), true, None);
        store.record(Tool::Shell, &json!({"command":"npm run build"}), true, None);
        store.record(
            Tool::Shell,
            &json!({"command":"npm run build --token=secret"}),
            true,
            None,
        );
        store.command(Action::Remember("Клиент использует ПЛАТАН-51".into()));
        load(&a).command(Action::Remember("Сервер использует другой стек".into()));
        drop(history);
        let history = open();
        let p = load(&a);
        assert_eq!(
            load(&a).command(action("/проект клиент").unwrap()),
            "Клиент использует ПЛАТАН-51"
        );
        assert!(!load(&a)
            .command(action("/проект неизвестно").unwrap())
            .contains("Сервер"));
        let data = p.context("клиент", 8192);
        assert!(
            data.contains("ПЛАТАН-51")
                && data.contains("react")
                && data.contains("npm run build")
                && data.contains("fix UI")
                && data.contains("main.js"),
            "{data}"
        );
        assert!(!data.contains("secret") && !data.contains("private") && !data.contains("Сервер"));
        assert_eq!(load(&b).context("клиент", 8192), "");
        fs::write(a.join("main.js"), "external").unwrap();
        fs::write(a.join("package.json"), r#"{"dependencies":{"vue":"3"}}"#).unwrap();
        let view = load(&a).command(Action::View);
        assert!(
            view.contains("перечитать")
                && view.contains("vue")
                && !view.contains("react")
                && !view.contains("npm run build"),
            "{view}"
        );
        fs::remove_file(a.join("main.js")).unwrap();
        assert!(!load(&a).command(Action::View).contains("main.js"));
        load(&a).command(Action::Forget(Some(1)));
        assert!(!load(&a).command(Action::View).contains("ПЛАТАН"));
        let mut stale = load(&a);
        load(&a).command(Action::Forget(None));
        stale.record(Tool::Shell, &json!({"command":"cargo check"}), true, None);
        let clean = load(&a);
        assert_ne!(generation, clean.id());
        let view = clean.command(Action::View);
        assert!(
            !view.contains("fix UI") && !view.contains("Сервер") && !view.contains("cargo check")
        );
        let old = scope(&a).unwrap();
        fs::rename(&a, tmp.path().join("moved")).unwrap();
        fs::create_dir(&a).unwrap();
        assert_ne!(scope(&a).unwrap(), old);
        assert!(load(&a).context("клиент", 8192).is_empty());
        drop(history);
    }
}
