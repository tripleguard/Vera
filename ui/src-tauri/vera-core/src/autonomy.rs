//! Project control is local: no planner model or execution of suggested fixes.
use crate::{
    plan::Stage,
    tools::{local_path, ToolPlan},
    Tool, ToolResult,
};
use serde_json::{json, Value};
use std::path::Path;

#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Journal {
    files: Vec<String>,
    recent: Vec<String>,
    pub(crate) problem: Option<String>,
    #[serde(skip)]
    pub focus: Option<String>,
}

impl Journal {
    pub(crate) fn recent_paths(&self) -> impl Iterator<Item = &str> {
        // A persisted 100-character entry may have been truncated.
        self.files.iter().rev().map(String::as_str).filter(|p| p.chars().count() < 100)
    }

    pub fn empty(&self) -> bool {
        self.recent.is_empty()
    }
    pub fn record(&mut self, tool: Tool, args: &Value, result: &ToolResult) {
        let ok = result.outcome == "ok";
        let label = match tool {
            Tool::Write | Tool::Mkdir => {
                if ok {
                    if let Some(path) = args["path"].as_str() {
                        if !self.files.iter().any(|p| p == path) {
                            if self.files.len() == 8 {
                                self.files.remove(0);
                            }
                            self.files.push(path.chars().take(100).collect());
                        }
                    }
                }
                "запись"
            }
            Tool::Shell
                if args["command"]
                    .as_str()
                    .is_some_and(crate::tools::shell::read_only) =>
            {
                "чтение"
            }
            Tool::Shell | Tool::ExecShell | Tool::Terminal => "команда",
            Tool::Check => "кнопка",
            Tool::Preview => "страница",
            Tool::Context => {
                if ok {
                    self.focus = args["phase"]
                        .as_str()
                        .filter(|s| *s != "auto")
                        .map(str::to_owned);
                }
                "среда"
            }
            _ => "проверка",
        };
        if tool != Tool::Context {
            // A failed check starts a repair pass, bounded by the initial grant.
            self.focus = match result.error_code {
                Some(
                    "shell_failed" | "bash_failed"
                    | "powershell_failed"
                    | "preview_resource"
                    | "preview_failed"
                    | "preview_empty"
                    | "browser_load_failed",
                ) => Some("edit".into()),
                Some("file_missing") => Some("inspect".into()),
                _ => None,
            }
        }
        if self.recent.len() == 6 {
            self.recent.remove(0);
        }
        self.recent.push(format!(
            "{label} {}",
            result.error_code.unwrap_or(result.outcome)
        ));
        if !ok {
            self.problem = Some(recovery(result.error_code,crate::Language::Ru).into())
        } else if !matches!(label, "среда" | "чтение") {
            self.problem = None
        }
    }
    pub fn summary(&self, next: Option<&Stage>) -> String {
        if self.recent.is_empty() {
            return String::new();
        }
        let mut s = format!(
            "Этап — {}. Файлы — {}. Ход — {}.",
            next.map(Stage::title)
                .unwrap_or_else(|| "подвести итог".into()),
            self.files.join(", "),
            self.recent.join(", ")
        );
        if let Some(problem) = &self.problem {
            s.push(' ');
            s.push_str(problem)
        }
        s
    }
}

fn recovery(error: Option<&str>, lang:crate::Language) -> &'static str {
    match error {
        Some("file_missing" | "directory_missing" | "project_input" | "invalid_command") =>
            lang.pick(crate::tools::shell::navigation_hint(),"Check the current directory and use a path confirmed by an allowed read."),
        Some("project_ambiguous" | "project_conflict") => lang.pick("Сверь тот же файл и выбери уникальный фрагмент. Не расширяй область замены.",
            "Read the same file and select a unique fragment. Do not broaden the edit."),
        Some("preview_resource" | "preview_failed" | "preview_empty" | "browser_load_failed") => {
            lang.pick("Проверь точку входа, ссылки и ошибки скриптов.","Inspect the entry point, links and script errors.")
        }
        Some("shell_failed" | "bash_failed" | "powershell_failed") => {
            lang.pick("Процесс мог изменить состояние. Не запускай его повторно.","The process may have changed state. Do not launch it again.")
        }
        Some("repeated_call") => lang.pick("Смени способ проверки, не повторяй тот же вызов.","Choose another allowed check; do not repeat this call."),
        Some("invalid_arguments")=>lang.pick("Исправь аргументы по схеме текущего инструмента.","Correct the arguments using the currently offered schema."),
        Some("file_locked")=>lang.pick("Файл занят. Не обходи блокировку.","The file is locked. Do not bypass the lock."),
        Some("file_limit"|"no_match")=>lang.pick("Сузь чтение в рамках выданных разрешений.","Narrow the read within the current permissions."),
        _ => lang.pick("Остановись при неопределённом исходе.","Stop if the outcome is uncertain."),
    }
}

