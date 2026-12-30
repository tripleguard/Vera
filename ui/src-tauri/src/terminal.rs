use crate::{conpty::PseudoConsole, Desktop};
use serde::{Deserialize, Serialize};
use std::{
    env,
    io::{Read, Write},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Condvar, Mutex,
    },
    thread,
    time::Duration,
};
use tauri::{ipc::Channel, AppHandle, Manager, WebviewWindow};
use windows_sys::Win32::System::Console::COORD;

const MAX_PENDING: usize = 256 * 1024;
const INPUT_LIMIT: usize = 64 * 1024;

#[derive(Clone, Copy, Deserialize)]
pub struct Size {
    cols: u16,
    rows: u16,
}

impl Size {
    fn coord(self) -> COORD {
        COORD {
            X: self.cols.clamp(2, 500) as i16,
            Y: self.rows.clamp(2, 300) as i16,
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "kebab-case")]
pub enum Control {
    Input(String),
    Resize(Size),
    Ack(usize),
    Clear,
    Stop,
}

#[derive(Serialize)]
#[serde(tag = "type", content = "value", rename_all = "kebab-case")]
pub enum Event {
    Output(String),
    Cleared(bool),
    Exit(u32),
}

#[derive(Default)]
struct Flow {
    pending: Mutex<usize>,
    available: Condvar,
    stopped: AtomicBool,
}

impl Flow {
    fn send(&self, text: String, emit: &mut impl FnMut(Event) -> bool) {
        let mut pending = self.pending.lock().unwrap();
        while *pending >= MAX_PENDING && !self.stopped.load(Ordering::Acquire) {
            pending = self.available.wait(pending).unwrap();
        }
        if self.stopped.load(Ordering::Acquire) {
            return;
        }
        *pending += text.encode_utf16().count();
        drop(pending);
        if !emit(Event::Output(text)) {
            self.stop();
        }
    }

    fn ack(&self, count: usize) {
        let mut pending = self.pending.lock().unwrap();
        *pending = pending.saturating_sub(count);
        self.available.notify_one();
    }

