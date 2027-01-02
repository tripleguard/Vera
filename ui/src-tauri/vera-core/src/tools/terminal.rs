//! One lazy, project- and chat-bound Windows PowerShell. No input is shared with the UI terminal.
use super::ToolResult;
#[cfg(test)]
use crate::background::Inbox;
use crate::background::Signal;
use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};
#[cfg(windows)]
pub use win::{server_port, Manager};
#[cfg(not(windows))]
pub fn server_port(_: Option<&str>) -> Option<u16> {
    None
}
#[cfg(not(windows))]
#[derive(Default)]
pub struct Manager;
#[cfg(not(windows))]
impl Manager {
    pub fn close(&self, _: &str) {}
    pub fn server(&self, _: &str, _: &Path, _: u16, _: &AtomicBool) -> Option<String> {
        None
    }
    pub fn execute(
        self: &Arc<Self>,
        _: &str,
        _: &Path,
        _: serde_json::Value,
        _: Arc<AtomicBool>,
        _: bool,
        _: Signal,
    ) -> ToolResult {
        ToolResult::error("unsupported", "Нужна Windows.")
    }
}
#[cfg(windows)]
mod win {
    use super::*;
    use crate::tools::{shell, code::platform::Job, local_path};
    use base64::Engine;
    use std::{
        io::{Read, Write},
        os::windows::process::CommandExt,
        path::PathBuf,
        process::{ChildStdin, Command, Stdio},
        sync::{atomic::Ordering, Condvar, Mutex},
        thread,
        time::{Duration, Instant},
    };
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
    struct Grant {
        owner: std::sync::Weak<Job>,
        session: String,
        port: u16,
    }
    static LIVE: Mutex<Option<Grant>> = Mutex::new(None);
    pub fn server_port(session: Option<&str>) -> Option<u16> {
        let (port, job) = {
            let guard = LIVE.lock().ok()?;
            let grant = guard.as_ref()?;
            if session.is_some_and(|s| s != grant.session) {
                return None;
            }
            (grant.port, grant.owner.upgrade()?)
        };
        job.owns_port(port).then_some(port)
    }
    #[derive(Default)]
    pub struct Manager(Mutex<Option<Shell>>);
    struct Shell {
        id: String,
        root: PathBuf,
        key: String,
        input: ChildStdin,
        _job: Arc<Job>,
        log: Arc<Log>,
        last: Instant,
        stop: Arc<AtomicBool>,
    }
    #[derive(Default)]
    struct Log(Mutex<Output>, Condvar);
    #[derive(Default)]
    struct Output {
        buf: Vec<u8>,
        finished: Option<bool>,
        closed: bool,
        watch: Option<(Signal, String)>,
    }
    impl Output {
        fn complete(&mut self) {
            if let Some((signal, project)) = self.watch.take() {
                signal.finish(&project, self.finished, &self.buf);
            }
        }
    }
    const SCRIPT: &str = r#"
[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
$ProgressPreference='SilentlyContinue'
while ($null -ne ($veraLine=[Console]::ReadLine())) {
 $global:LASTEXITCODE=0
 $ErrorActionPreference='Stop'
 try {
  . ([ScriptBlock]::Create([Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($veraLine)))) 2>&1 | Out-Default
  $veraOK=$? -and ($LASTEXITCODE -eq 0)
 } catch { [Console]::WriteLine($_.Exception.Message); $veraOK=$false }
 [Console]::WriteLine('VERA_MARK'+[int]$veraOK)
}
"#;
    impl Log {
        fn pump(self: Arc<Self>, mut reader: impl Read, marker: String) {
            let mut part = [0u8; 2048];
            while let Ok(n) = reader.read(&mut part) {
                if n == 0 {
                    break;
                }
                let mut o = self.0.lock().unwrap();
                o.buf.extend_from_slice(&part[..n]);
                if o.buf.len() > 8192 {
                    let drop = o.buf.len() - 8192;
                    o.buf.drain(..drop);
                }
                if !marker.is_empty() {
                    if let Some(i) = o
                        .buf
                        .windows(marker.len() + 1)
                        .rposition(|w| w.starts_with(marker.as_bytes()))
                    {
                        o.finished = Some(o.buf[i + marker.len()] == b'1');
                        o.buf.truncate(i);
                        o.complete();
                        self.1.notify_all();
                    }
                }
            }
            if !marker.is_empty() {
                let mut o = self.0.lock().unwrap();
                o.closed = true;
                o.complete();
                self.1.notify_all()
            }
        }
        fn report(
            &self,
            wait: Duration,
            stop: &AtomicBool,
            watch: Option<(Signal, String)>,
        ) -> ToolResult {
            let deadline = Instant::now() + wait;
            let mut o = self.0.lock().unwrap();
            while !o.closed
                && o.finished.is_none()
                && !stop.load(Ordering::Acquire)
                && Instant::now() < deadline
            {
                o = self
                    .1
                    .wait_timeout(o, Duration::from_millis(100))
                    .unwrap()
                    .0;
            }
            if let Some((signal, project)) = watch.filter(|_| !stop.load(Ordering::Acquire)) {
                if !o.closed && o.finished.is_none() {
                    o.watch = Some((signal, project));
                } else if signal.sender.is_some() && o.finished == Some(true) {
                    signal.finish(&project, o.finished, &o.buf);
                }
            }
            let text = String::from_utf8_lossy(&o.buf[o.buf.len().saturating_sub(1800)..]);
            if stop.load(Ordering::Acquire) {
                return ToolResult::partial(
                    "runner_cancelled",
                    "Команда остановлена пользователем. Проверьте уже выполненные изменения.".into(),
                );
            }
            match o.finished {
                Some(true) => ToolResult::ok(format!("Готово.\n{text}")),
                Some(false) => ToolResult { started: true, ..ToolResult::error(
                    "powershell_failed", format!("Команда завершилась с ошибкой.\n{text}"),
                ) },
                None if o.closed => ToolResult::partial(
                    "runner_unknown",
                    format!("Терминал закрылся, исход неизвестен.\n{text}"),
                ),
                None => ToolResult::ok(format!(
                    "Процесс ещё выполняется. Итог не подтверждён.\n{text}"
                )),
            }
        }
    }
    impl Shell {
        fn create(id: &str, root: &Path, stop: Arc<AtomicBool>) -> std::io::Result<Self> {
            let _pins = local_path::pin_directory_tree(root)?;
            let exe =
                PathBuf::from(std::env::var_os("SystemRoot").ok_or(std::io::ErrorKind::NotFound)?)
                    .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
            let marker = uuid::Uuid::new_v4().simple().to_string();
            let script = SCRIPT.replace("VERA_MARK", &marker);
            let job = Job::new(24, true)?;
            let mut child = Command::new(exe)
                .current_dir(root)
                .args([
                    "-NonInteractive",
                    "-NoProfile",
                    "-NoLogo",
                    // On Windows PowerShell 5.1 -EncodedCommand serializes redirected
                    // warnings to CLIXML even with -OutputFormat Text. Only the fixed,
                    // generated-marker bootstrap is passed here. Actual approved commands
                    // remain base64 framed on stdin; they never become process arguments.
                    "-OutputFormat", "Text",
                    "-Command",
                    &script,
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()?;
            if let Err(e) = job.assign(&child) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
            let log = Arc::new(Log::default());
            let stdout = child.stdout.take().unwrap();
            let stderr = child.stderr.take().unwrap();
            let a = log.clone();
            let b = log.clone();
            thread::Builder::new().spawn(move || a.pump(stdout, marker))?;
            thread::Builder::new().spawn(move || b.pump(stderr, String::new()))?;
            Ok(Self {
                id: id.into(),
                root: root.into(),
                key: uuid::Uuid::new_v4().to_string(),
                input: child.stdin.take().unwrap(),
                _job: Arc::new(job),
                log,
                last: Instant::now(),
                stop,
            })
        }
    }
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Args {
        action: String,
        #[serde(default)]
        command: String,
    }
    impl Manager {
        pub fn server(
            &self,
            id: &str,
            root: &Path,
            port: u16,
            stop: &AtomicBool,
        ) -> Option<String> {
            if port < 1024 {
                return None;
            }
            let owner = {
                let slot = self.0.lock().unwrap();
                let shell = slot.as_ref().filter(|s| s.id == id && s.root == root)?;
                std::sync::Arc::downgrade(&shell._job)
            };
            for _ in 0..40 {
                if stop.load(Ordering::Acquire) {
                    return None;
                }
                if owner.upgrade()?.owns_port(port) {
                    *LIVE.lock().unwrap() = Some(Grant {
                        owner,
                        session: id.into(),
                        port,
                    });
                    return Some(format!("http://127.0.0.1:{port}/"));
                }
                thread::sleep(Duration::from_millis(150));
            }
            None
        }
        pub fn close(&self, id: &str) {
            let mut slot = self.0.lock().unwrap();
            if slot.as_ref().is_some_and(|s| s.id == id) {
                *slot = None
            }
        }
        pub fn execute(
            self: &Arc<Self>,
            id: &str,
            root: &Path,
            args: serde_json::Value,
            stop: Arc<AtomicBool>,
            background: bool,
            inbox: Signal,
        ) -> ToolResult {
            #[cfg(feature = "web-fixtures")]
            if inbox.sender.is_some() && std::env::var("VERA_SMOKE_FIXED_JOB").as_deref() == Ok("1")
            {
                // Use the real reader and process in isolated desktop tests. Discard
                // all submitted arguments. Only the constant test program is allowed.
                const FIXED:&str="Start-Sleep -Milliseconds 2400; Write-Output ('RESULT=' + (Get-Random -Minimum 10000 -Maximum 99999))";
                let fixture = serde_json::json!({"action":"start","command":FIXED});
                return self.run(
                    id,
                    root,
                    fixture,
                    stop,
                    background,
                    inbox,
                    |_, description| description.lines().last() == Some(FIXED),
                );
            }
            self.run(id, root, args, stop, background, inbox, shell::approve)
        }
        fn run(
            self: &Arc<Self>,
            id: &str,
            root: &Path,
            args: serde_json::Value,
            stop: Arc<AtomicBool>,
            background: bool,
            inbox: Signal,
            consent: impl FnOnce(&Path, &str) -> bool,
        ) -> ToolResult {
            let bad = || {
                ToolResult::error(
                    "project_input",
                    "Используй run, start, status или stop. Для запуска нужна одна команда.",
                )
            };
            let Ok(Args { action, command }) = serde_json::from_value(args) else {
                return bad();
            };
            let launch = matches!(action.as_str(), "run" | "start");
            if !launch && !matches!(action.as_str(), "status" | "stop")
                || launch == command.trim().is_empty()
                || command.len() > 512
                || command.chars().any(|c| {
                    c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
                })
                || action == "start" && !background
            {
                return bad();
            }
            if launch&&!consent(root,&format!("Постоянный PowerShell ({action}). Текущий каталог, переменные и функции могли измениться в предыдущих командах.\n{command}")){return ToolResult::error("denied","Команда отклонена.")}
            if stop.load(Ordering::Acquire) {
                return ToolResult::error("cancelled", "Отменено.");
            }
            let mut slot = self.0.lock().unwrap();
            if slot
                .as_ref()
                .is_some_and(|s| s.log.0.lock().unwrap().closed)
            {
                *slot = None;
            }
            if slot.as_ref().is_some_and(|s| s.id != id || s.root != root) {
                return ToolResult::error(
                    "terminal_busy",
                    "Сначала остановите терминал агента в исходном чате и папке.",
                );
            }
            if action == "stop" {
                *slot = None;
                return ToolResult::ok("Терминал агента остановлен.".into());
            }
            if slot.is_none() {
                if !launch {
                    return ToolResult::error("terminal_idle", "Терминал агента не запущен.");
                }
                let Ok(s) = Shell::create(id, root, stop.clone()) else {
                    return ToolResult::error("terminal_start", "Не удалось создать терминал.");
                };
                let key = s.key.clone();
                let weak = Arc::downgrade(self);
                if thread::Builder::new()
                    .spawn(move || loop {
                        thread::sleep(Duration::from_secs(1));
                        let Some(owner) = weak.upgrade() else { break };
                        let mut current = owner.0.lock().unwrap();
                        let Some(shell) = current.as_ref().filter(|s| s.key == key) else {
                            break;
                        };
                        // Do not mistake a quiet compiler for an idle shell.
                        if (shell.last.elapsed() >= Duration::from_secs(900)
                            && shell.log.0.lock().unwrap().finished.is_some())
                            || shell.last.elapsed() >= Duration::from_secs(3600)
                            || shell.stop.load(Ordering::Acquire)
                        {
                            *current = None;
                            break;
                        }
                    })
                    .is_err()
                {
                    return bad();
                }
                *slot = Some(s);
            } else if launch
                && slot
                    .as_ref()
                    .unwrap()
                    .log
                    .0
                    .lock()
                    .unwrap()
                    .finished
                    .is_none()
            {
                return ToolResult::error(
                    "terminal_busy",
                    "Предыдущая команда ещё работает. Проверь status.",
                );
            }
            let s = slot.as_mut().unwrap();
            s.last = Instant::now();
            if launch {
                if stop.load(Ordering::Acquire) {
                    return ToolResult::error("cancelled", "Отменено.");
                }
                s.stop = stop.clone();
                *s.log.0.lock().unwrap() = Output::default();
                let line = base64::engine::general_purpose::STANDARD.encode(command);
                if writeln!(s.input, "{line}").is_err() {
                    *slot = None;
                    return ToolResult::partial(
                        "runner_unknown",
                        "Потеряна связь с терминалом.".into(),
                    );
                }
            }
            let log = s.log.clone();
            drop(slot);
            let result = log.report(
                if action == "run" {
                    Duration::from_secs(300)
                } else {
                    Duration::from_millis(800)
                },
                &stop,
                (action == "start").then(|| {
                    (
                        inbox,
                        root.file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .chars()
                            .take(80)
                            .collect(),
                    )
                }),
            );
            if launch
                && (stop.load(Ordering::Acquire)
                    || action == "run" && log.0.lock().unwrap().finished.is_none())
            {
                self.close(id);
                if result.error_code == Some("runner_unknown") { return result; }
                return ToolResult::partial(
                    if stop.load(Ordering::Acquire) { "runner_cancelled" } else { "runner_timeout" },
                    "Терминал остановлен. Проверьте уже выполненные изменения; не повторяйте команду автоматически.".into(),
                );
            }
            result
        }
    }
    #[test]
    fn completion_before_watch_registration_is_delivered_once() {
        let log = Log::default();
        let inbox = Arc::new(Inbox::default());
        let (sender, mut receiver) = tokio::sync::oneshot::channel();
        {
            let mut out = log.0.lock().unwrap();
            out.finished = Some(true);
            out.buf.extend_from_slice(b"quick");
        }
        let quick = log.report(
            Duration::ZERO,
            &AtomicBool::new(false),
            Some((
                Signal {
                    inbox: inbox.clone(),
                    sender: Some(sender),
                },
                "sample".into(),
            )),
        );
        assert_eq!(quick.outcome, "ok");
        assert_eq!(receiver.try_recv().unwrap().as_deref(), Some("quick"));
        assert!(inbox.pop().is_none());
        assert!(log.0.lock().unwrap().watch.is_none());
    }
    #[test]
    fn state_is_scoped_and_background_can_be_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let m = Arc::new(Manager::default());
        let inbox = Arc::new(Inbox::default());
        let call = |id: &str, a: &str, c: &str| {
            m.run(
                id,
                dir.path(),
                serde_json::json!({"action":a,"command":c}),
                Arc::new(AtomicBool::new(false)),
                true,
                inbox.clone().into(),
                |_, _| true,
            )
        };
        let denied = m.run("a",dir.path(),serde_json::json!({"action":"start","command":"Start-Process powershell"}),
            Arc::new(AtomicBool::new(false)),true,inbox.clone().into(),|_,_| false);
        assert_eq!(denied.error_code,Some("denied"));
        assert!(m.0.lock().unwrap().is_none(),"denial cannot spawn a shell");
        assert_eq!(call("a", "run", "$value=40").outcome, "ok");
        let text = call("a", "run", "Write-Progress 'busy' -PercentComplete 10; Write-Warning 'WARN123'; Write-Output 'OUT123'");
        assert_eq!(text.outcome,"ok");
        assert!(text.message.contains("WARN123") && text.message.contains("OUT123") && !text.message.contains("#< CLIXML"),"{}",text.message);
        let err=call("a","run","Write-Error 'ERR123'");
        assert_eq!(err.error_code,Some("powershell_failed"));
        assert!(err.message.contains("ERR123") && !err.message.contains("#< CLIXML"),"{}",err.message);
        assert_eq!(
            call("b", "run", "$value=0").error_code,
            Some("terminal_busy")
        );
        let r = call("a", "run", "Write-Output ($value+2)");
        assert!(r.message.contains("42"), "{}", r.message);
        assert_eq!(
            call("a", "run", "throw 'failed'").error_code,
            Some("powershell_failed")
        );
        std::fs::write(dir.path().join("sample.rs"), "fn main() {}").unwrap();
        assert!(call(
            "a",
            "start",
            "Start-Sleep -Milliseconds 1100; rustc sample.rs -o sample.exe; Write-Output 'built'"
        )
        .message
        .contains("выполняется"));
        assert!(inbox.pop().is_none());
        let completion = (0..300)
            .find_map(|_| {
                std::thread::sleep(std::time::Duration::from_millis(50));
                inbox.pop()
            })
            .expect("compile completion");
        assert!(completion.1.contains("успешно"), "{}", completion.1);
        assert!(dir.path().join("sample.exe").is_file());
        assert!(call("a", "status", "").message.contains("built"));
        assert!(inbox.pop().is_none());
        assert!(call("a", "start", "Start-Sleep -Seconds 15")
            .message
            .contains("выполняется"));
        assert_eq!(call("a", "stop", "").outcome, "ok");
        assert_eq!(call("a", "status", "").error_code, Some("terminal_idle"));
        let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = socket.local_addr().unwrap().port();
        drop(socket);
        let cmd=format!("$tcp=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,{port}); $tcp.Start(); Start-Sleep 20");
        let start = call("a", "start", &cmd);
        assert_eq!(start.outcome, "ok", "{}", start.message);
        assert!(m
            .server("a", dir.path(), port, &AtomicBool::new(false))
            .is_some());
        assert_eq!(server_port(Some("a")), Some(port));
        assert_eq!(server_port(Some("b")), None);
        m.close("a");
        assert_eq!(server_port(None), None);
    }
}
