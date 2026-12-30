//! Branding for native Windows notifications. Keep the profile and notification
//! identities separate so a source build never borrows an installed icon.
use std::{
    io,
    path::{Path, PathBuf},
};

const ICON: &[u8] = include_bytes!("../../../vera.ico");

pub(crate) fn app_id(private: bool, pilot: bool, dev: bool) -> &'static str {
    if private {
        "ru.agentvera.desktop.tinyasrprivate"
    } else if pilot {
        "ru.agentvera.desktop.rustpilot"
    } else if dev {
        "ru.agentvera.desktop.dev"
    } else {
        "ru.agentvera.desktop"
    }
}

// Our canonical multi-resolution ICO contains PNG images. Reuse its largest
// PNG directly rather than adding a second logo asset or decoding at startup.
fn logo_png(ico: &[u8]) -> Option<&[u8]> {
    if ico.get(..4)? != [0, 0, 1, 0] {
        return None;
    }
    let count = u16::from_le_bytes(ico.get(4..6)?.try_into().ok()?) as usize;
    (0..count)
        .filter_map(|i| {
            let entry = ico.get(6 + i * 16..6 + (i + 1) * 16)?;
            let len = u32::from_le_bytes(entry[8..12].try_into().ok()?) as usize;
            let offset = u32::from_le_bytes(entry[12..16].try_into().ok()?) as usize;
            let png = ico.get(offset..offset.checked_add(len)?)?;
            let width = if entry[0] == 0 {
                256
            } else {
                u16::from(entry[0])
            };
            png.starts_with(b"\x89PNG\r\n\x1a\n")
                .then_some((width, png))
        })
        .max_by_key(|(width, _)| *width)
        .map(|(_, png)| png)
}

fn materialize_logo(profile: &Path) -> io::Result<PathBuf> {
    use sha2::{Digest, Sha256};
    let png = logo_png(ICON)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Vera icon has no PNG frame"))?;
    // A changed logo gets a new URI, avoiding stale Windows icon-cache entries.
    let digest: String = Sha256::digest(png)[..6]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let path = profile.join(format!("notification-icon-{}.png", digest));
    if std::fs::read(&path).ok().as_deref() != Some(png) {
        std::fs::write(&path, png)?;
    }
    Ok(path)
}

#[cfg(windows)]
pub(crate) fn register(profile: &Path, id: &str) -> io::Result<()> {
    use std::{ffi::OsStr, os::windows::ffi::OsStrExt};
    use windows_sys::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};

    let logo = materialize_logo(profile)?;
    let wide = |value: &OsStr| value.encode_wide().chain([0]).collect::<Vec<_>>();
    let key = wide(OsStr::new(&format!(
        r"Software\Classes\AppUserModelId\{id}"
    )));
    for (name, value) in [
        ("DisplayName", OsStr::new("Vera")),
        ("IconUri", logo.as_os_str()),
    ] {
        let name = wide(OsStr::new(name));
        let value = wide(value);
        let status = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_SZ,
                value.as_ptr().cast(),
                (value.len() * 2) as u32,
            )
        };
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub(crate) fn register(_: &Path, _: &str) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_ids_are_isolated() {
        assert_eq!(app_id(false, false, false), "ru.agentvera.desktop");
        assert_eq!(app_id(false, false, true), "ru.agentvera.desktop.dev");
        assert_eq!(app_id(false, true, true), "ru.agentvera.desktop.rustpilot");
        assert_eq!(
            app_id(true, true, true),
            "ru.agentvera.desktop.tinyasrprivate"
        );
    }

    #[test]
    fn canonical_logo_is_valid_and_reused() {
        assert!(logo_png(&[]).is_none());
        assert!(logo_png(&ICON[..10]).is_none());
        let png = logo_png(ICON).unwrap();
        let image = image::load_from_memory(png).unwrap();
        assert_eq!((image.width(), image.height()), (256, 256));
        let profile = tempfile::tempdir().unwrap();
        let path = materialize_logo(profile.path()).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), png);
        assert_eq!(materialize_logo(profile.path()).unwrap(), path);
        assert_eq!(std::fs::read_dir(profile.path()).unwrap().count(), 1);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "shows an isolated Windows test notification"]
    fn registered_logo_delivers_native_toast() {
        use windows::{
            core::HSTRING,
            Data::Xml::Dom::XmlDocument,
            Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
            UI::Notifications::{ToastNotification, ToastNotificationManager},
        };
        use windows_sys::Win32::System::Registry::{RegDeleteTreeW, HKEY_CURRENT_USER};
        let profile = tempfile::tempdir().unwrap();
        let id = format!("ru.agentvera.desktop.dev.qa.{}", std::process::id());
        let target = HSTRING::from(&id);
        struct Cleanup(String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let key: Vec<u16> = format!(r"Software\Classes\AppUserModelId\{}", self.0)
                    .encode_utf16()
                    .chain([0])
                    .collect();
                let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) };
                let settings: Vec<u16> = format!(
                    r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\{}",
                    self.0
                )
                .encode_utf16()
                .chain([0])
                .collect();
                let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, settings.as_ptr()) };
                unsafe { RoUninitialize() };
            }
        }
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.unwrap();
        let _cleanup = Cleanup(id.clone());
        register(profile.path(), &id).unwrap();
        let html = HSTRING::from("<toast><visual><binding template=\"ToastGeneric\"><text>Vera: icon test</text><text>Notification branding check</text></binding></visual></toast>");
        let xml = XmlDocument::new().unwrap();
        xml.LoadXml(&html).unwrap();
        let toast = ToastNotification::CreateToastNotification(&xml).unwrap();
        let notifier = ToastNotificationManager::CreateToastNotifierWithId(&target).unwrap();
        notifier.Show(&toast).unwrap();
        let history = ToastNotificationManager::History().unwrap();
        let found = (0..20).any(|_| {
            let entries = history.GetHistoryWithId(&target).unwrap();
            let found = entries.Size().unwrap() > 0;
            if !found {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            found
        });
        history.ClearWithId(&target).unwrap();
        assert!(found, "Windows did not receive the test toast");
    }
}
