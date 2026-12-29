use super::{safe_program, AppEntry, Budget, Locator, Root, MAX_APPS};
use std::{
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows::{
    core::{Interface, PCWSTR},
    Win32::{
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile,
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ,
        },
        UI::Shell::{
            FOLDERID_CommonPrograms, FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_PublicDesktop,
            IShellLinkW, SHGetKnownFolderPath, ShellLink, KNOWN_FOLDER_FLAG, SLGP_RAWPATH,
        },
    },
};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS,
        HANDLE, INVALID_HANDLE_VALUE, WAIT_TIMEOUT,
    },
    Storage::FileSystem::{
        FindCloseChangeNotification, FindFirstChangeNotificationW, FILE_NOTIFY_CHANGE_DIR_NAME,
        FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
    },
    System::{
        Registry::{
            RegCloseKey, RegEnumKeyExW, RegGetValueW, RegNotifyChangeKeyValue, RegOpenKeyExW, HKEY,
            HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY,
            REG_NOTIFY_CHANGE_LAST_SET, REG_NOTIFY_CHANGE_NAME, REG_NOTIFY_THREAD_AGNOSTIC,
            RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
        },
        Threading::{CreateEventW, WaitForSingleObject},
    },
};

pub(super) struct Apartment;
pub(super) struct ShortcutTarget {
    pub executable: String,
    pub stable_directory: bool,
}

