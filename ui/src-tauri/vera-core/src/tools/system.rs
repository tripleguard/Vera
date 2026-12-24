use super::{
    discovery::Discovery,
    local_path::{local_path, pin_directory_tree, pin_file, quoted_literal, same_path},
    open_path::windows_open,
    reminders::interval,
    ToolResult,
};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

pub(crate) enum Action {
    Power(Power),
    Sound(Sound),
    Window(Window),
    Bin(Bin),
    App(App, String),
}

pub(crate) enum Power {
    Shutdown(u32),
    Restart(u32),
    Cancel,
    Sleep,
    Invalid,
}
pub(crate) enum Sound {
    Volume(u32),
    Toggle,
    Next,
    Previous,
}
pub(crate) enum Window {
    Minimize,
    MinimizeAll,
    RestoreAll,
}
pub(crate) enum Bin {
    Open,
    Close,
    Count,
    Empty,
}
pub(crate) enum App {
    Open,
    Close,
    Restore,
    Focus,
}

impl Action {
    pub fn parse(raw: &str) -> Option<Self> {
        let text = raw.trim().trim_end_matches(['.', '!', '?']);
        let lower = text.to_lowercase();
        let action = match lower.as_str() {
            "выключи компьютер" | "выключить компьютер" | "shut down the computer" | "shut down my computer" => {
                Self::Power(Power::Shutdown(0))
            }
            "перезагрузи компьютер" | "перезагрузить компьютер" | "restart the computer" | "restart my computer" => {
                Self::Power(Power::Restart(0))
            }
            "отмени выключение" | "отмени перезагрузку" | "cancel shutdown" | "cancel the shutdown" | "cancel restart" => {
                Self::Power(Power::Cancel)
            }
            "переведи компьютер в спящий режим" | "усыпи компьютер" | "включи спящий режим" | "put the computer to sleep" => {
                Self::Power(Power::Sleep)
            }
            "пауза музыки"
            | "пауза музыку"
            | "поставь музыку на паузу"
            | "стоп музыка"
            | "включи музыку"
            | "продолжи музыку"
            | "выключи музыку" | "toggle music playback" | "play music" | "pause music" | "pause the music" | "resume music" => Self::Sound(Sound::Toggle),
            "следующий трек" | "следующая песня" | "переключи трек" | "next track" | "next song" | "skip this track" => {
                Self::Sound(Sound::Next)
            }
            "предыдущий трек" | "предыдущая песня" | "прошлый трек" | "previous track" | "previous song" => {
                Self::Sound(Sound::Previous)
            }
            "сверни окно" | "сверни активное окно" | "minimize the active window" | "minimize the window" => {
                Self::Window(Window::Minimize)
            }
            "сверни все окна" | "сверни окна" | "сверни всё окна" | "minimize all windows" => {
                Self::Window(Window::MinimizeAll)
            }
            "разверни все окна" | "разверни окна" | "restore all windows" => {
                Self::Window(Window::RestoreAll)
            }
            "открой корзину" | "покажи корзину" | "open the recycle bin" | "show the recycle bin" => Self::Bin(Bin::Open),
            "закрой корзину" | "close the recycle bin" => Self::Bin(Bin::Close),
            "что в корзине" | "сколько файлов в корзине" | "проверь корзину" | "check the recycle bin" | "how many files are in the recycle bin" => {
                Self::Bin(Bin::Count)
            }
            "очисти корзину"
            | "опустоши корзину"
            | "удали всё из корзины"
            | "удали все из корзины" | "empty the recycle bin" => Self::Bin(Bin::Empty),
            _ => {
                if let Some((restart, delay)) = [
                    ("выключи компьютер через ", false),
                    ("выключи через ", false),
                    ("shut down the computer in ", false), ("restart the computer in ", true),
                    ("перезагрузи компьютер через ", true),
                    ("перезагрузи через ", true),
                ]
                .into_iter()
                .find_map(|(prefix, restart)| {
                    lower.strip_prefix(prefix).map(|delay| (restart, delay))
                }) {
                    let (number, unit) = delay
                        .split_once(' ')
                        .map_or((None, delay), |(n, u)| (Some(n), u.trim()));
                    let power = match interval(number, unit) {
                        Some((seconds, _)) if seconds <= 86400 => {
                            if restart {
                                Power::Restart(seconds as u32)
                            } else {
                                Power::Shutdown(seconds as u32)
                            }
                        }
                        _ => Power::Invalid,
                    };
                    Self::Power(power)
                } else if let Some(number) = [
                    "установи громкость на ",
                    "установи громкость ",
                    "громкость на ",
                    "set the volume to ", "set volume to ", "volume ",
                    "громкость ",
                ]
                .into_iter()
                .find_map(|prefix| lower.strip_prefix(prefix))
                {
                    let digits = number.trim_end_matches('%').trim();
                    let number = digits.parse::<u32>().ok()?;
                    let volume = if digits.len() < 3 && !lower.ends_with('%') && number <= 10 {
                        number * 10
                    } else {
                        number
                    };
                    if volume > 100 {
                        return None;
                    }
                    Self::Sound(Sound::Volume(volume))
                } else {
                    let (kind, prefix) = [
                        (App::Open, "открой приложение "),
                        (App::Open, "open application "),(App::Open, "open app "),(App::Open, "launch app "),
                        (App::Close, "close app "), (App::Restore, "restore app "), (App::Focus, "switch to app "),
                        (App::Open, "запусти приложение "),
                        (App::Close, "закрой приложение "),
                        (App::Restore, "разверни приложение "),
                        (App::Focus, "переключись на приложение "),
                    ]
                    .into_iter()
                    .find(|(_, prefix)| lower.starts_with(prefix))?;
                    let (app, rest) = quoted_literal(text[prefix.len()..].trim_start())?;
                    if !rest.trim().is_empty() || app.is_empty() || app.len() > 320 {
                        return None;
                    }
                    Self::App(kind, app.into())
                }
            }
        };
        Some(action)
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Power(_) => "power",
            Self::Sound(_) => "system_sound",
            Self::Window(_) | Self::App(App::Focus | App::Restore, _) => "window",
            Self::Bin(_) => "recycle_bin",
            Self::App(App::Open, _) => "open_app",
            Self::App(App::Close, _) => "close_app",
        }
    }

    pub fn arguments(&self) -> Value {
        match self {
            Self::Power(Power::Shutdown(seconds)) => {
                json!({"operation":"shutdown", "seconds": seconds})
            }
            Self::Power(Power::Restart(seconds)) => {
                json!({"operation":"restart", "seconds": seconds})
            }
            Self::Power(Power::Cancel) => json!({"operation":"cancel_shutdown"}),
            Self::Power(Power::Sleep) => json!({"operation":"sleep"}),
            Self::Power(Power::Invalid) => json!({"operation":"invalid"}),
            Self::Sound(Sound::Volume(value)) => json!({"operation":"volume", "percent": value}),
            Self::Sound(Sound::Toggle) => json!({"operation":"play_pause"}),
            Self::Sound(Sound::Next) => json!({"operation":"next_track"}),
            Self::Sound(Sound::Previous) => json!({"operation":"previous_track"}),
            Self::Window(Window::Minimize) => json!({"operation":"minimize"}),
            Self::Window(Window::MinimizeAll) => json!({"operation":"minimize_all"}),
            Self::Window(Window::RestoreAll) => json!({"operation":"restore_all"}),
            Self::Bin(Bin::Open) => json!({"operation":"open"}),
            Self::Bin(Bin::Close) => json!({"operation":"close"}),
            Self::Bin(Bin::Count) => json!({"operation":"count"}),
            Self::Bin(Bin::Empty) => json!({"operation":"empty"}),
            Self::App(kind, name) => {
                json!({"application":name, "operation": match kind { App::Open => "open", App::Close => "close", App::Focus => "focus", App::Restore => "restore" }})
            }
        }
    }

    pub fn execute(&self, profile: &Path, stop: Arc<AtomicBool>, fixture: bool) -> ToolResult {
        static SYSTEM_ACTION: std::sync::Mutex<()> = std::sync::Mutex::new(());
        if matches!(self, Self::Power(Power::Invalid)) {
            return ToolResult::needs_input(
                "invalid_power_timeout",
                "Укажите задержку от 1 секунды до 24 часов.".into(),
            );
        }
        let application = if let Self::App(_, app) = self {
            let Some(request) = Discovery::parse(&format!("Найди приложение «{app}»"))
            else {
                return ToolResult::error("invalid_application", "Некорректное имя приложения.");
            };
            let result = request.execute(profile, None, stop.clone());
            if result.outcome != "ok" {
                return result;
            }
            let Some(path) = result.reference.and_then(|path| local_path(&path)) else {
                return ToolResult::error(
                    "application_not_found",
                    "У приложения нет проверенного локального пути.",
                );
            };
            Some(path)
        } else {
            None
        };
        let Ok(_guard) = SYSTEM_ACTION.try_lock() else {
            return ToolResult::error("windows_busy", "Другое системное действие ещё выполняется.");
        };
        if stop.load(Ordering::Acquire) {
            return ToolResult::error("cancelled", "Действие отменено до отправки Windows.");
        }
        if cfg!(feature = "web-fixtures") && fixture {
            return ToolResult::ok(format!("Стенд Windows подтвердил {}.", self.arguments()));
        }
        platform::execute(self, application.as_deref())
    }
}

