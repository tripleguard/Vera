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
        let title = if timer { self.text("Таймер Vera сработал", "Vera timer finished") } else { self.text("Напоминание Vera", "Vera reminder") };
        if timer {
            if let Some(path) = self.sound.get() {
                return self.ring(path, title.to_owned(), message.to_owned(), app_id);
            } else {
                platform::beep();
            }
        }
        let _ = platform::show(title, message, app_id, None);
    }

    pub fn runtime_update(&self, message: &str) {
        if let Some(app_id) = self.app_id.get() {
            platform::show(self.text("Доступно обновление llama.cpp", "llama.cpp update available"), message, app_id, None);
        }
    }

    pub fn stop(&self) -> bool {
        let Some(signal) = self.alarm.lock().unwrap().take() else {
            return false;
        };
        Self::silence(&signal)
    }

    fn silence(signal: &Signal) -> bool {
        let mut stopped = signal.0.lock().unwrap();
        let was_active = !*stopped;
        *stopped = true;
        signal.1.notify_one();
        was_active
    }

    fn ring(&self, path: &Path, title: String, message: String, app_id: &'static str) {
        self.stop();
        let signal = Arc::new((Mutex::new(false), Condvar::new()));
        *self.alarm.lock().unwrap() = Some(signal.clone());
        let path = path.to_owned();
        let playback = signal.clone();
        if std::thread::Builder::new()
            .name("vera-timer".into())
            .spawn(move || {
                let _toast = platform::show(&title, &message, app_id, Some(&playback));
                platform::ring(&path, &playback);
                *playback.0.lock().unwrap() = true;
            })
            .is_err()
        {
            *signal.0.lock().unwrap() = true;
        }
    }
}

#[test]
fn closing_an_old_toast_cannot_silence_a_new_alarm() {
    let service = Notifications::default();
    let old = Arc::new((Mutex::new(false), Condvar::new()));
    let current = Arc::new((Mutex::new(false), Condvar::new()));
    *service.alarm.lock().unwrap() = Some(current.clone());
    assert!(Notifications::silence(&old));
    assert!(!*current.0.lock().unwrap());
    assert!(service.stop());
    assert!(*current.0.lock().unwrap());
    assert!(!service.stop());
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

    pub(super) struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { RoUninitialize() };
        }
    }

    // Keep the toast and its WinRT apartment alive for the lifetime of this alarm.
    pub(super) fn show(title: &str, message: &str, app_id: &str, alarm: Option<&Arc<Signal>>)
        -> Option<(ToastNotification, Apartment)> {
        let notify = || -> windows::core::Result<_> {
            unsafe { RoInitialize(RO_INIT_MULTITHREADED) }?;
            let apartment = Apartment;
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
            if let Some(signal) = alarm {
                use windows::{Foundation::TypedEventHandler, UI::Notifications::{ToastDismissalReason, ToastDismissedEventArgs}};
                let weak = Arc::downgrade(signal);
                let _ = notification.Dismissed(&TypedEventHandler::<ToastNotification, ToastDismissedEventArgs>::new(move |_, args| {
                    if args.as_ref().and_then(|a| a.Reason().ok()) == Some(ToastDismissalReason::UserCanceled) {
                        if let Some(current) = weak.upgrade() {
                            Notifications::silence(&current);
                        }
                    }
                    Ok(())
                }));
            }
            notifier.Show(&notification)?;
            Ok((notification, apartment))
        };
        notify().ok()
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
        if !*signal.0.lock().unwrap() && call(format!("play {alias} repeat")) {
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
    pub(super) fn show(_: &str, _: &str, _: &str, _: Option<&Arc<Signal>>) {}
    pub(super) fn ring(_: &Path, _: &Signal) {}
    pub(super) fn beep() {}
}
