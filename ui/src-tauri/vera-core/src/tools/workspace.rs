//! Task-local working directory. Never change the process directory or the UI grant.
use super::{shell, local_path, project, Tool, ToolResult};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(crate) struct Directory {
    relative: String,
}

pub(crate) struct Prepared {
    pub result: Option<ToolResult>,
    pub navigated: bool,
}

impl Directory {
    pub fn path(&self, root: &Path) -> PathBuf {
        if self.relative.is_empty() {
            root.to_owned()
        } else {
            self.relative
                .split('/')
                .fold(root.to_owned(), |dir, part| dir.join(part))
        }
    }
    pub fn label(&self) -> &str {
        if self.relative.is_empty() {
            "."
        } else {
            &self.relative
        }
    }
    fn relative_path(&self, root: &Path, raw: &str, parent: bool) -> Option<String> {
        let path = raw.replace('\\', "/");
        let (base, tail) = if let Some(tail) = path.strip_prefix("@/") {
            ("", tail)
        } else {
            (self.relative.as_str(), path.as_str())
        };
        let mut parts: Vec<_> = base.split('/').filter(|p| !p.is_empty()).collect();
        if tail.is_empty() && path != "@/" {
            return None;
        }
        for part in tail.split('/').filter(|p| path != "@/" || !p.is_empty()) {
            match part {
                "." => {}
                ".." if parent => {
                    parts.pop()?;
                }
                "" | ".." => return None,
                _ if project::path(root, part).is_some()
                    && !part.starts_with('-')
                    && !part.contains(['\'', '"', '`', '$', ';', '&', '|', '>', '<']) =>
                {
                    parts.push(part)
                }
                _ => return None,
            }
        }
        let rel = parts.join("/");
        if !rel.is_empty() {
            project::path(root, &rel)?;
        }
        Some(if rel.is_empty() { ".".into() } else { rel })
    }
    fn change(&mut self, root: &Path, raw: &str) -> Result<(), ToolResult> {
        let next = self
            .relative_path(root, raw, true)
            .ok_or_else(Self::invalid)?;
        let dest = if next == "." {
            root.to_owned()
        } else {
            project::path(root, &next).ok_or_else(Self::invalid)?
        };
        let Ok(_pins) = local_path::pin_directory_tree(&dest) else {
            return Err(ToolResult::error(
                "file_missing",
                format!("Папка {next} недоступна или её нет. Текущая папка не изменилась."),
            ));
        };
        self.relative = if next == "." { String::new() } else { next };
        Ok(())
    }
    fn invalid() -> ToolResult {
        ToolResult::error("invalid_command", format!("Путь вне выбранного проекта или недопустим. Используй относительный путь: {}",shell::navigation_hint()))
    }
    pub fn describe(&self, root: &Path, list: bool) -> String {
        if !list {
            return format!(
                "Текущая папка относительно корня: {}",
                serde_json::json!(self.label())
            );
        }
        let dest = self.path(root);
        let names = if let Ok(_pins) = local_path::pin_directory_tree(&dest) {
            crate::autonomy::entries(&dest)
        } else {
            "папка недоступна".into()
        };
        format!(
            "Текущая папка относительно корня: {}. Объекты (/ = папка): {}",
            serde_json::json!(self.label()),
            names
        )
    }

    /// Convert model-relative paths to root-relative paths BEFORE execution, receipts,
    /// undo journal, readiness checks and deduplication. No shell is run for cd.
    pub fn prepare(
        &mut self,
        root: &Path,
        tool: Tool,
        args: &mut Value,
    ) -> Result<Prepared, ToolResult> {
        let mut prepared = Prepared {
            result: None,
            navigated: false,
        };
        match tool {
            Tool::Write | Tool::Mkdir | Tool::Preview => {
                let Some(path) = args["path"].as_str() else {
                    return Ok(prepared);
                };
                if tool == Tool::Preview && path.starts_with("server:") {
                    return Ok(prepared);
                }
                let normalized = self
                    .relative_path(root, path, false)
                    .filter(|p| p != ".")
                    .ok_or_else(Self::invalid)?;
                args["path"] = json!(normalized);
            }
            Tool::Shell => {
                // Unknown arguments are never stripped to manufacture a valid call.
                if !args.as_object().is_some_and(|o| o.len() == 1) {
                    return Ok(prepared);
                }
                let Some(raw) = args["command"].as_str().map(str::trim).map(str::to_owned) else {
                    return Ok(prepared);
                };
                if raw.len() > 512
                    || raw.chars().any(|c| {
                        c.is_control()
                            || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
                    })
                {
                    return Ok(prepared);
                }
                let mut command = raw.as_str();
                if let Some((part, following)) = shell::navigation(command) {
                    let part = part.trim();
                    let literal = if part.starts_with(['"', '\'']) {
                        local_path::quoted_literal(part)
                            .filter(|(_, end)| end.trim().is_empty())
                            .map(|(value, _)| value)
                    } else if part.split_whitespace().count() == 1 {
                        Some(part)
                    } else {
                        None
                    }
                    .ok_or_else(Self::invalid)?;
                    if following.is_some_and(|s| !shell::read_only(s)) {
                        return Err(ToolResult::error("invalid_command","После смены папки допустима только одна команда чтения. Запуск программ требует отдельного разрешения."));
                    }
                    self.change(root, literal)?;
                    prepared.navigated = true;
                    command = following.unwrap_or(shell::cwd_text());
                }
                if command.eq_ignore_ascii_case(shell::cwd_text()) || command=="pwd" {
                    // Record a verified root-relative listing as last_read; never replay navigation.
                    args["command"] = json!(shell::list_command(self.label()));
                    prepared.result = Some(ToolResult::ok(self.describe(root, prepared.navigated)));
                } else if shell::read_only(command) {
                    let normalized =
                        shell::relocate(command, |p| self.relative_path(root, p, false))
                            .ok_or_else(Self::invalid)?;
                    args["command"] = json!(normalized);
                }
            }
            _ => {}
        }
        Ok(prepared)
    }
}