#[cfg(windows)]
pub(super) use platform::system_directory;

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{
        io,
        os::windows::process::CommandExt,
        process::{Command, Stdio},
    };
    use windows::Win32::{
        Media::Audio::{
            eMultimedia, eRender, Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator,
            MMDeviceEnumerator,
        },
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, CLSCTX_INPROC_SERVER,
            COINIT_MULTITHREADED,
        },
        UI::Shell::{SHEmptyRecycleBinW, SHQueryRecycleBinW, SHQUERYRBINFO},
    };
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HWND, LPARAM},
        System::{
            Power::SetSuspendState,
            Threading::{
                OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
            },
        },
        UI::{
            Input::KeyboardAndMouse::{
                keybd_event, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, VK_MEDIA_NEXT_TRACK,
                VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK,
            },
            WindowsAndMessaging::*,
        },
    };

    pub(super) fn execute(action: &Action, application: Option<&str>) -> ToolResult {
        match action {
            Action::Power(power) => power_action(power),
            Action::Sound(sound) => sound_action(sound),
            Action::Window(window) => window_action(window),
            Action::Bin(bin) => bin_action(bin),
            Action::App(kind, _) => app_action(kind, application.unwrap_or_default()),
        }
    }

    fn not_confirmed(message: &str) -> ToolResult {
        ToolResult::partial("windows_unconfirmed", message.into())
    }

    fn power_action(action: &Power) -> ToolResult {
        if matches!(action, Power::Sleep) {
            return if unsafe { SetSuspendState(false, false, false) } {
                ToolResult::ok("Windows выполнила переход в спящий режим.".into())
            } else {
                not_confirmed("Windows не подтвердила переход в спящий режим.")
            };
        }
        let (flag, seconds) = match action {
            Power::Shutdown(seconds) => ("/s", Some(seconds)),
            Power::Restart(seconds) => ("/r", Some(seconds)),
            Power::Cancel => ("/a", None),
            _ => return ToolResult::error("invalid_power_action", "Некорректная команда питания."),
        };
        let outcome = (|| {
            let mut command = Command::new(system_directory()?.join("shutdown.exe"));
            command.arg(flag);
            if let Some(seconds) = seconds {
                command.args(["/t", &seconds.to_string()]);
            }
            command
                .creation_flags(0x0800_0000)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
        })();
        match outcome {
            Ok(status) if status.success() => ToolResult::ok(match action {
                Power::Shutdown(0) => "Windows приняла команду выключения.".into(),
                Power::Restart(0) => "Windows приняла команду перезагрузки.".into(),
                Power::Shutdown(seconds) => format!("Выключение запланировано через {seconds} с."),
                Power::Restart(seconds) => format!("Перезагрузка запланирована через {seconds} с."),
                _ => "Windows отменила запланированное выключение или перезагрузку.".into(),
            }),
            Ok(_) => ToolResult::error("windows_rejected", "Windows отклонила команду питания."),
            Err(_) => ToolResult::error(
                "windows_unavailable",
                "Не удалось запустить системную команду питания.",
            ),
        }
    }

    pub(crate) fn system_directory() -> io::Result<PathBuf> {
        let mut path = [0; 1024];
        let length = unsafe {
            windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW(
                path.as_mut_ptr(),
                path.len() as u32,
            )
        };
        if length == 0 || length as usize >= path.len() {
            return Err(io::Error::last_os_error());
        }
        use std::os::windows::ffi::OsStringExt;
        Ok(std::ffi::OsString::from_wide(&path[..length as usize]).into())
    }

    fn sound_action(action: &Sound) -> ToolResult {
        let key = match action {
            Sound::Volume(value) => {
                return if volume(*value).is_ok() {
                    ToolResult::ok(format!("Громкость установлена на {value}%."))
                } else {
                    not_confirmed("Windows не подтвердила изменение громкости.")
                };
            }
            Sound::Toggle => VK_MEDIA_PLAY_PAUSE,
            Sound::Next => VK_MEDIA_NEXT_TRACK,
            Sound::Previous => VK_MEDIA_PREV_TRACK,
        };
        unsafe {
            keybd_event(key as u8, 0, KEYEVENTF_EXTENDEDKEY, 0);
            keybd_event(key as u8, 0, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP, 0);
        }
        ToolResult::ok("Команда отправлена активному проигрывателю.".into())
    }

    fn volume(value: u32) -> windows::core::Result<()> {
        struct Com;
        impl Drop for Com {
            fn drop(&mut self) {
                unsafe { CoUninitialize() };
            }
        }
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
        let _com = Com;
        unsafe {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?;
            let device = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
            let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
            volume.SetMasterVolumeLevelScalar(value as f32 / 100.0, std::ptr::null())
        }
    }

    fn bin_action(action: &Bin) -> ToolResult {
        match action {
            Bin::Open => windows_open("shell:RecycleBinFolder")
                .err()
                .unwrap_or_else(|| {
                    ToolResult::ok("Windows приняла запрос на открытие корзины.".into())
                }),
            Bin::Close => {
                let count = windows()
                    .into_iter()
                    .filter(|&window| {
                        let title = title(window);
                        matches!(title.as_str(), "Корзина" | "Recycle Bin")
                            && image_path(window).is_some_and(|path| {
                                path.to_ascii_lowercase().ends_with("\\explorer.exe")
                            })
                    })
                    .filter(|&window| unsafe { PostMessageW(window, WM_CLOSE, 0, 0) } != 0)
                    .count();
                ToolResult::ok(format!("Запрос закрытия передан окнам корзины: {count}."))
            }
            Bin::Empty => {
                if unsafe { SHEmptyRecycleBinW(None, windows::core::PCWSTR::null(), 0) }.is_ok() {
                    ToolResult::ok("Корзина очищена.".into())
                } else {
                    not_confirmed("Windows не подтвердила очистку корзины.")
                }
            }
            Bin::Count => {
                let mut info = SHQUERYRBINFO {
                    cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
                    ..Default::default()
                };
                if unsafe { SHQueryRecycleBinW(windows::core::PCWSTR::null(), &mut info) }.is_ok() {
                    let count = info.i64NumItems;
                    ToolResult::ok(format!("В корзине {count} объектов."))
                } else {
                    ToolResult::error(
                        "recycle_unavailable",
                        "Windows не вернула состояние корзины.",
                    )
                }
            }
        }
    }

    fn windows() -> Vec<HWND> {
        unsafe extern "system" fn collect(window: HWND, args: LPARAM) -> i32 {
            let list = unsafe { &mut *(args as *mut Vec<HWND>) };
            if unsafe { IsWindowVisible(window) } != 0 && !title(window).is_empty() {
                list.push(window);
            }
            i32::from(list.len() < 512)
        }
        let mut list = Vec::new();
        unsafe { EnumWindows(Some(collect), &mut list as *mut Vec<HWND> as LPARAM) };
        list
    }

    fn title(window: HWND) -> String {
        let mut text = [0; 256];
        let count = unsafe { GetWindowTextW(window, text.as_mut_ptr(), text.len() as i32) }.max(0);
        String::from_utf16_lossy(&text[..count as usize])
    }

    fn image_path(window: HWND) -> Option<String> {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(window, &mut pid) };
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            return None;
        }
        let mut text = [0; 1024];
        let mut size = text.len() as u32;
        let ok = unsafe { QueryFullProcessImageNameW(process, 0, text.as_mut_ptr(), &mut size) };
        unsafe { CloseHandle(process) };
        (ok != 0 && size as usize <= text.len())
            .then(|| String::from_utf16_lossy(&text[..size as usize]))
    }

    fn window_action(action: &Window) -> ToolResult {
        if matches!(action, Window::Minimize) {
            let window = unsafe { GetForegroundWindow() };
            return if !window.is_null() && unsafe { ShowWindowAsync(window, SW_MINIMIZE) } != 0 {
                ToolResult::ok("Windows приняла запрос на сворачивание активного окна.".into())
            } else {
                not_confirmed("Windows не подтвердила сворачивание активного окна.")
            };
        }
        let restore = matches!(action, Window::RestoreAll);
        let count = windows().into_iter().filter(|&window| (unsafe { IsIconic(window) } != 0) == restore)
            .filter(|&window| unsafe { ShowWindowAsync(window, if restore { SW_RESTORE } else { SW_MINIMIZE }) } != 0).count();
        ToolResult::ok(format!("Команда передана окнам: {count}."))
    }

    fn app_action(action: &App, path: &str) -> ToolResult {
        let file = Path::new(path);
        let extension = file
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default();
        if matches!(action, App::Open)
            && ["exe", "lnk"]
                .iter()
                .any(|ext| extension.eq_ignore_ascii_case(ext))
        {
            let checked = file
                .parent()
                .and_then(|parent| Some((pin_directory_tree(parent).ok()?, pin_file(path).ok()?)));
            let Some((_dirs, file)) = checked else {
                return ToolResult::error("app_unavailable", "Путь приложения больше недоступен.");
            };
            if !file.metadata().is_ok_and(|metadata| metadata.is_file()) {
                return ToolResult::error(
                    "app_unavailable",
                    "Путь приложения не указывает на файл.",
                );
            }
            return windows_open(path).err().unwrap_or_else(|| {
                ToolResult::ok("Windows приняла запрос на запуск приложения.".into())
            });
        }
        if !extension.eq_ignore_ascii_case("exe") {
            return ToolResult::needs_input(
                "app_path_required",
                "Для управления окном нужен проверенный путь исполняемого файла приложения.".into(),
            );
        }
        let mut targets = windows()
            .into_iter()
            .filter(|&window| image_path(window).is_some_and(|actual| same_path(&actual, path)));
        let Some(window) = targets.next() else {
            return ToolResult::error("window_not_found", "Окно приложения не найдено.");
        };
        if matches!(action, App::Close) {
            let count = std::iter::once(window)
                .chain(targets)
                .filter(|&window| unsafe { PostMessageW(window, WM_CLOSE, 0, 0) } != 0)
                .count();
            return ToolResult::ok(format!(
                "Запрос закрытия передан окнам приложения: {count}."
            ));
        }
        let ok = unsafe {
            if IsIconic(window) != 0 {
                ShowWindowAsync(window, SW_RESTORE);
            }
            SetForegroundWindow(window) != 0
        };
        if ok {
            ToolResult::ok("Окно приложения активировано.".into())
        } else {
            not_confirmed("Windows не подтвердила активацию окна приложения.")
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::{Action, ToolResult};
    pub(super) fn execute(_: &Action, _: Option<&str>) -> ToolResult {
        ToolResult::error("windows_required", "Действие доступно в Windows.")
    }
}
