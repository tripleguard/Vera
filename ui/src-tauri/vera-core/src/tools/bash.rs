use super::{local_path, ToolResult};
use serde::Deserialize;
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    command: String,
}

pub(crate) fn executable() -> Option<PathBuf> {
    ["ProgramW6432", "ProgramFiles", "LOCALAPPDATA"]
        .into_iter()
        .filter_map(|key| {
            let root = PathBuf::from(std::env::var_os(key)?);
            let root = if key == "LOCALAPPDATA" {
                root.join("Programs")
            } else {
                root
            };
            Some(root.join("Git/usr/bin/bash.exe"))
        })
        .find(|p| p.is_file())
}

enum ReadCommand<'a> {
    List(&'a str, bool),
    Pwd,
    Search(&'a str, &'a str),
    File(&'static str, &'a str, &'a str),
}

pub(crate) fn read_only(command: &str) -> bool {
    parse(command.trim()).is_some()
}

pub(crate) fn file_read(command: &str) -> Option<&str> {
    match parse(command.trim())? {
        ReadCommand::File(_, path, _) => Some(path.strip_prefix("./").unwrap_or(path)),
        _ => None,
    }
}

fn parse(command: &str) -> Option<ReadCommand<'_>> {
    use ReadCommand::*;
    // Only decimal ranges, never arbitrary sed expressions.
    if let Some(range) = command.strip_prefix("sed -n ") {
        let (expr, path) = range.split_once(' ')?;
        let expr = expr.trim_matches(['\'', '"']).strip_suffix('p')?;
        let (start, end) = expr.split_once(',').unwrap_or((expr, expr));
        let first = start.parse::<u32>().ok()?;
        let last = end.parse::<u32>().ok()?;
        if !expr.bytes().all(|c| c.is_ascii_digit() || c == b',')
            || first == 0
            || last < first
            || last - first >= 200
        {
            return None;
        }
        return Some(File(
            "sed -n \"${2}p\"",
            path.trim_matches(['\'', '"']),
            expr,
        ));
    }
    // Only permit quotes around the final literal path. Never interpolate it into source.
    let mut parts: Vec<_> = command.split_whitespace().collect();
    if let Some((i, quote)) = command
        .char_indices()
        .find(|(_, c)| matches!(c, '\'' | '"'))
    {
        if !command[..i].ends_with(' ') || !command.ends_with(quote) || i + 1 >= command.len() {
            return None;
        }
        parts = command[..i].split_whitespace().collect();
        parts.push(&command[i + 1..command.len() - 1]);
    }
    Some(match parts.as_slice() {
        ["ls"] => List(".", false),
        ["ls", p] if !p.starts_with('-') => List(p, false),
        ["ls", flags, ..]
            if parts.len() <= 3
                && flags.starts_with('-')
                && flags[1..].chars().all(|ch| "la1hFAR".contains(ch)) =>
        {
            List(parts.get(2).copied().unwrap_or("."), flags.contains('R'))
        }
        ["pwd"] => Pwd,
        ["cat", p] => File("cat", p, ""),
        ["head", p] => File("head", p, ""),
        ["tail", p] => File("tail", p, ""),
        ["wc", "-l", p] => File("wc -l", p, ""),
        ["grep", "-r" | "-rn" | "-nr" | "-R" | "-Rn" | "-rF" | "-rnF", term, dir] => {
            Search(term, dir)
        }
        ["grep", pattern, p] | ["grep", "-n", pattern, p] => File("grep -nF -- \"$2\"", p, pattern),
        _ => return None,
    })
}

/// Rebase only commands in the existing read allowlist. No source is evaluated.
pub(crate) fn relocate(command: &str, map: impl Fn(&str) -> Option<String>) -> Option<String> {
    let (path, normalized) = match parse(command)? {
        ReadCommand::Pwd => return Some(command.to_owned()),
        ReadCommand::List(p, recursive) => {
            let path = map(p)?;
            let cmd = format!("ls{} \"{}\"", if recursive { " -R" } else { "" }, path);
            (p, cmd)
        }
        ReadCommand::Search(term, p) => (p, format!("grep -rn {} \"{}\"", term, map(p)?)),
        ReadCommand::File(op, p, term) => {
            let path = map(p)?;
            let cmd = if op.starts_with("sed ") {
                format!("sed -n '{}p' \"{}\"", term,path)
            } else if op.starts_with("grep ") {
                format!("grep -n {} \"{}\"", term,path)
            } else { format!("{} \"{}\"", op,path) };
            (p,cmd)
        }
    };
    Some(if map(path)?.as_str() == path { command.to_owned() } else { normalized })
}

