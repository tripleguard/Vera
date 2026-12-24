use super::{
    local_path::{end_quote, local_path, open_local, pin_directory_tree, pin_file, quoted_literal},
    ToolResult,
};
use serde_json::{json, Value};
use std::{
    io,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub(crate) const NAME: &str = "open_local_path";

pub(crate) struct Request {
    path: String,
    directory: bool,
}

impl Request {
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let at = text.find(|ch| end_quote(ch).is_some())?;
        let directory = match text[..at].trim_end().to_lowercase().as_str() {
            "открой папку" | "откройте папку" | "open folder" | "open the folder" | "open directory" => true,
            "открой файл" | "откройте файл" | "open file" | "open the file" => false,
            _ => return None,
        };
        let (path, tail) = quoted_literal(&text[at..])?;
        matches!(tail.trim(), "" | ".").then(|| Self {
            path: path.into(),
            directory,
        })
    }

    pub fn arguments(&self) -> Value {
        json!({"path": self.path, "directory": self.directory})
    }

    pub fn execute(&self, stop: &AtomicBool) -> ToolResult {
        self.dispatch(stop, windows_open)
    }

    fn dispatch(
        &self,
        stop: &AtomicBool,
        open: impl FnOnce(&str) -> Result<(), ToolResult>,
    ) -> ToolResult {
        let Some(path) = local_path(&self.path) else {
            return ToolResult::error("invalid_path", "Укажите полный локальный путь к объекту.");
        };
        let target = Path::new(&path);
        if !self.directory && !data_file(target) {
            return ToolResult::error(
                "unsupported_open_type",
                "Из чата можно открыть папку, текстовый файл, документ или изображение.",
            );
        }
        let checked = (|| {
            let _ancestors = pin_directory_tree(if self.directory {
                target
            } else {
                target.parent().ok_or(io::ErrorKind::InvalidInput)?
            })?;
            let file = if self.directory {
                open_local(&path, false)?
            } else {
                pin_file(&path)?
            };
            let metadata = file.metadata()?;
            if !(self.directory && metadata.is_dir() || !self.directory && metadata.is_file()) {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            if stop.load(Ordering::Acquire) {
                return Ok(ToolResult::error("cancelled", "Открытие отменено."));
            }
            Ok(match open(&path) {
                Ok(()) => ToolResult::resource(
                    format!("Windows приняла запрос на открытие «{path}»."),
                    path.clone(),
                ),
                Err(result) => result,
            })
        })();
        checked.unwrap_or_else(|_: io::Error| {
            ToolResult::error(
                "path_unavailable",
                "Локальный объект нужного типа недоступен или находится за перенаправлением.",
            )
        })
    }
}

fn data_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "txt"
                    | "md"
                    | "csv"
                    | "log"
                    | "pdf"
                    | "docx"
                    | "xlsx"
                    | "pptx"
                    | "png"
                    | "jpg"
                    | "jpeg"
                    | "webp"
                    | "bmp"
            )
        })
}

#[cfg(windows)]
pub(super) fn windows_open(path: &str) -> Result<(), ToolResult> {
    use windows::{
        core::{w, PCWSTR},
        Win32::{
            System::Com::{
                CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
            },
            UI::Shell::{
                ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
            },
        },
    };

    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }
        .ok()
        .map_err(|_| {
            ToolResult::error(
                "shell_unavailable",
                "Не удалось обратиться к оболочке Windows.",
            )
        })?;
    let _apartment = Apartment;
    let wide: Vec<_> = path.encode_utf16().chain([0]).collect();
    let mut execute = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("open"),
        lpFile: PCWSTR(wide.as_ptr()),
        nShow: 1, // SW_SHOWNORMAL
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut execute) }.map_err(|_| {
        ToolResult::partial(
            "shell_open_unconfirmed",
            format!("Windows не подтвердила открытие «{path}»."),
        )
    })
}

#[cfg(not(windows))]
pub(super) fn windows_open(_: &str) -> Result<(), ToolResult> {
    Err(ToolResult::error(
        "shell_unavailable",
        "Требуется оболочка Windows.",
    ))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::{cell::RefCell, fs};

    #[test]
    fn only_a_current_explicit_data_path_can_reach_the_shell() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("заметка.txt");
        fs::write(&file, "тест").unwrap();
        let raw = file.to_str().unwrap();
        let stop = AtomicBool::new(false);
        let calls = RefCell::new(Vec::new());
        let open = |path: &str| {
            calls.borrow_mut().push(path.to_owned());
            Ok(())
        };
        assert!(Request::parse(&format!("Напиши пример: «открой файл {raw}»")).is_none());
        assert!(Request::parse(&format!("Открой файл «{raw}» и запусти скрипт")).is_none());
        let executable = file.with_extension("exe");
        fs::write(&executable, "fixture").unwrap();
        let request = Request::parse(&format!("Открой файл «{}»", executable.display())).unwrap();
        assert_eq!(
            request.dispatch(&stop, open).error_code,
            Some("unsupported_open_type")
        );
        let request = Request::parse(&format!("Открой файл «{raw}»")).unwrap();
        assert_eq!(
            request.dispatch(&AtomicBool::new(true), open).error_code,
            Some("cancelled")
        );
        assert!(calls.borrow().is_empty());
        assert_eq!(request.dispatch(&stop, open).outcome, "ok");
        let folder = directory.path().to_str().unwrap();
        let request = Request::parse(&format!("Открой папку «{folder}»")).unwrap();
        assert_eq!(request.dispatch(&stop, open).outcome, "ok");
        assert_eq!(*calls.borrow(), [raw, folder]);
    }
}