    fn stop(&self) {
        let _guard = self.pending.lock().unwrap();
        self.stopped.store(true, Ordering::Release);
        self.available.notify_all();
    }
}

#[derive(Debug, PartialEq)]
enum InputEnd {
    Stopped,
    Disconnected,
}

fn forward_input(
    input: &mpsc::SyncSender<String>,
    mut data: String,
    stopped: impl Fn() -> bool,
) -> Result<(), InputEnd> {
    loop {
        if stopped() {
            return Err(InputEnd::Stopped);
        }
        match input.try_send(data) {
            Ok(()) => return Ok(()),
            Err(mpsc::TrySendError::Disconnected(_)) => return Err(InputEnd::Disconnected),
            Err(mpsc::TrySendError::Full(pending)) => {
                data = pending;
                thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

fn read_output(mut reader: impl Read, flow: &Flow, mut emit: impl FnMut(Event) -> bool) {
    let mut buffer = [0u8; 8192];
    let mut offset = 0;
    loop {
        let n = match reader.read(&mut buffer[offset..]) {
            Ok(0) => break,
            Ok(n) => n + offset,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        // Retain at most three bytes of an incomplete UTF-8 sequence for the next read.
        let end = (n.saturating_sub(3)..n)
            .rev()
            .find(|&i| buffer[i] & 0b1100_0000 != 0b1000_0000)
            .filter(|&i| {
                std::str::from_utf8(&buffer[i..n]).is_err_and(|error| error.error_len().is_none())
            })
            .unwrap_or(n);
        offset = n - end;
        if end != 0 {
            flow.send(
                String::from_utf8_lossy(&buffer[..end]).into_owned(),
                &mut emit,
            );
        }
        buffer.copy_within(end..n, 0);
    }
    if offset != 0 {
        flow.send(
            String::from_utf8_lossy(&buffer[..offset]).into_owned(),
            &mut emit,
        );
    }
}

pub struct Session {
    id: u32,
    control: mpsc::SyncSender<Control>,
    flow: Arc<Flow>,
    ended: Arc<AtomicBool>,
}

impl Session {
    fn start(
        id: u32,
        directory: PathBuf,
        cwd: PathBuf,
        size: Size,
        emit: impl Fn(Event) -> bool + Clone + Send + 'static,
    ) -> std::io::Result<Self> {
        let (console, mut reader, mut writer) = PseudoConsole::open(&directory, size.coord())?;
        let shell = match console.spawn(&cwd) {
            Ok(shell) => shell,
            Err(error) => {
                let drain = thread::spawn(move || {
                    let _ = std::io::copy(&mut reader, &mut std::io::sink());
                });
                drop(console);
                let _ = drain.join();
                return Err(error);
            }
        };
        let (control, requests) = mpsc::sync_channel(32);
        let (input, keys) = mpsc::sync_channel::<String>(32);
        let flow = Arc::new(Flow::default());
        let ended = Arc::new(AtomicBool::new(false));
        let read_flow = flow.clone();
        let read_emit = emit.clone();
        let read_worker = thread::spawn(move || read_output(reader, &read_flow, read_emit));
        let write_worker = thread::spawn(move || {
            while let Ok(data) = keys.recv() {
                if writer.write_all(data.as_bytes()).is_err() {
                    break;
                }
            }
        });
        let active_flow = flow.clone();
        let active_ended = ended.clone();
        thread::spawn(move || {
            let code = loop {
                if active_flow.stopped.load(Ordering::Acquire) {
                    break None;
                }
                if let Some(code) = shell.exit_code() {
                    break Some(code);
                }
                match requests.recv_timeout(Duration::from_millis(50)) {
                    Ok(Control::Input(data)) => {
                        match forward_input(&input, data, || {
                            active_flow.stopped.load(Ordering::Acquire)
                                || shell.exit_code().is_some()
                        }) {
                            Ok(()) => {}
                            Err(InputEnd::Stopped) => continue,
                            Err(InputEnd::Disconnected) => {
                                active_flow.stop();
                                break Some(1);
                            }
                        }
                    }
                    Ok(Control::Resize(size)) => {
                        let _ = console.resize(size.coord());
                    }
                    Ok(Control::Clear) => {
                        emit(Event::Cleared(console.clear().is_ok()));
                    }
                    Ok(Control::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break None,
                    _ => {}
                }
            };
            if code.is_none() {
                active_flow.stop();
            }
            drop(input);
            drop(shell);
            drop(console);
            let _ = read_worker.join();
            let _ = write_worker.join();
            active_ended.store(true, Ordering::Release);
            if let Some(code) = code {
                emit(Event::Exit(code));
            }
        });
        Ok(Self {
            id,
            control,
            flow,
            ended,
        })
    }

    fn control(&self, request: Control) -> Result<(), String> {
        match request {
            Control::Ack(count) => self.flow.ack(count),
            Control::Stop => self.flow.stop(),
            Control::Input(ref data) if data.len() > INPUT_LIMIT => {
                return Err("Слишком большой ввод в CMD".into())
            }
            other => self.control.try_send(other).map_err(|e| match e {
                mpsc::TrySendError::Full(_) => "terminal_busy",
                mpsc::TrySendError::Disconnected(_) => "terminal_closed",
            })?,
        }
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.flow.stop();
    }
}

fn root(app: &AppHandle) -> PathBuf {
    env::var_os("SystemDrive")
        .map(|mut drive| {
            drive.push("\\");
            PathBuf::from(drive)
        })
        .filter(|path| path.is_dir())
        .or_else(|| app.path().home_dir().ok())
        .unwrap_or_else(|| "C:\\".into())
}

fn library_dir() -> std::io::Result<PathBuf> {
    if cfg!(debug_assertions) {
        return PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../build/conpty/x64")
            .canonicalize();
    }
    Ok(env::current_exe()?
        .parent()
        .unwrap()
        .join("resources/conpty"))
}

#[tauri::command]
pub async fn terminal_start(
    app: AppHandle,
    window: WebviewWindow,
    id: u32,
    size: Size,
    directory: Option<PathBuf>,
    output: Channel<Event>,
) -> Result<(), String> {
    crate::chat_only(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        let cwd = match directory {
            // Pass the path to CreateProcess, never a command to a live shell.
            Some(path) => crate::files::folder_browser::cmd_cwd(path)?,
            None => root(&app),
        };
        let state = app.state::<Desktop>();
        let mut current = state.terminal.lock().unwrap();
        if current
            .as_ref()
            .is_some_and(|term| term.id == id && !term.ended.load(Ordering::Acquire))
        {
            return Err("Сеанс CMD уже запущен".into());
        }
        current.take();
        *current = Some(
            Session::start(
                id,
                library_dir().map_err(|e| e.to_string())?,
                cwd,
                size,
                move |event| output.send(event).is_ok(),
            )
            .map_err(|e| e.to_string())?,
        );
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn terminal_control(
    app: AppHandle,
    window: WebviewWindow,
    id: u32,
    action: Control,
) -> Result<(), String> {
    crate::chat_only(&window)?;
    let state = app.state::<Desktop>();
    if let Some(session) = state
        .terminal
        .lock()
        .unwrap()
        .as_ref()
        .filter(|term| term.id == id)
    {
        if session.ended.load(Ordering::Acquire)
            && matches!(action, Control::Clear | Control::Input(_))
        {
            return Err("terminal_closed".into());
        }
        session.control(action)?;
    } else if matches!(action, Control::Clear | Control::Input(_)) {
        return Err("terminal_closed".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn backpressure_preserves_order_and_can_stop() {
        let (tx, rx) = mpsc::sync_channel(1);
        let flow = Flow::default();
        let data: Vec<_> = (0..128)
            .map(|i| format!("Привет🌐-{i}"))
            .chain(["я".repeat(INPUT_LIMIT / 2)])
            .collect();
        let expected = data.concat();
        let reader = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            rx.into_iter().collect::<Vec<String>>().concat()
        });
        for part in data {
            assert!(forward_input(&tx, part, || false).is_ok());
        }
        drop(tx);
        assert_eq!(reader.join().unwrap(), expected);
        let (tx, rx) = mpsc::sync_channel(1);
        tx.send("queued".into()).unwrap();
        let start = Instant::now();
        assert_eq!(
            forward_input(&tx, "blocked".into(), || {
                if start.elapsed() > Duration::from_millis(30) {
                    flow.stop();
                }
                flow.stopped.load(Ordering::Acquire)
            }),
            Err(InputEnd::Stopped)
        );
        assert!(start.elapsed() < Duration::from_secs(2));
        drop(rx);
        assert_eq!(
            forward_input(&tx, "gone".into(), || false),
            Err(InputEnd::Disconnected)
        );
    }

    fn read_until(session: &Session, rx: &mpsc::Receiver<Event>, target: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(12);
        let mut result = String::new();
        while !result.contains(target) {
            match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(Event::Output(data)) => {
                    session
                        .control(Control::Ack(data.encode_utf16().count()))
                        .unwrap();
                    result.push_str(&data);
                }
                _ => panic!(
                    "missing {target:?} in {:?}",
                    result.chars().rev().take(300).collect::<String>()
                ),
            }
        }
        result
    }

    fn type_line(session: &Session, line: &str) {
        session
            .control(Control::Input(format!("{line}\r")))
            .unwrap();
    }

    #[test]
    fn cmd_is_interactive_utf8_bounded_and_exits() {
        let temp = tempfile::tempdir().unwrap();
        // CMD may normalize the casing of parent directories when it reports its cwd.
        let prompt = format!("\\{}>", temp.path().file_name().unwrap().to_string_lossy());
        let (tx, rx) = mpsc::channel();
        let session = Session::start(
            1,
            library_dir().unwrap(),
            temp.path().into(),
            Size {
                cols: 110,
                rows: 32,
            },
            move |event| tx.send(event).is_ok(),
        )
        .unwrap();
        read_until(&session, &rx, &prompt);
        type_line(&session, "prompt VERA-CMD$G");
        read_until(&session, &rx, "VERA-CMD>");
        type_line(&session, "echo РАБОТАЕТ-CMD");
        read_until(&session, &rx, "РАБОТАЕТ-CMD\r\n");
        type_line(&session, "if not defined VERA_API_TOKEN echo TOKEN_ABSENT");
        read_until(&session, &rx, "TOKEN_ABSENT\r\n");
        session
            .control(Control::Resize(Size { cols: 80, rows: 20 }))
            .unwrap();
        for _ in 0..2 {
            session.control(Control::Clear).unwrap();
            loop {
                match rx.recv_timeout(Duration::from_secs(3)).unwrap() {
                    Event::Output(data) => session
                        .control(Control::Ack(data.encode_utf16().count()))
                        .unwrap(),
                    Event::Cleared(true) => break,
                    _ => panic!("ConPTY did not confirm clear"),
                }
            }
        }
        type_line(&session, "echo AFTER_CLEAR");
        read_until(&session, &rx, "AFTER_CLEAR\r\n");
        type_line(&session, "ping -t 127.0.0.1");
        read_until(&session, &rx, "127.0.0.1:");
        session.control(Control::Input("\x03".into())).unwrap();
        read_until(&session, &rx, "VERA-CMD>");
        type_line(&session, "for /L %i in (1,1,4500) do @echo LINE-%i--0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789ABCDEFG");
        let large = read_until(&session, &rx, "LINE-4500--");
        assert!(large.len() > MAX_PENDING);
        type_line(&session, "exit 7");
        loop {
            match rx.recv_timeout(Duration::from_secs(10)).unwrap() {
                Event::Cleared(_) => panic!("unexpected clear"),
                Event::Exit(code) => {
                    assert_eq!(code, 7);
                    break;
                }
                Event::Output(data) => session
                    .control(Control::Ack(data.encode_utf16().count()))
                    .unwrap(),
            }
        }
    }

    #[test]
    fn a_split_utf8_character_reaches_the_renderer_intact() {
        struct ByteReads<'a>(&'a [u8]);
        impl Read for ByteReads<'_> {
            fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
                self.0.read(&mut buffer[..1])
            }
        }
        let mut decoded = String::new();
        read_output(ByteReads("AЖ😀Z".as_bytes()), &Flow::default(), |event| {
            if let Event::Output(data) = event {
                decoded.push_str(&data);
            }
            true
        });
        assert_eq!(decoded, "AЖ😀Z");
    }
}
