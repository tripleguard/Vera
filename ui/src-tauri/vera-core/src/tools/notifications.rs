use std::{
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, OnceLock, atomic::{AtomicBool, Ordering}},
};

#[derive(Default)]
pub(crate) struct Notifications {
    sound: OnceLock<PathBuf>,
    app_id: OnceLock<&'static str>,
    alarm: Mutex<Option<Arc<Signal>>>,
    english: AtomicBool,
}

type Signal = (Mutex<bool>, Condvar);

impl Notifications {
    pub fn set_language(&self, language: crate::Language) {
        self.english.store(language.is_en(), Ordering::Relaxed);
    }

    fn text<'a>(&self, ru: &'a str, en: &'a str) -> &'a str {
        if self.english.load(Ordering::Relaxed) { en } else { ru }
    }
    pub fn configure(&self, sound: Option<PathBuf>, app_id: &'static str) {
        if let Some(sound) = sound.filter(|file| file.is_file()) {
            let _ = self.sound.set(sound);
        }
        let _ = self.app_id.set(app_id);
    }

    pub fn show(&self, timer: bool, message: &str) {
        let Some(app_id) = self.app_id.get() else {
            return;
        };
        if timer {
            if let Some(path) = self.sound.get() {
                self.ring(path);
            } else {
                platform::beep();
            }
        }
        let title = if timer { self.text("Таймер Vera завершён", "Vera timer finished") } else { self.text("Напоминание Vera", "Vera reminder") };
        platform::show(title, message, app_id);
    }

    pub fn runtime_update(&self, message: &str) {
        if let Some(app_id) = self.app_id.get() {
            platform::show(self.text("Доступно обновление llama.cpp", "llama.cpp update available"), message, app_id);
        }
    }

    pub fn stop(&self) -> bool {
        let Some(signal) = self.alarm.lock().unwrap().take() else {
            return false;
        };
        let mut stopped = signal.0.lock().unwrap();
        let was_active = !*stopped;
        *stopped = true;
        signal.1.notify_one();
        was_active
    }

    fn ring(&self, path: &Path) {
        self.stop();
        let signal = Arc::new((Mutex::new(false), Condvar::new()));
        *self.alarm.lock().unwrap() = Some(signal.clone());
        let path = path.to_owned();
        let playback = signal.clone();
        if std::thread::Builder::new()
            .name("vera-timer".into())
            .spawn(move || {
                platform::ring(&path, &playback);
                *playback.0.lock().unwrap() = true;
            })
            .is_err()
        {
            *signal.0.lock().unwrap() = true;
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use windows::{
        core::HSTRING,
        Data::Xml::Dom::XmlDocument,
        Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
        UI::Notifications::{ToastNotification, ToastNotificationManager},
    };

    pub(super) fn show(title: &str, message: &str, app_id: &str) {
        fn notify(title: &str, message: &str, app_id: &str) -> windows::core::Result<()> {
            struct Apartment;
            impl Drop for Apartment {
                fn drop(&mut self) {
                    unsafe { RoUninitialize() };
                }
            }
            unsafe { RoInitialize(RO_INIT_MULTITHREADED) }?;
            let _apartment = Apartment;
            let message: String = message
                .chars()
                .filter(|ch| !ch.is_control() || matches!(ch, '\r' | '\n' | '\t'))
                .take(500)
                .collect();
            let markup = format!(
                r#"<toast><visual><binding template="ToastGeneric"><text>{title}</text><text>{}</text></binding></visual></toast>"#,
                quick_xml::escape::escape(&message),
            );
            let xml = XmlDocument::new()?;
            xml.LoadXml(&HSTRING::from(markup))?;
            let notification = ToastNotification::CreateToastNotification(&xml)?;
            let notifier =
                ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app_id))?;
            notifier.Show(&notification)
        }
        let _ = notify(title, message, app_id);
    }

    pub(super) fn beep() {
        use windows_sys::Win32::{
            System::Diagnostics::Debug::MessageBeep, UI::WindowsAndMessaging::MB_ICONEXCLAMATION,
        };
        unsafe { MessageBeep(MB_ICONEXCLAMATION) };
    }

    pub(super) fn ring(path: &Path, signal: &Signal) {
        use windows_sys::Win32::Media::Multimedia::mciSendStringW;
        let Some(path) = path.to_str().filter(|name| !name.contains('"')) else {
            return;
        };
        let alias = format!("vera{}", uuid::Uuid::new_v4().simple());
        let call = |text: String| {
            let text: Vec<_> = text.encode_utf16().chain([0]).collect();
            unsafe {
                mciSendStringW(text.as_ptr(), std::ptr::null_mut(), 0, std::ptr::null_mut()) == 0
            }
        };
        if *signal.0.lock().unwrap() {
            return;
        }
        if !call(format!("open \"{path}\" type mpegvideo alias {alias}")) {
            if !*signal.0.lock().unwrap() {
                beep();
            }
            return;
        }
        if call(format!("play {alias} repeat")) {
            drop(
                signal
                    .1
                    .wait_while(signal.0.lock().unwrap(), |stopped| !*stopped)
                    .unwrap(),
            );
        } else if !*signal.0.lock().unwrap() {
            beep();
        }
        call(format!("close {alias}"));
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;
    pub(super) fn show(_: &str, _: &str, _: &str) {}
    pub(super) fn ring(_: &Path, _: &Signal) {}
    pub(super) fn beep() {}
}
