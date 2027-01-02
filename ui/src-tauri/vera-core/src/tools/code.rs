use super::{
    local_path::{end_quote, local_path, open_local, quoted_literal, same_path},
    ToolResult,
};
use serde_json::{json, Value};
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_SOURCE: u64 = 64 * 1024;
const MAX_OUTPUT: usize = 6000;

#[derive(Clone)]
pub struct CodeRuntime {
    pub executable: PathBuf,
}

pub(crate) struct Request {
    path: String,
    run: bool,
}

impl Request {
    pub fn parse(raw: &str) -> Option<Self> {
        let text = raw.trim();
        let at = text.find(|ch| end_quote(ch).is_some())?;
        let run = match text[..at].trim_end().to_lowercase().as_str() {
            "запусти код" | "запусти исходник" | "выполни python-файл" | "run source" | "run python file" | "run python script" => {
                true
            }
            "проверь синтаксис" | "проверь синтаксис файла" | "check syntax" | "check file syntax" => {
                false
            }
            _ => return None,
        };
        let (path, tail) = quoted_literal(&text[at..])?;
        matches!(tail.trim(), "" | ".").then(|| Self {
            path: path.into(),
            run,
        })
    }

    pub fn name(&self) -> &'static str {
        if self.run {
            "run_source"
        } else {
            "check_source"
        }
    }

    pub fn arguments(&self) -> Value {
        json!({"path": self.path})
    }

    pub fn execute(
        &self,
        runtime: Option<&CodeRuntime>,
        workspace: Option<&Path>,
        stop: &AtomicBool,
        profile: &Path,
    ) -> ToolResult {
        let Some(workspace) = workspace.and_then(Path::to_str).and_then(local_path) else {
            return ToolResult::needs_input(
                "workspace_required",
                "Выберите папку проекта с исходным файлом.".into(),
            );
        };
        let workspace = Path::new(&workspace);
        let path = Path::new(&self.path);
        let candidate =
            if path.file_name().and_then(|part| part.to_str()) == Some(self.path.as_str()) {
                workspace.join(path)
            } else {
                path.to_owned()
            };
        let candidate = candidate.to_str().and_then(local_path);
        let Some(candidate) = candidate.filter(|target| {
            Path::new(target)
                .parent()
                .and_then(Path::to_str)
                .zip(workspace.to_str())
                .is_some_and(|(path, scope)| same_path(path, scope))
                && Path::new(target)
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("py"))
        }) else {
            return ToolResult::error(
                "source_outside_workspace",
                "Укажите Python-файл в выбранной папке проекта.",
            );
        };
        let unavailable = || {
            ToolResult::error(
                "source_unavailable",
                "Не удалось открыть выбранный Python-файл.",
            )
        };
        let Ok(file) = open_local(&candidate, true) else {
            return unavailable();
        };
        if !file.metadata().is_ok_and(|metadata| metadata.is_file()) {
            return unavailable();
        }
        let mut bytes = Vec::new();
        if file.take(MAX_SOURCE + 1).read_to_end(&mut bytes).is_err() {
            return unavailable();
        }
        if bytes.is_empty() || bytes.len() as u64 > MAX_SOURCE {
            return ToolResult::error(
                "source_limit",
                "Поддерживается непустой Python-файл размером до 64 КиБ.",
            );
        }
        let Some(runtime) = runtime else {
            return ToolResult::error(
                "interpreter_missing",
                "Локальный интерпретатор Python недоступен.",
            );
        };
        if stop.load(Ordering::Acquire) {
            return ToolResult::error("cancelled", "Запуск интерпретатора отменён.");
        }
        platform::execute(runtime, profile, &bytes, self.run, stop)
    }
}

#[cfg(windows)]
pub(super) mod platform {
    use super::*;
    use std::{
        io::{self, Write},
        os::windows::{
            io::{AsRawHandle, FromRawHandle, OwnedHandle},
            process::CommandExt,
        },
        process::{Child, Command, ExitStatus, Stdio},
        thread,
        time::{Duration, Instant},
    };
    use windows_sys::Win32::System::{JobObjects::*, Threading::CREATE_NO_WINDOW};

    const GATE: &str = r#"
import runpy, sys
if sys.stdin.buffer.read(1) != b'1':
    raise SystemExit(2)
operation, path = sys.argv[1:]
sys.argv = [path]
if operation == 'run':
    runpy.run_path(path, run_name='__main__')
else:
    with open(path, 'rb') as source:
        compile(source.read(), path, 'exec')
"#;