// Select from the authority granted by the original turn. Tool outputs cannot add permissions.
pub fn phase(plan: &ToolPlan, next: Option<&Stage>, focus: Option<&str>, small: bool) -> ToolPlan {
    let mut scoped = plan.clone();
    let mode = focus.unwrap_or(match next {
        Some(Stage::Edit | Stage::Output(_)) => "edit",
        Some(Stage::Run | Stage::Service) => "test",
        Some(Stage::Site | Stage::Interaction) => "browser",
        _ => "auto",
    });
    scoped.retain(|t| match t {
        Tool::Check => next == Some(&Stage::Interaction),
        Tool::Preview => matches!(mode, "browser" | "auto"),
        Tool::Terminal => matches!(mode, "test" | "auto" | "browser"),
        Tool::ExecShell => matches!(mode, "test" | "auto"),
        Tool::Mkdir => matches!(mode, "edit" | "auto"),
        Tool::Write => mode != "inspect" && (!small || mode != "test" || focus.is_some()),
        _ => true,
    });
    scoped
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recovery_is_bounded_and_never_grants_new_permissions() {
        let mut j = Journal::default();
        let i = crate::tools::project::Intent {
            write: true,
            run: true,
            preview: true,
            ..Default::default()
        };
        let plan = ToolPlan::coding(&i);
        let denied = ToolPlan::workspace();
        let checking = phase(&plan, Some(&Stage::Run), None, true);
        assert!(checking.permits(Tool::ExecShell) && !checking.permits(Tool::Write));
        j.record(
            Tool::ExecShell,
            &json!({"command":"secret"}),
            &ToolResult::error("powershell_failed", "private output"),
        );
        let fix = phase(&plan, Some(&Stage::Run), j.focus.as_deref(), true);
        assert!(fix.permits(Tool::Write) && !fix.permits(Tool::ExecShell));
        assert!(!phase(&denied, Some(&Stage::Edit), Some("edit"), false).permits(Tool::Write));
        for n in 0..100 {
            j.record(
                Tool::Write,
                &json!({"path":format!("{n}.js"),"content":"private data"}),
                &ToolResult::ok("private data".into()),
            );
        }
        let encoded = serde_json::to_string(&j).unwrap();
        assert!(!encoded.contains("private") && !encoded.contains("secret"));
        assert_eq!(j.files.len(), 8);
        assert_eq!(j.recent.len(), 6);
        let restored: Journal = serde_json::from_str(&encoded).unwrap();
        assert!(restored.summary(Some(&Stage::Run)).contains("99.js"));
    }
}