impl Apartment {
    pub fn enter() -> Option<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
        }
        Some(Self)
    }

    pub fn shortcut_target(&self, shortcut: &Path) -> Option<ShortcutTarget> {
        let filename: Vec<_> = shortcut.as_os_str().encode_wide().chain([0]).collect();
        let mut target = [0u16; 1025];
        let mut directory = [0u16; 1025];
        unsafe {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            let persisted: IPersistFile = link.cast().ok()?;
            persisted.Load(PCWSTR(filename.as_ptr()), STGM_READ).ok()?;
            // No Resolve() or invocation of the selected target.
            link.GetPath(&mut target, null_mut(), SLGP_RAWPATH.0 as u32)
                .ok()?;
            let _ = link.GetWorkingDirectory(&mut directory);
        }
        let target = utf16(&target)?;
        let target = super::super::local_path::local_path(&target)?;
        let executable = safe_program(&target, &["exe"])?;
        let stable_directory = utf16(&directory)
            .and_then(|path| super::super::local_path::local_path(&path))
            .is_some();
        Some(ShortcutTarget {
            executable,
            stable_directory,
        })
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

pub(super) fn known_roots() -> Vec<Root> {
    [
        (FOLDERID_Programs, true),
        (FOLDERID_CommonPrograms, true),
        (FOLDERID_Desktop, false),
        (FOLDERID_PublicDesktop, false),
    ]
    .into_iter()
    .filter_map(|(id, recursive)| {
        // KF_FLAG_DONT_VERIFY: use the effective shell folder, including
        // redirected Desktop, without creating directories or touching files.
        let raw = unsafe { SHGetKnownFolderPath(&id, KNOWN_FOLDER_FLAG(0x4000), None).ok()? };
        let path = unsafe { raw.to_string().ok() };
        unsafe { CoTaskMemFree(Some(raw.0.cast())) };
        path.map(|path| Root::new(PathBuf::from(path), recursive))
    })
    .collect()
}

// The native handles are stored as integers to make ownership explicit across
// worker threads. Key/event handles are thread-independent; notifications use
// REG_NOTIFY_THREAD_AGNOSTIC (Windows 8+). Drop closes them exactly once.
struct Key(usize);
impl Key {
    fn raw(&self) -> HKEY {
        self.0 as HKEY
    }
    fn open(root: HKEY, subkey: &str, view: u32) -> Result<Option<Self>, ()> {
        let subkey: Vec<_> = subkey.encode_utf16().chain([0]).collect();
        let mut key = null_mut();
        match unsafe { RegOpenKeyExW(root, subkey.as_ptr(), 0, KEY_READ | view, &mut key) } {
            ERROR_SUCCESS => Ok(Some(Self(key as usize))),
            ERROR_FILE_NOT_FOUND => Ok(None),
            _ => Err(()),
        }
    }

    fn value(&self, subkey: &[u16], name: &str) -> Option<String> {
        let name: Vec<_> = name.encode_utf16().chain([0]).collect();
        let mut data = [0u16; 2048];
        let mut bytes = size_of_val(&data) as u32;
        // REG_EXPAND_SZ is expanded by Windows, not by a shell process.
        let result = unsafe {
            RegGetValueW(
                self.raw(),
                subkey.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
                null_mut(),
                data.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        (result == ERROR_SUCCESS).then(|| utf16(&data)).flatten()
    }
}
impl Drop for Key {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe {
                RegCloseKey(self.raw());
            }
        }
    }
}

const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
const APP_PATHS: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths";
fn registry_locations() -> [(HKEY, u32); 4] {
    [
        (HKEY_CURRENT_USER, KEY_WOW64_64KEY),
        (HKEY_CURRENT_USER, KEY_WOW64_32KEY),
        (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
        (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
    ]
}

fn utf16(data: &[u16]) -> Option<String> {
    let end = data.iter().position(|&unit| unit == 0)?;
    String::from_utf16(&data[..end]).ok()
}

fn executable(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let raw = if raw.starts_with('"') {
        raw.strip_prefix('"')?.strip_suffix('"')?
    } else {
        raw
    };
    let target = super::super::local_path::local_path(raw)?;
    safe_program(&target, &["exe"])
}

/// Direct exact registration; never use uninstall's DisplayIcon, PATH search,
/// executable suffix trimming, extra arguments, or registry-provided commands.
pub(super) fn exact_app_paths(name: &str) -> Result<Vec<String>, ()> {
    let name = name.trim();
    if name.is_empty() || name.len() > 320 || !crate::windows_name::valid_component(name) {
        return Ok(Vec::new());
    }
    let key = if name.to_ascii_lowercase().ends_with(".exe") {
        name.to_owned()
    } else {
        format!("{name}.exe")
    };
    if !crate::windows_name::valid_component(&key) {
        return Ok(Vec::new());
    }
    let key: Vec<_> = key.encode_utf16().chain([0]).collect();
    let mut targets: Vec<String> = Vec::new();
    for (hive, view) in registry_locations() {
        let Some(root) = Key::open(hive, APP_PATHS, view)? else {
            continue;
        };
        if let Some(target) = root.value(&key, "").and_then(|value| executable(&value)) {
            if !targets
                .iter()
                .any(|other| super::super::local_path::same_path(other, &target))
            {
                targets.push(target);
            }
        }
    }
    Ok(targets)
}

/// Read only App Paths key names for launch indexing, and only DisplayName for
/// informational search. Actual executable values are retrieved for shortlisted
/// exact candidates. Distinct HKCU/HKLM/view targets are compared at resolution.
pub(super) fn registry_apps(
    entries: &mut Vec<AppEntry>,
    budget: &Budget,
    registered: bool,
) -> bool {
    let mut complete = true;
    let key = if registered { APP_PATHS } else { UNINSTALL };
    let mut seen = std::collections::HashSet::new();
    for (hive, view) in registry_locations() {
        let root = match Key::open(hive, key, view) {
            Ok(Some(root)) => root,
            Ok(None) => continue,
            Err(()) => {
                complete = false;
                continue;
            }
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
                    root.raw(),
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
            let name = if registered {
                utf16(data).filter(|name| {
                    name.to_ascii_lowercase().ends_with(".exe")
                        && crate::windows_name::valid_component(name)
                })
            } else {
                root.value(data, "DisplayName")
            };
            let Some(name) = name.filter(|name| {
                !name.trim().is_empty() && name.len() <= 320 && !name.chars().any(char::is_control)
            }) else {
                continue;
            };
            if !seen.insert(name.to_lowercase()) {
                continue;
            }
            let locator = if registered {
                Locator::Registered(name.clone())
            } else {
                Locator::Installed
            };
            entries.push(AppEntry::new(&name, locator));
        }
        complete &= end;
    }
    complete
}

enum Watch {
    Directory(usize),
    Registry { key: Key, event: usize },
}
impl Watch {
    fn handle(&self) -> HANDLE {
        match self {
            Self::Directory(handle) => *handle as HANDLE,
            Self::Registry { event, .. } => *event as HANDLE,
        }
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        unsafe {
            match self {
                Self::Directory(handle) => {
                    FindCloseChangeNotification(*handle as HANDLE);
                }
                // Closing the registry key cancels the subscription; close the
                // associated event after cancellation.
                Self::Registry { key, event } => {
                    let closed = std::mem::replace(&mut key.0, 0);
                    if closed != 0 {
                        RegCloseKey(closed as HKEY);
                    }
                    CloseHandle(*event as HANDLE);
                }
            }
        }
    }
}

pub(super) struct Watches {
    list: Vec<Watch>,
    complete: bool,
    launch_covered: bool,
}
impl Watches {
    pub fn new(roots: &[Root], checked: &[PathBuf], registry: bool) -> Self {
        let mut watches = Self {
            list: Vec::new(),
            complete: roots.len() == checked.len(),
            launch_covered: roots.len() == checked.len(),
        };
        for root in roots {
            if !checked.iter().any(|path| {
                path.to_str()
                    .zip(root.path.to_str())
                    .is_some_and(|(a, b)| super::super::local_path::same_path(a, b))
            }) {
                continue;
            }
            let raw: Vec<_> = root.path.as_os_str().encode_wide().chain([0]).collect();
            let handle = unsafe {
                FindFirstChangeNotificationW(
                    raw.as_ptr(),
                    i32::from(root.recursive),
                    FILE_NOTIFY_CHANGE_FILE_NAME
                        | FILE_NOTIFY_CHANGE_DIR_NAME
                        | FILE_NOTIFY_CHANGE_LAST_WRITE
                        | FILE_NOTIFY_CHANGE_SIZE,
                )
            };
            if handle.is_null() || handle == INVALID_HANDLE_VALUE {
                watches.complete = false;
                watches.launch_covered = false;
            } else {
                watches.list.push(Watch::Directory(handle as usize))
            }
        }
        if registry {
            for (hive, view) in registry_locations() {
                for subkey in [APP_PATHS, UNINSTALL] {
                    let Ok(Some(key)) = Key::open(hive, subkey, view) else {
                        watches.complete = false;
                        continue;
                    };
                    let event = unsafe { CreateEventW(null(), 1, 0, null()) };
                    if event.is_null() {
                        watches.complete = false;
                        continue;
                    }
                    let status = unsafe {
                        RegNotifyChangeKeyValue(
                            key.raw(),
                            1,
                            REG_NOTIFY_CHANGE_NAME
                                | REG_NOTIFY_CHANGE_LAST_SET
                                | REG_NOTIFY_THREAD_AGNOSTIC,
                            event,
                            1,
                        )
                    };
                    if status == ERROR_SUCCESS {
                        watches.list.push(Watch::Registry {
                            key,
                            event: event as usize,
                        })
                    } else {
                        watches.complete = false;
                        unsafe {
                            CloseHandle(event);
                        }
                    }
                }
            }
        }
        watches
    }

    pub fn changed(&self) -> bool {
        self.list
            .iter()
            .any(|watch| unsafe { WaitForSingleObject(watch.handle(), 0) } != WAIT_TIMEOUT)
    }
    pub fn complete(&self) -> bool {
        self.complete
    }
    // App Paths values are consulted live at resolution. Directory sources
    // require a notification or a freshly enumerated index for strict launch.
    pub fn covers_launch(&self) -> bool {
        self.launch_covered
    }
}