    pub(crate) struct Job(OwnedHandle);
    impl Job {
        pub(crate) fn new(processes: u32, long_running: bool) -> io::Result<Self> {
            let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Self(unsafe { OwnedHandle::from_raw_handle(handle) });
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
                | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
                | JOB_OBJECT_LIMIT_PROCESS_MEMORY;
            limits.BasicLimitInformation.ActiveProcessLimit = processes;
            limits.ProcessMemoryLimit = if long_running { 512 } else { 128 } * 1024 * 1024;
            if long_running {
                limits.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_JOB_MEMORY;
                limits.JobMemoryLimit = 1024 * 1024 * 1024;
            }
            if unsafe {
                SetInformationJobObject(
                    handle,
                    JobObjectExtendedLimitInformation,
                    (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    std::mem::size_of_val(&limits) as u32,
                )
            } == 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(job)
        }
        // Match only an IPv4 loopback listener owned by this Job, never another
        // process which happens to use a requested port.
        pub(crate) fn owns_port(&self, port: u16) -> bool {
            use windows_sys::Win32::{
                NetworkManagement::IpHelper::*,
                System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
            };
            let mut table = vec![0u32; 1024];
            let mut len = 4096u32;
            for _ in 0..2 {
                let rc = unsafe {
                    GetExtendedTcpTable(
                        table.as_mut_ptr().cast(),
                        &mut len,
                        0,
                        2,
                        TCP_TABLE_OWNER_PID_LISTENER,
                        0,
                    )
                };
                if rc == 122 && len <= 1024 * 1024 {
                    table.resize((len as usize).div_ceil(4), 0);
                    continue;
                }
                if rc != 0 {
                    return false;
                }
                for data in table[1..]
                    .chunks_exact(std::mem::size_of::<MIB_TCPROW_OWNER_PID>() / 4)
                    .take(table[0] as usize)
                {
                    // MIB_TCPROW_OWNER_PID is a C structure made up of six DWORDs.
                    let row = unsafe {
                        std::ptr::read_unaligned(data.as_ptr().cast::<MIB_TCPROW_OWNER_PID>())
                    };
                    if row.dwLocalAddr.to_ne_bytes() != [127, 0, 0, 1]
                        || u16::from_be(row.dwLocalPort as u16) != port
                    {
                        continue;
                    }
                    let process = unsafe {
                        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, row.dwOwningPid)
                    };
                    if process.is_null() {
                        return false;
                    }
                    let handle = unsafe { OwnedHandle::from_raw_handle(process) };
                    let mut member = 0;
                    return unsafe {
                        IsProcessInJob(handle.as_raw_handle(), self.0.as_raw_handle(), &mut member)
                    } != 0
                        && member != 0;
                }
                break;
            }
            false
        }
        pub(crate) fn assign(&self, child: &Child) -> io::Result<()> {
            if unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), child.as_raw_handle()) }
                == 0
            {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        }
    }
    pub(super) fn execute(
        runtime: &CodeRuntime,
        profile: &Path,
        bytes: &[u8],
        run: bool,
        stop: &AtomicBool,
    ) -> ToolResult {
        execute_process(runtime, profile, bytes, run, stop).unwrap_or_else(|_| {
            ToolResult::error(
                "runner_unavailable",
                "Не удалось подготовить изолированный процесс интерпретатора.",
            )
        })
    }

    fn execute_process(
        runtime: &CodeRuntime,
        profile: &Path,
        bytes: &[u8],
        run: bool,
        stop: &AtomicBool,
    ) -> io::Result<ToolResult> {
        let scratch = tempfile::tempdir_in(profile)?;
        let file = scratch.path().join("source.py");
        std::fs::write(&file, bytes)?;
        let operation = if run { "run" } else { "check" };
        let mut command = Command::new(&runtime.executable);
        command
            .args(["-I", "-S", "-B", "-X", "utf8", "-c", GATE, operation])
            .arg(&file)
            .env_clear()
            .current_dir(scratch.path())
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for key in ["SYSTEMROOT", "WINDIR"] {
            if let Some(value) = std::env::var_os(key) {
                command.env(key, value);
            }
        }
        for key in ["TEMP", "TMP", "USERPROFILE", "APPDATA", "LOCALAPPDATA"] {
            command.env(key, scratch.path());
        }
        gated(command, stop, 1, false, |status, out, err| {
            report(status, out, err, run)
        })
    }

    pub(crate) fn gated(
        mut command: Command,
        stop: &AtomicBool,
        processes: u32,
        long_running: bool,
        report: impl FnOnce(ExitStatus, &[u8], &[u8]) -> ToolResult,
    ) -> io::Result<ToolResult> {
        let job = Job::new(processes, long_running)?;
        let mut child = command.spawn()?;
        let mut input = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("stdin missing"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("stdout missing"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| io::Error::other("stderr missing"))?;
        if job.assign(&child).is_err() || stop.load(Ordering::Acquire) {
            drop(input);
            let _ = child.kill();
            let _ = child.wait();
            if stop.load(Ordering::Acquire) { return Ok(ToolResult::error("cancelled", "Отменено до запуска.")); }
            return Ok(ToolResult::error(
                "runner_not_started",
                "Интерпретатор не получил разрешение выполнить исходный файл.",
            ));
        }
        let (status, stdout, stderr) = thread::scope(|scope| {
            let output = scope.spawn(|| bounded(stdout));
            let errors = scope.spawn(|| bounded(stderr));
            let status = if input.write_all(b"1").is_ok() {
                drop(input);
                wait(&mut child, stop, if long_running { 300 } else { 10 })
            } else {
                drop(input);
                Err(io::Error::other("start gate failed"))
            };
            drop(job);
            let _ = child.wait();
            (
                status,
                output.join().unwrap_or_default(),
                errors.join().unwrap_or_default(),
            )
        });
        Ok(match status {
            Ok(Wait::Exited(status)) => report(status, &stdout, &stderr),
            Ok(Wait::Cancelled) => ToolResult::partial("runner_cancelled",
                "Процесс остановлен пользователем. Уже внесённые изменения могут сохраниться.".into()),
            Ok(Wait::TimedOut) => ToolResult::partial("runner_timeout",
                "Время выполнения истекло. Процесс остановлен, но уже внесённые изменения могут сохраниться.".into()),
            Err(_) => ToolResult::partial("runner_unknown", "Не удалось подтвердить исход выполнения исходного файла.".into()),
        })
    }

    enum Wait { Exited(ExitStatus), Cancelled, TimedOut }

    fn wait(child: &mut Child, stop: &AtomicBool, seconds: u64) -> io::Result<Wait> {
        let deadline = Instant::now() + Duration::from_secs(seconds);
        loop {
            if let Some(status) = child.try_wait()? {
                return Ok(Wait::Exited(status));
            }
            if stop.load(Ordering::Acquire) { return Ok(Wait::Cancelled); }
            if Instant::now() >= deadline { return Ok(Wait::TimedOut); }
            thread::sleep(Duration::from_millis(25));
        }
    }

    fn bounded(mut stream: impl Read) -> Vec<u8> {
        let mut output = Vec::new();
        let mut buffer = [0; 4096];
        while let Ok(size) = stream.read(&mut buffer) {
            if size == 0 {
                break;
            }
            let remaining = (MAX_OUTPUT + 1) - output.len();
            output.extend_from_slice(&buffer[..remaining.min(size)]);
        }
        output
    }

    fn report(status: ExitStatus, stdout: &[u8], stderr: &[u8], run: bool) -> ToolResult {
        let mut message = if status.success() {
            if run {
                "Python-файл выполнен."
            } else {
                "Синтаксис Python корректен."
            }
            .to_owned()
        } else {
            format!("Python завершился с кодом {}.", status.code().unwrap_or(-1))
        };
        for (prefix, output) in [("", stdout), ("stderr: ", stderr)] {
            if !output.is_empty() {
                let text = String::from_utf8_lossy(&output[..output.len().min(MAX_OUTPUT)]);
                message.push_str(&format!("\n{prefix}{}", text.trim()));
            }
        }
        if stdout.len() > MAX_OUTPUT || stderr.len() > MAX_OUTPUT {
            ToolResult::partial("runner_output_limit", format!("{message}\nВывод сокращён."))
        } else if status.success() {
            ToolResult::ok(message)
        } else {
            let mut result = ToolResult::error("process_failed", message);
            result.started = true;
            result
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;
    pub(super) fn execute(
        _: &CodeRuntime,
        _: &Path,
        _: &[u8],
        _: bool,
        _: &AtomicBool,
    ) -> ToolResult {
        ToolResult::error(
            "windows_required",
            "Запуск через ограниченный процесс доступен в Windows.",
        )
    }
}
