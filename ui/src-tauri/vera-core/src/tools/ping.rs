use super::ToolResult;
use std::sync::atomic::{AtomicBool, Ordering};

// Only the previous explicit ping in this chat can supply an omitted host.
pub(crate) fn request(text: &str, previous: Option<&str>) -> Option<Option<String>> {
    let host = parse(text)?;
    Some(host.or_else(|| previous.and_then(parse).flatten()))
}

fn parse(text: &str) -> Option<Option<String>> {
    let lower = text.trim().trim_end_matches(['.', '!']).to_lowercase();
    let mut parts = lower
        .split_whitespace()
        .map(|s| s.trim_matches(','))
        .peekable();
    if matches!(parts.peek(), Some(&"вера")) {
        parts.next();
    }
    while matches!(parts.peek(), Some(&("ну" | "пожалуйста" | "давай"))) {
        parts.next();
    }
    let mut command = parts.collect::<Vec<_>>();
    for qualifier in [["через", "терминал"], ["в", "терминале"], ["через", "cmd"]]
    {
        if command.starts_with(&qualifier) {
            command.drain(..2);
        }
        if command.ends_with(&qualifier) {
            command.truncate(command.len() - 2);
        }
    }
    let mut args = command.as_slice();
    if let ["выполни" | "запусти" | "проверь" | "сделай", rest @ ..] = args
    {
        args = rest;
    }
    let ["ping" | "пинг" | "пингани" | "пингануть" | "пропингуй" | "пингуй", rest @ ..] = args
    else {
        return None;
    };
    let rest = match rest {
        ["сайт" | "хост" | "домен" | "до", rest @ ..] => rest,
        _ => rest,
    };
    let host = match rest {
        [] | ["его"] | ["ещё", "раз"] => return Some(None),
        ["гугл" | "гугла" | "google"] => "google.com",
        ["яндекс" | "яндекса" | "yandex"] => "yandex.ru",
        [host] => *host,
        _ => return None,
    };
    if host.parse::<std::net::IpAddr>().is_ok() || host == "localhost" {
        return Some(Some(host.to_owned()));
    }
    if host.len() > 253
        || !host.contains('.')
        || !host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
    {
        return None;
    }
    Some(Some(host.to_owned()))
}

pub(crate) fn execute(host: &str, stop: &AtomicBool, fixture: bool) -> ToolResult {
    if stop.load(Ordering::Acquire) {
        return ToolResult::error("cancelled", "Проверка отменена.");
    }
    if cfg!(feature = "web-fixtures") && fixture {
        return ToolResult::ok(format!("Стенд Windows: ping {host}"));
    }
    #[cfg(windows)]
    {
        run(host, stop)
            .unwrap_or_else(|_| ToolResult::error("ping_failed", "Не удалось выполнить ping.exe."))
    }
    #[cfg(not(windows))]
    {
        ToolResult::error("unsupported", "Требуется Windows.")
    }
}

#[cfg(windows)]
fn run(host: &str, stop: &AtomicBool) -> std::io::Result<ToolResult> {
    use std::{
        os::windows::process::CommandExt,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
    let mut child = Command::new(super::system::system_directory()?.join("ping.exe"))
        .args(["-n", "3", "-w", "1000", host])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let start = Instant::now();
    loop {
        if stop.load(Ordering::Acquire) || start.elapsed() >= Duration::from_secs(10) {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(ToolResult::error(
                "ping_stopped",
                "Проверка прервана или истекло время ожидания.",
            ));
        }
        if child.try_wait()?.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    let out = child.wait_with_output()?;
    let bytes = if out.stdout.is_empty() {
        &out.stderr
    } else {
        &out.stdout
    };
    let text = std::str::from_utf8(bytes)
        .map(std::borrow::Cow::Borrowed)
        .unwrap_or_else(|_| encoding_rs::IBM866.decode(bytes).0);
    let summary = format!("ping {host}\n\n{}", text.trim());
    Ok(if out.status.success() {
        ToolResult::ok(summary)
    } else {
        ToolResult::error("ping_failed", summary)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ping_host_is_explicit_and_never_a_shell_expression() {
        for (text, host) in [
            ("пингани гугл", "google.com"),
            ("ping ::1", "::1"),
            ("через терминал пропингуй example.org", "example.org"),
            ("проверь пинг до 127.0.0.1", "127.0.0.1"),
        ] {
            assert_eq!(request(text, None).unwrap().as_deref(), Some(host));
        }
        let follow = "ну через терминал пингани";
        assert_eq!(
            request(follow, Some("пингани гугл")).unwrap().as_deref(),
            Some("google.com")
        );
        assert_eq!(request(follow, Some("напиши код")), Some(None));
        for text in [
            "не пингани гугл",
            "«ping example.org»",
            "напиши скрипт ping google.com",
            "ping -t",
            "ping -x.local",
            "ping a.b&whoami",
            "ping a.b && echo foo",
            "как пингануть гугл?",
        ] {
            assert_eq!(request(text, None), None, "{text}");
        }
    }
}