fn resolve(root: &Path, rel: &str) -> Option<PathBuf> {
    let rel = rel.strip_prefix("./").unwrap_or(rel);
    if rel == "." {
        return Some(root.into());
    }
    if rel.split('/').any(|s| {
        s.is_empty()
            || s.starts_with(['.', '-'])
            || !s.chars().all(|c| c.is_alphanumeric() || "._- ".contains(c))
            || matches!(
                s.to_ascii_lowercase().as_str(),
                "id_rsa" | "id_ed25519" | "credentials" | "secrets.json"
            )
            || s.to_ascii_lowercase().ends_with(".pem")
    }) {
        return None;
    }
    local_path::local_path(root.join(rel).to_str()?).map(PathBuf::from)
}

// Do not delegate recursive traversal to MSYS: use the same local handles as cat.
#[cfg(windows)]
fn search(base: &Path, term: &str, stop: &AtomicBool) -> ToolResult {
    use std::io::Read;
    let mut stack = vec![(base.to_owned(), 0)];
    let mut bytes = 0;
    let mut count = 0;
    let mut output = String::new();
    let mut skipped = false;
    'walk: while let Some((dir, depth)) = stack.pop() {
        let Ok(_pins) = local_path::pin_directory_tree(&dir) else {
            skipped = true;
            continue;
        };
        let Ok(entries) = std::fs::read_dir(&dir) else {
            skipped = true;
            continue;
        };
        for entry in entries.flatten() {
            if stop.load(Ordering::Acquire) {
                return ToolResult::error("cancelled", "Отменено.");
            }
            count += 1;
            if count > 512 || bytes >= 4 * 1024 * 1024 {
                skipped = true;
                break 'walk;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if matches!(name.as_str(), "target" | "node_modules" | "build" | "dist") {
                continue;
            }
            let Some(path) = resolve(&dir, &name) else {
                continue;
            };
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                if depth < 5 {
                    stack.push((path, depth + 1))
                } else {
                    skipped = true
                }
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            let Ok(file) = local_path::pin_file(path.to_str().unwrap()) else {
                skipped = true;
                continue;
            };
            if !file.metadata().is_ok_and(|m| m.len() <= 262144) {
                skipped = true;
                continue;
            }
            let mut data = Vec::new();
            if file.take(262145).read_to_end(&mut data).is_err() {
                skipped = true;
                continue;
            }
            bytes += data.len();
            if data.contains(&0) {
                continue;
            }
            let Ok(text) = std::str::from_utf8(&data) else {
                continue;
            };
            for (i, line) in text.lines().enumerate().filter(|(_, l)| l.contains(term)) {
                let rel = path
                    .strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                let row = format!(
                    "{rel}:{}:{}\n",
                    i + 1,
                    line.chars().take(180).collect::<String>()
                );
                if output.len() + row.len() > 1450 {
                    skipped = true;
                    break 'walk;
                }
                output.push_str(&row);
            }
        }
    }
    if output.is_empty() {
        output.push_str("В проверенных файлах совпадений нет.")
    }
    if skipped {
        output.push_str("\n[проверена часть файлов]")
    }
    ToolResult::ok(output)
}

#[cfg(windows)]
pub(crate) fn approve(root: &Path, command: &str) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    // No unattended approvals in the test build.
    if cfg!(any(test, feature = "web-fixtures")) {
        return false;
    }
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
    let question=wide(&format!("Разрешить один запуск команды с вашими правами? Команда может изменить файлы за пределами проекта и обращаться к сети.\n\nПапка: {}\n\nКоманда:\n{}\n\nВыполняйте только понятные вам команды.",root.display(),command));
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            question.as_ptr(),
            wide("Vera — подтверждение команды").as_ptr(),
            MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING | MB_SETFOREGROUND,
        ) == IDYES
    }
}

#[cfg(windows)]
pub(crate) fn execute(
    args: serde_json::Value,
    root: &Path,
    extended: bool,
    stop: &AtomicBool,
) -> ToolResult {
    run(args, root, extended, stop, approve)
}

#[cfg(windows)]
fn run(
    args: serde_json::Value,
    root: &Path,
    extended: bool,
    stop: &AtomicBool,
    confirm: impl FnOnce(&Path, &str) -> bool,
) -> ToolResult {
    shell(args, root, extended, stop, confirm, false)
}