#[cfg(windows)]
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn navigation_scopes_all_relative_paths_without_running_shell() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("src/other dir")).unwrap();
        let mut cwd = Directory::default();
        for bad in [
            "cd ..",
            "cd C:/Windows",
            "cd ../inside",
            "cd src && del *",
            "cd .git",
            "cd src && cd ..",
        ] {
            assert!(
                cwd.prepare(root.path(), Tool::Shell, &mut json!({"command":bad}))
                    .is_err(),
                "{bad}"
            );
            assert_eq!(cwd.label(), ".");
        }
        let mut args = json!({"command":"cd src && ls -la"});
        assert!(
            cwd.prepare(root.path(), Tool::Shell, &mut args)
                .ok()
                .unwrap()
                .navigated
        );
        assert_eq!(cwd.label(), "src");
        assert_eq!(args["command"], "ls \"src\"");
        let mut args = json!({"path":"./main.rs","content":"hello"});
        cwd.prepare(root.path(), Tool::Write, &mut args)
            .ok()
            .unwrap();
        assert_eq!(args["path"], "src/main.rs");
        for bad in [
            "../../outside",
            "@/../secret",
            "C:/file",
            "/tmp/x",
            ".env",
            "node_modules/js",
            "id_rsa",
        ] {
            assert!(
                cwd.prepare(
                    root.path(),
                    Tool::Write,
                    &mut json!({"path":bad,"content":""})
                )
                .is_err(),
                "{bad}"
            );
        }
        cwd.prepare(
            root.path(),
            Tool::Shell,
            &mut json!({"command":"cd 'other dir'"}),
        )
        .ok()
        .unwrap();
        assert_eq!(cwd.label(), "src/other dir");
        cwd.prepare(root.path(), Tool::Shell, &mut json!({"command":"cd ../.."}))
            .ok()
            .unwrap();
        assert_eq!(cwd.label(), ".");
    }
    #[test]
    fn powershell_navigation_is_virtual_and_atomic() {
        let root=tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("src/sub")).unwrap();
        let mut cwd=Directory::default();
        for bad in ["Set-Location ..","Set-Location C:/Windows","Set-Location src; Remove-Item safe.txt","Set-Location src; Get-ChildItem; Write-Output x"] {
            assert!(cwd.prepare(root.path(),Tool::Shell,&mut json!({"command":bad})).is_err(),"{bad}");
            assert_eq!(cwd.label(),".");
        }
        let mut args=json!({"command":"Set-Location src; Get-ChildItem"});
        assert!(cwd.prepare(root.path(),Tool::Shell,&mut args).unwrap().navigated);
        assert_eq!(cwd.label(),"src");
        assert_eq!(args["command"],"Get-ChildItem -LiteralPath \"src\"");
        let mut args=json!({"command":"Get-Content -LiteralPath sub/a.txt"});
        cwd.prepare(root.path(),Tool::Shell,&mut args).unwrap();
        assert_eq!(args["command"],"Get-Content -LiteralPath \"src/sub/a.txt\"");
        cwd.prepare(root.path(),Tool::Shell,&mut json!({"command":"Set-Location @/"})).unwrap();
        assert_eq!(cwd.label(),".");
    }
    #[test]
    fn symlink_or_missing_directory_cannot_become_working_directory() {
        let root = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let mut cwd = Directory::default();
        let aux = root.path().join("outside");
        if std::os::windows::fs::symlink_dir(other.path(), &aux).is_ok() {
            assert!(cwd
                .prepare(
                    root.path(),
                    Tool::Shell,
                    &mut json!({"command":"cd outside"})
                )
                .is_err());
        }
        assert!(cwd
            .prepare(
                root.path(),
                Tool::Shell,
                &mut json!({"command":"cd missing"})
            )
            .is_err());
        assert_eq!(cwd.label(), ".");
    }
}