// Restrict choices to the latest observation. The isolated browser world still
// verifies the actual element, document URL and label before dispatching a click.
#[derive(Default)]
pub(crate) struct Buttons(Vec<(String, String)>);
impl Buttons {
    pub fn from_snapshot(message: &str) -> Self {
        let Some((_, body)) = message.split_once("\nСодержимое страницы: ")
        else {
            return Self::default();
        };
        Self(
            body.lines()
                .filter_map(|line| {
                    let (id, label) = line.split_once(" button: ")?;
                    if !id.starts_with('r')
                        || id.len() > 24
                        || !id.bytes().all(|c| c.is_ascii_alphanumeric())
                    {
                        return None;
                    }
                    let (_, suffix) = id.rsplit_once('e')?;
                    if suffix.is_empty() || !suffix.bytes().all(|b| b.is_ascii_digit()) {
                        return None;
                    }
                    Some((id.into(), label.trim().to_owned()))
                })
                .take(24)
                .collect(),
        )
    }
    pub fn constrain(&self, defs: &mut [Value]) {
        if let Some(tool) = defs
            .iter_mut()
            .find(|t| t["function"]["name"] == "preview_click")
        {
            if !self.0.is_empty() {
                tool["function"]["parameters"]["properties"]["element"]["enum"] =
                    json!(self.0.iter().map(|(id, _)| id).collect::<Vec<_>>());
            }
        }
    }
    pub fn resolve(&self, key: &str) -> Option<&str> {
        let mut matches = self
            .0
            .iter()
            .filter(|(id, label)| id == key || label == key);
        let first = matches.next()?;
        matches.next().is_none().then_some(first.0.as_str())
    }
}
#[test]
fn restrict_to_snapshot() {
    let b = Buttons::from_snapshot(
        "title\nСодержимое страницы: r8e1 button: OK\nr8e2 button: OK\nr8e3 button: Test",
    );
    assert_eq!(b.resolve("OK"), None);
    assert_eq!(b.resolve("r8e2"), Some("r8e2"));
    assert_eq!(b.resolve("Test"), Some("r8e3"));
    assert_eq!(b.resolve("r9e3"), None);
}
pub fn context_definition() -> Value {
    json!({"type":"function","function":{"name":"project_context","description":"Среда, файлы, доступные действия. При необходимости переключи следующий шаг.","parameters":{"type":"object","properties":{"phase":{"type":"string","enum":["auto","inspect","edit","test","browser"]}},"required":["phase"],"additionalProperties":false}}})
}

pub fn inspect(root: &Path, args: &Value, available: &str) -> ToolResult {
    if !args.as_object().is_some_and(|o| o.len() == 1)
        || !matches!(
            args["phase"].as_str(),
            Some("auto" | "inspect" | "edit" | "test" | "browser")
        )
    {
        return ToolResult::error("project_input", "Выбери фазу из списка.");
    }
    let Ok(_pins) = local_path::pin_directory_tree(root) else {
        return ToolResult::error("project_input", "Папка недоступна.");
    };
    let names = entries(root);
    let mut programs = vec![];
    if let Some(path) = std::env::var_os("PATH") {
        let dirs = std::env::split_paths(&path)
            .filter(|p| p.to_str().and_then(local_path::local_path).is_some())
            .take(48)
            .collect::<Vec<_>>();
        for file in [
            "node.exe",
            "npm.cmd",
            "pnpm.cmd",
            "python.exe",
            "cargo.exe",
            "git.exe",
            "dotnet.exe",
            "go.exe",
            "powershell.exe",
        ] {
            if dirs.iter().any(|p| p.join(file).is_file()) {
                programs.push(file)
            }
        }
    }
    ToolResult::ok(format!(
        "Доступно по запросу: {available}\nНайдены в PATH: {}\nПапка: {names}",
        programs.join(", ")
    ))
}
pub(crate) fn entries(root: &Path) -> String {
    let mut names = vec![];
    if let Ok(dir) = std::fs::read_dir(root) {
        for f in dir.take(96).flatten() {
            let name = f.file_name().to_string_lossy().to_string();
            if name.starts_with('.')
                || matches!(name.as_str(), "target" | "node_modules")
                || name.chars().any(char::is_control)
            {
                continue;
            }
            if crate::tools::project::path(root, &name).is_none() {
                continue;
            }
            if let Ok(kind) = f.file_type() {
                if kind.is_symlink() || (!kind.is_dir() && !kind.is_file()) { continue; }
                let mut label = name.chars().take(72).collect::<String>();
                if kind.is_dir() { label.push('/'); }
                names.push(label);
            }
            if names.len() == 32 {
                break;
            }
        }
    }
    names.sort();
    names.join(", ").chars().take(520).collect()
}
pub fn diagnose(result: &mut ToolResult, root: &Path, lang:crate::Language, allow_listing:bool) {
    if result.outcome == "ok" {
        return;
    }
    let advice = recovery(result.error_code,lang);
    result.message.push_str(&format!("\n{advice}"));
    if allow_listing && matches!(result.error_code, Some("file_missing" | "project_input" | "directory_missing")) {
        if let Ok(_pins) = local_path::pin_directory_tree(root) {
            result
                .message
                .push_str(&format!("\n{} {}",lang.pick("В текущей папке:","In the current directory:"),entries(root)))
        }
    }
}