#[cfg(windows)]
pub(crate) fn powershell(args: serde_json::Value, root: &Path, stop: &AtomicBool) -> ToolResult {
    shell(args, root, true, stop, approve, true)
}
#[cfg(not(windows))]
pub(crate) fn powershell(_: serde_json::Value, _: &Path, _: &AtomicBool) -> ToolResult {
    ToolResult::error("unsupported", "Нужна Windows.")
}

#[cfg(windows)]
fn shell(
    args: serde_json::Value,
    root: &Path,
    extended: bool,
    stop: &AtomicBool,
    confirm: impl FnOnce(&Path, &str) -> bool,
    ps: bool,
) -> ToolResult {
    use std::{
        io::Read,
        os::windows::process::CommandExt,
        process::{Command, Stdio},
    };
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
    let invalid = || {
        ToolResult::error("invalid_command","Bash: cd папка, затем ls или cat файл. Для mkdir используй project_mkdir, для записи project_write, если они доступны. После cd допустима одна команда чтения через &&. Для прочих команд требуется разрешение.")
    };
    let Ok(args) = serde_json::from_value::<Args>(args) else {
        return invalid();
    };
    let raw = args.command.trim();
    if raw.is_empty()
        || raw.len() > 512
        || raw
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
    {
        return invalid();
    }
    let program = if ps {
        std::env::var_os("SystemRoot")
            .map(|s| PathBuf::from(s).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
    } else {
        executable()
    };
    let Some(exe) = program else {
        return ToolResult::error(
            "bash_missing",
            "Установите Git for Windows для работы через Bash.",
        );
    };
    let Some(root) = root
        .to_str()
        .and_then(local_path::local_path)
        .map(PathBuf::from)
        .filter(|p| p.parent().is_some())
    else {
        return invalid();
    };
    let Ok(mut pins) = local_path::pin_directory_tree(&root) else {
        return invalid();
    };
    let Ok(scratch) = tempfile::tempdir() else {
        return invalid();
    };
    let mut dir = root.clone();
    let mut pattern = "";
    let mut approved = false;
    let listing: String;
    let operation = if ps { None } else { parse(raw) };
    let grep = matches!(operation,Some(ReadCommand::File(op,_,_)) if op.starts_with("grep "));
    let script: &str = match operation {
        Some(ReadCommand::Pwd) => "pwd",
        Some(ReadCommand::Search(term, rel)) => {
            let Some(path) = resolve(&root, rel) else {
                return invalid();
            };
            return search(&path, term, stop);
        }
        Some(ReadCommand::List(rel, recursive)) => {
            let Some(path) = resolve(&root, rel) else {
                return invalid();
            };
            let Ok(handles) = local_path::pin_directory_tree(&path) else {
                return invalid();
            };
            pins.extend(handles);
            dir = path;
            if recursive {
                // Expand only pinned directories. Never give ls unrestricted recursion.
                let mut script = String::from("ls -1F --color=never\n");
                if let Ok(entries) = std::fs::read_dir(&dir) {
                    for entry in entries.take(64).flatten() {
                        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                            continue;
                        }
                        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                            continue;
                        };
                        if matches!(name.as_str(), "target" | "node_modules" | "build" | "dist")
                            || name.len() > 96
                        {
                            continue;
                        }
                        let Some(path) = resolve(&dir, &name) else {
                            continue;
                        };
                        let Ok(handles) = local_path::pin_directory_tree(&path) else {
                            continue;
                        };
                        pins.extend(handles);
                        script.push_str(&format!(
                            "printf '\\n%s:\\n' '{name}'; ls -1F --color=never -- '{name}'\n"
                        ));
                        if script.len() > 1400 {
                            break;
                        }
                    }
                }
                script.push_str("printf '\\n[глубина до двух уровней, список ограничен]\\n'");
                listing = script;
                &listing
            } else {
                "ls -1F --color=never"
            }
        }
        Some(ReadCommand::File(op, rel, term)) => {
            let Some(path) = resolve(&root, rel) else {
                return invalid();
            };
            let Ok(file) = local_path::pin_file(path.to_str().unwrap()) else {
                return ToolResult::error("file_missing", "Файл недоступен. Проверь имя через ls.");
            };
            let mut bytes = Vec::new();
            if file.take(262145).read_to_end(&mut bytes).is_err()
                || bytes.len() > 262144
                || bytes.contains(&0)
            {
                return ToolResult::error("file_limit", "Нужен текстовый файл до 256 КиБ.");
            }
            dir = scratch.path().to_owned();
            if std::fs::write(dir.join("input"), bytes).is_err() {
                return invalid();
            }
            pattern = term;
            op
        }
        None if extended && !stop.load(Ordering::Acquire) => {
            if !confirm(
                &root,
                &format!(
                    "{}\n{raw}",
                    if ps { "Windows PowerShell" } else { "Git Bash" }
                ),
            ) {
                return ToolResult::error("denied", "Команда отклонена.");
            }
            approved = true;
            raw
        }
        None => return invalid(),
    };
    if stop.load(Ordering::Acquire) {
        return ToolResult::error("cancelled", "Отменено.");
    }
    let redirect = if dir == scratch.path() {
        " < input"
    } else {
        ""
    };
    let gate=format!("IFS= read -r -n 1 gate && [[ $gate == 1 ]] || exit 125\ncd -- \"$1\" || exit 126\n{script}{redirect}");
    let mut cmd = Command::new(&exe);
    if ps {
        use base64::Engine;
        let script=format!("if ([Console]::OpenStandardInput().ReadByte() -ne 49) {{exit 125}}\n[Console]::OutputEncoding=[Text.Encoding]::UTF8\n$ErrorActionPreference='Stop'\n{raw}\nif ($LASTEXITCODE) {{exit $LASTEXITCODE}}");
        let encoded = base64::engine::general_purpose::STANDARD.encode(
            script
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>(),
        );
        cmd.current_dir(&root).args([
            "-NoLogo",
            "-NonInteractive",
            "-NoProfile",
            "-EncodedCommand",
            &encoded,
        ]);
    } else {
        cmd.current_dir(exe.parent().unwrap())
            .args(["--noprofile", "--norc", "-c", &gate, "vera"])
            .arg(dir.to_string_lossy().replace('\\', "/"))
            .arg(pattern)
            .env_clear()
            .env("PATH", exe.parent().unwrap())
            .env("LANG", "C.UTF-8");
    }
    cmd.creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for name in ["SystemRoot", "WINDIR"] {
        if let Some(value) = std::env::var_os(name) {
            cmd.env(name, value);
        }
    }
    if approved && !ps {
        for key in [
            "USERPROFILE",
            "LOCALAPPDATA",
            "APPDATA",
            "TEMP",
            "TMP",
            "COMSPEC",
            "PATHEXT",
            "ProgramFiles",
        ] {
            if let Some(v) = std::env::var_os(key) {
                cmd.env(key, v);
            }
        }
        if let Some(path) = std::env::var_os("PATH") {
            if let Ok(path) = std::env::join_paths(
                std::iter::once(exe.parent().unwrap().to_owned())
                    .chain(std::env::split_paths(&path)),
            ) {
                cmd.env("PATH", path);
            }
        }
    }
    super::code::platform::gated(
        cmd,
        stop,
        if approved { 24 } else { 8 },
        approved,
        |status, out, err| {
            let text = format!(
                "exit={}\n{}{}",
                status.code().unwrap_or(-1),
                String::from_utf8_lossy(out),
                String::from_utf8_lossy(err)
            );
            let mut end = text.len().min(1600);
            while !text.is_char_boundary(end) {
                end -= 1
            }
            let mut message = text[..end].to_owned();
            if end < text.len() {
                message.push_str("\n[вывод сокращён]")
            }
            if grep && status.code() == Some(1) {
                return ToolResult::ok("Совпадений нет.".into());
            }
            if status.success() {
                ToolResult::ok(message)
            } else {
                {
                    let mut result = ToolResult::error(
                        if ps {
                            "powershell_failed"
                        } else {
                            "bash_failed"
                        },
                        message,
                    );
                    result.started = true;
                    result
                }
            }
        },
    )
    .unwrap_or_else(|_| {
        ToolResult::error("shell_start", "Не удалось подтвердить выполнение команды.")
    })
}

