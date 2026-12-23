use super::{safe_program, AppEntry, Budget, MAX_APPS};
use std::{
    os::windows::ffi::OsStrExt,
    path::Path,
    ptr::{null, null_mut},
};
use windows::{
    core::{Interface, PCWSTR},
    Win32::{
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
            COINIT_APARTMENTTHREADED, STGM_READ,
        },
        UI::Shell::{IShellLinkW, ShellLink, SLGP_RAWPATH},
    },
};
use windows_sys::Win32::{
    Foundation::{ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS},
    System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER,
        HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ,
    },
};

pub(super) struct Apartment;

impl Apartment {
    pub fn enter() -> Option<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
        }
        Some(Self)
    }

    pub fn shortcut_target(&self, shortcut: &Path) -> Option<String> {
        let filename: Vec<_> = shortcut.as_os_str().encode_wide().chain([0]).collect();
        let mut target = [0u16; 1025];
        unsafe {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            let persisted: IPersistFile = link.cast().ok()?;
            persisted.Load(PCWSTR(filename.as_ptr()), STGM_READ).ok()?;
            // Read the stored path without invoking shortcut resolution or the target.
            link.GetPath(&mut target, null_mut(), SLGP_RAWPATH.0 as u32)
                .ok()?;
        }
        let target = utf16(&target)?;
        let target = super::super::local_path::local_path(&target)?;
        safe_program(&target, &["exe"])
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

impl Key {
    fn open(root: HKEY, subkey: &str) -> Option<Self> {
        let subkey: Vec<_> = subkey.encode_utf16().chain([0]).collect();
        let mut key = null_mut();
        (unsafe { RegOpenKeyExW(root, subkey.as_ptr(), 0, KEY_READ, &mut key) } == ERROR_SUCCESS)
            .then(|| Self(key))
    }

    fn value(&self, subkey: &[u16], name: &str) -> Option<String> {
        let name: Vec<_> = name.encode_utf16().chain([0]).collect();
        let mut data = [0u16; 2048];
        let mut bytes = size_of_val(&data) as u32;
        // RegGetValueW expands REG_EXPAND_SZ under the current user without running a process.
        let result = unsafe {
            RegGetValueW(
                self.0,
                subkey.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                null_mut(),
                data.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        (result == ERROR_SUCCESS).then(|| utf16(&data)).flatten()
    }
}

fn utf16(data: &[u16]) -> Option<String> {
    let end = data.iter().position(|&unit| unit == 0)?;
    String::from_utf16(&data[..end]).ok()
}

fn executable(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let lower = raw.to_ascii_lowercase();
    let end = lower.match_indices(".exe").find_map(|(start, suffix)| {
        let end = start + suffix.len();
        raw[end..]
            .chars()
            .next()
            .is_none_or(|ch| ch == '"' || ch == ',' || ch.is_whitespace())
            .then_some(end)
    })?;
    let target = super::super::local_path::local_path(raw[..end].trim_start_matches('"'))?;
    safe_program(&target, &["exe"])
}

pub(super) fn registry_apps(entries: &mut Vec<AppEntry>, budget: &Budget) -> bool {
    const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    const UNINSTALL_32: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";
    const APP_PATHS: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths";
    let mut complete = true;
    for (hive, key) in [
        (HKEY_CURRENT_USER, UNINSTALL),
        (HKEY_LOCAL_MACHINE, UNINSTALL),
        (HKEY_LOCAL_MACHINE, UNINSTALL_32),
        (HKEY_CURRENT_USER, APP_PATHS),
        (HKEY_LOCAL_MACHINE, APP_PATHS),
    ] {
        let Some(root) = Key::open(hive, key) else {
            continue;
        };
        let mut end = false;
        for index in 0..4096 {
            if budget.elapsed() || entries.len() >= MAX_APPS {
                return false;
            }
            let mut subkey = [0u16; 256];
            let mut length = subkey.len() as u32;
            let status = unsafe {
                RegEnumKeyExW(
                    root.0,
                    index,
                    subkey.as_mut_ptr(),
                    &mut length,
                    null(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                )
            };
            if status == ERROR_NO_MORE_ITEMS {
                end = true;
                break;
            }
            if status == ERROR_MORE_DATA {
                complete = false;
                continue;
            }
            if status != ERROR_SUCCESS {
                break;
            }
            let data = &subkey[..=length as usize];
            let (display, target) = if key == APP_PATHS {
                let target = root.value(data, "").and_then(|value| executable(&value));
                if target.is_none() {
                    continue;
                }
                (utf16(data), target)
            } else {
                (
                    root.value(data, "DisplayName"),
                    root.value(data, "DisplayIcon")
                        .and_then(|value| executable(&value)),
                )
            };
            let Some(name) = display.filter(|name| {
                !name.trim().is_empty() && name.len() <= 320 && !name.chars().any(char::is_control)
            }) else {
                continue;
            };
            entries.push(AppEntry::new(&name, target, None, "registry"));
        }
        complete &= end;
    }
    complete
}