#[cfg(not(windows))]
pub(crate) fn execute(_: serde_json::Value, _: &Path, _: bool, _: &AtomicBool) -> ToolResult {
    ToolResult::error("bash_missing", "Требуется Git for Windows.")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    #[test]
    fn inspect_real_workspace() {
        if executable().is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("sample.txt"), "VERA-155\n").unwrap();
        let run = |command: &str| {
            execute(
                serde_json::json!({"command":command}),
                dir.path(),
                false,
                &AtomicBool::new(false),
            )
        };
        for (command, value) in [
            ("ls", "sample.txt"),
            ("cat sample.txt", "VERA-155"),
            ("grep VERA sample.txt", "VERA-155"),
            ("wc -l sample.txt", "1"),
        ] {
            let result = run(command);
            assert!(
                result.message.contains(value),
                "{command} {}",
                result.message
            );
            assert_eq!(result.outcome, "ok");
        }
        std::fs::write(dir.path().join("two names.txt"), "HELLO").unwrap();
        assert!(run("cat \"two names.txt\"").message.contains("HELLO"));
        std::fs::write(dir.path().join("lines.txt"), "abc\nqwerty\nend").unwrap();
        assert!(run("sed -n '2,2p' lines.txt").message.ends_with("qwerty\n"));
        assert!(run("grep -rn qwerty .")
            .message
            .contains("lines.txt:2:qwerty"));
        assert!(parse("sed -n '1e touch x' lines.txt").is_none());
        for command in [
            "cat ../other",
            "ls /",
            "cat sample.txt;rm",
            "echo unsafe > unsafe",
            "cat sample.txt | sh",
            "ls -R /",
        ] {
            assert_eq!(run(command).outcome, "error", "{command}");
        }
        assert!(!dir.path().join("unsafe").exists());
    }
    #[test]
    #[cfg(windows)]
    fn powershell_runs_only_after_consent() {
        let dir = tempfile::tempdir().unwrap();
        let stop = AtomicBool::new(false);
        let args = serde_json::json!({"command":"Set-Content -LiteralPath test.txt -Value Vera; Get-Content test.txt"});
        let denied = shell(args.clone(), dir.path(), true, &stop, |_, _| false, true);
        assert_eq!(denied.error_code, Some("denied"));
        assert!(!dir.path().join("test.txt").exists());
        let result = shell(
            args,
            dir.path(),
            true,
            &stop,
            |_, c| c.starts_with("Windows PowerShell\n"),
            true,
        );
        assert_eq!(result.outcome, "ok", "{}", result.message);
        assert!(result.message.contains("Vera"));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("test.txt"))
                .unwrap()
                .trim(),
            "Vera"
        );
    }
    #[test]
    #[cfg(windows)]
    fn approved_pipeline_only_runs_after_consent() {
        if executable().is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let cmd = "printf 'abc' | wc -c";
        let args = serde_json::json!({"command":cmd});
        let stop = AtomicBool::new(false);
        let denied = run(args.clone(), dir.path(), true, &stop, |_, _| false);
        assert_eq!(denied.error_code, Some("denied"));
        let result = run(args, dir.path(), true, &stop, |p, c| {
            p == dir.path() && c == format!("Git Bash\n{cmd}")
        });
        assert_eq!(result.outcome, "ok", "{}", result.message);
        assert!(result.message.ends_with("3\n"), "{}", result.message);
    }
    #[test]
    #[cfg(windows)]
    fn approved_task_survives_ten_seconds_and_cancels_descendants() {
        if executable().is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let stop = AtomicBool::new(false);
        let command = |cmd: &str| {
            run(
                serde_json::json!({"command":cmd}),
                dir.path(),
                true,
                &stop,
                |_, _| true,
            )
        };
        let ok = command("sleep 11 && printf done");
        assert!(ok.message.ends_with("done"), "{}", ok.message);
        let start = std::time::Instant::now();
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(700));
                stop.store(true, Ordering::Release)
            });
            let interrupted = command("sleep 20 && printf unexpected");
            assert_eq!(
                interrupted.error_code,
                Some("runner_interrupted"),
                "{}",
                interrupted.message
            );
        });
        assert!(start.elapsed().as_secs() < 8);
    }

    #[test]
    fn reject_escapes() {
        let root = Path::new("C:\\workspace");
        for path in [
            "../secret",
            "/etc/passwd",
            "C:/tmp/file",
            "app\\..\\x",
            "a;rm",
            ".env",
            ".git/config",
            "x:stream",
            "$(whoami)",
            "NUL",
            "-R",
            "foo/*",
        ] {
            assert!(resolve(root, path).is_none(), "{path}")
        }
        assert!(resolve(root, "./src/main.rs").is_some());
        assert!(parse("cat a | sh").is_none());
    }
}
