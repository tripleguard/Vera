#[cfg(not(feature = "rust-chat"))]
#[path = "../vera-core/src/windows_name.rs"]
mod windows_name;
#[cfg(not(feature = "rust-chat"))]
use windows_name::valid_file_name;
#[cfg(feature = "rust-chat")]
use vera_core::valid_file_name;

use arboard::{Clipboard, ImageData};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    borrow::Cow,
    fs::{self, File, OpenOptions},
    io::{Cursor, ErrorKind, Read},
    path::{Component, Path, PathBuf, Prefix},
    time::UNIX_EPOCH,
};
use tauri::{ipc::Response, AppHandle, Manager, Url, Webview, WebviewWindow};
pub(crate) mod folder_browser;
mod office_preview;
use tauri_plugin_opener::OpenerExt;

const MAX_FILE: usize = 20 * 1024 * 1024;
const MAX_IMPORT: usize = 100 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "kebab-case")]
pub enum Operation {
    WorkspaceListDrives,
    WorkspaceParentFolder(PathBuf),
    WorkspaceConfirmFolder(PathBuf),
    WorkspaceListDirectory(PathBuf),
    WorkspaceCreateFile {
        root: PathBuf,
        directory: PathBuf,
        name: String,
    },
    WorkspaceOfficePreview { root: PathBuf, path: PathBuf, #[serde(default)] sheet: usize, #[serde(default)] page: usize },
    WorkspaceOpenFile(PathBuf),
    WorkspaceRevealItem(String),
    ProjectsList,
    ProjectsTrash(PathBuf),
    OpenExternalUrl(String),
    ClipboardWriteImage(String),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    name: String,
    path: PathBuf,
    is_directory: bool,
    size: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Project {
    name: String,
    path: PathBuf,
    size: u64,
    updated_at: u128,
}

fn error(err: impl std::fmt::Display) -> String {
    err.to_string()
}

fn absolute(path: &Path) -> Result<&Path, String> {
    if path.is_absolute()
        && matches!(path.components().next(), Some(Component::Prefix(p))
        if matches!(p.kind(), Prefix::Disk(_) | Prefix::UNC(..) | Prefix::VerbatimDisk(_) | Prefix::VerbatimUNC(..)))
    {
        Ok(path)
    } else {
        Err("Ожидается абсолютный путь к файлу или папке".into())
    }
}

fn entries(path: &Path) -> Result<Vec<Entry>, String> {
    Ok(fs::read_dir(absolute(path)?)
        .map_err(error)?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let meta = entry.metadata().ok()?;
            Some(Entry {
                name: entry.file_name().to_string_lossy().into_owned(),
                path: entry.path(),
                is_directory: meta.is_dir(),
                size: if meta.is_file() { meta.len() } else { 0 },
            })
        })
        .collect())
}

fn create_workspace_file(root: &Path, directory: &Path, name: &str) -> Result<Entry, String> {
    if !valid_file_name(name) {
        return Err("Укажите допустимое имя файла Windows без пути.".into());
    }
    let root = absolute(root)?.canonicalize().map_err(error)?;
    let target_dir = absolute(directory)?.canonicalize().map_err(error)?;
    if !root.is_dir() || !target_dir.is_dir() || !target_dir.starts_with(&root) {
        return Err("Папка находится вне выбранной рабочей области.".into());
    }

    // CREATE_NEW is atomic and refuses existing files, directories and links.
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(target_dir.join(name))
        .map_err(|err| {
            if err.kind() == ErrorKind::AlreadyExists {
                "Файл или папка с таким именем уже существует.".into()
            } else {
                format!("Не удалось создать файл: {err}")
            }
        })?;
    Ok(Entry {
        name: name.into(),
        path: directory.join(name),
        is_directory: false,
        size: 0,
    })
}

fn pptx(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pptx"))
}

fn projects_dir(app: &AppHandle) -> Result<PathBuf, String> {
    if let Some(directory) = crate::smoke_dir() {
        return Ok(directory.join("documents/Vera/Projects"));
    }
    Ok(app
        .path()
        .document_dir()
        .map_err(error)?
        .join("Vera/Projects"))
}

fn list_projects(dir: &Path) -> Result<Vec<Project>, String> {
    fs::create_dir_all(dir).map_err(error)?;
    for entry in fs::read_dir(dir.parent().unwrap())
        .map_err(error)?
        .filter_map(Result::ok)
    {
        let source = entry.path();
        if pptx(&source) && entry.file_type().is_ok_and(|ty| ty.is_file()) {
            let target = dir.join(entry.file_name());
            if !target.exists() && source.exists() {
                fs::rename(&source, &target).map_err(error)?;
            }
        }
    }
    let mut projects: Vec<_> = fs::read_dir(dir)
        .map_err(error)?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            if !pptx(&path) {
                return None;
            }
            let meta = entry.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            let updated_at = meta
                .modified()
                .ok()?
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis();
            Some(Project {
                name: entry.file_name().to_string_lossy().into_owned(),
                path,
                size: meta.len(),
                updated_at,
            })
        })
        .collect();
    projects.sort_by_key(|p| std::cmp::Reverse(p.updated_at));
    Ok(projects)
}

fn project_to_trash(dir: &Path, path: &Path) -> Result<(), String> {
    let path = absolute(path)?;
    if !pptx(path)
        || !fs::symlink_metadata(path)
            .map_err(error)?
            .file_type()
            .is_file()
    {
        return Err("Файл проекта не найден".into());
    }
    if path.canonicalize().map_err(error)?.parent()
        != Some(dir.canonicalize().map_err(error)?.as_path())
    {
        return Err("Файл находится вне папки проектов".into());
    }
    trash::delete(path).map_err(error)
}

fn copy_image(value: &str) -> Result<(), String> {
    let (header, body) = value.split_once(',').ok_or("Неверный формат изображения")?;
    if !header.starts_with("data:image/")
        || !header.ends_with(";base64")
        || body.len() > MAX_FILE.div_ceil(3) * 4
    {
        return Err("Неверный формат или размер изображения".into());
    }
    let bytes = STANDARD.decode(body).map_err(error)?;
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(error)?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(128 * 1024 * 1024);
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    reader.limits(limits);
    let image = reader.decode().map_err(error)?.into_rgba8();
    Clipboard::new()
        .map_err(error)?
        .set_image(ImageData {
            width: image.width() as usize,
            height: image.height() as usize,
            bytes: Cow::Owned(image.into_raw()),
        })
        .map_err(error)
}

fn external_url(raw: &str) -> Result<Url, String> {
    let url = Url::parse(raw).map_err(error)?;
    if matches!(url.scheme(), "http" | "https") && url.host().is_some() {
        Ok(url)
    } else {
        Err("Допустимы только HTTP и HTTPS".into())
    }
}

fn readable_file(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let path = absolute(path)?;
    let metadata = fs::metadata(path).map_err(error)?;
    if !metadata.is_file() {
        return Err("Путь не указывает на файл".into());
    }
    if metadata.len() > limit as u64 {
        return Err(format!("Файл превышает лимит {} МБ", limit / 1024 / 1024));
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    File::open(path)
        .map_err(error)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(error)?;
    if bytes.len() > limit {
        return Err(format!("Файл превышает лимит {} МБ", limit / 1024 / 1024));
    }
    Ok(bytes)
}

#[tauri::command]
pub async fn read_workspace_file(caller: Webview, path: PathBuf) -> Result<Response, String> {
    crate::chat_webview_only(&caller)?;
    tauri::async_runtime::spawn_blocking(move || readable_file(&path, MAX_FILE).map(Response::new))
        .await
        .map_err(error)?
}

#[tauri::command]
pub async fn read_legacy_import(app: AppHandle, window: WebviewWindow) -> Result<Response, String> {
    crate::chat_only(&window)?;
    let path = app
        .state::<crate::Desktop>()
        .profile
        .join(crate::LEGACY_IMPORT);
    tauri::async_runtime::spawn_blocking(move || {
        readable_file(&path, MAX_IMPORT).map(Response::new)
    })
    .await
    .map_err(error)?
}

#[tauri::command]
pub fn finish_legacy_import(app: AppHandle, window: WebviewWindow) -> Result<(), String> {
    crate::chat_only(&window)?;
    let state = app.state::<crate::Desktop>();
    fs::rename(
        state.profile.join(crate::LEGACY_IMPORT),
        state.profile.join("legacy-import.applied.json"),
    )
    .map_err(error)
}

#[tauri::command]
pub async fn desktop_files(
    app: AppHandle,
    caller: Webview,
    action: Operation,
) -> Result<Value, String> {
    crate::chat_webview_only(&caller)?;
    tauri::async_runtime::spawn_blocking(move || match action {
        Operation::WorkspaceListDrives => Ok(json!(folder_browser::drive_list()?)),
        Operation::WorkspaceParentFolder(path) => Ok(json!(folder_browser::parent(&path)?)),
        Operation::WorkspaceConfirmFolder(path) => Ok(json!(folder_browser::confirm(path)?)),
        Operation::WorkspaceListDirectory(path) => Ok(json!(entries(&path)?)),
        Operation::WorkspaceCreateFile {
            root,
            directory,
            name,
        } => Ok(json!(create_workspace_file(&root, &directory, &name)?)),
        Operation::WorkspaceOfficePreview { root, path, sheet, page } => serde_json::to_value(office_preview::load(&root, &path, sheet, page)?).map_err(error),
        Operation::WorkspaceOpenFile(path) => {
            if !absolute(&path)?.exists() {
                return Err("Файл или папка не найдены".into());
            }
            app.opener()
                .open_path(path.to_string_lossy(), None::<&str>)
                .map_err(error)?;
            Ok(json!(true))
        }
        Operation::WorkspaceRevealItem(raw) => {
            let trimmed = raw.trim();
            let path = Path::new(
                trimmed
                    .rsplit_once(" (")
                    .filter(|(_, tail)| tail.ends_with(')'))
                    .map_or(trimmed, |(path, _)| path),
            );
            let path = if absolute(path).is_ok() && path.exists() {
                path.to_owned()
            } else {
                projects_dir(&app)?.join(path.file_name().ok_or("Путь не найден")?)
            };
            if !path.exists() {
                return Err("Путь не найден".into());
            }
            app.opener().reveal_item_in_dir(path).map_err(error)?;
            Ok(json!(true))
        }
        Operation::ProjectsList => {
            let state = app.state::<crate::Desktop>();
            let _guard = state.projects.lock().unwrap();
            Ok(json!(list_projects(&projects_dir(&app)?)?))
        }
        Operation::ProjectsTrash(path) => {
            let state = app.state::<crate::Desktop>();
            let _guard = state.projects.lock().unwrap();
            project_to_trash(&projects_dir(&app)?, &path)?;
            Ok(json!(true))
        }
        Operation::OpenExternalUrl(url) => {
            app.opener()
                .open_url(external_url(&url)?.to_string(), None::<&str>)
                .map_err(error)?;
            Ok(Value::Null)
        }
        Operation::ClipboardWriteImage(image) => {
            copy_image(&image)?;
            Ok(json!(true))
        }
    })
    .await
    .map_err(error)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_workspace_file_is_empty_and_never_overwrites_or_escapes_the_folder() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("workspace");
        let nested = root.join("проект");
        let outside = temp.path().join("outside");
        fs::create_dir_all(&nested).unwrap();
        fs::create_dir(&outside).unwrap();
        let file = create_workspace_file(&root, &nested, "index.html").unwrap();
        assert_eq!(file.path, nested.join("index.html"));
        assert_eq!(fs::read(&file.path).unwrap(), Vec::<u8>::new());
        fs::write(&file.path, "keep").unwrap();
        assert!(create_workspace_file(&root, &nested, "index.html").is_err());
        assert_eq!(fs::read_to_string(&file.path).unwrap(), "keep");
        assert!(create_workspace_file(&root, &outside, "no.txt").is_err());
        assert!(!outside.join("no.txt").exists());
        assert!(create_workspace_file(&root, &root.join("../outside"), "no.txt").is_err());
        for invalid in [
            "",
            "..",
            ".",
            "../no.txt",
            "a\\b.txt",
            "C:\\bad.txt",
            "file:stream",
            "CON.txt",
            "LPT¹.txt",
            "name.",
            "name ",
            "a?b",
        ] {
            assert!(
                create_workspace_file(&root, &root, invalid).is_err(),
                "{invalid}"
            );
        }
        for valid in [".gitignore", "README", "Новый файл.txt"] {
            assert!(
                create_workspace_file(&root, &root, valid).is_ok(),
                "{valid}"
            );
        }
    }

    #[test]
    fn files_are_binary_and_size_limited() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Отчёт.txt");
        fs::write(&path, [0, 255, 65]).unwrap();
        assert_eq!(readable_file(&path, MAX_FILE).unwrap(), [0, 255, 65]);
        File::create(&path)
            .unwrap()
            .set_len(MAX_FILE as u64 + 1)
            .unwrap();
        assert!(readable_file(&path, MAX_FILE).is_err());
        assert!(readable_file(Path::new("relative.txt"), MAX_FILE).is_err());
    }

    #[test]
    fn legacy_projects_move_without_overwriting_and_outside_files_cannot_be_trashed() {
        let dir = tempfile::tempdir().unwrap();
        let projects = dir.path().join("Projects");
        fs::create_dir(&projects).unwrap();
        let existing = projects.join("same.pptx");
        fs::write(&existing, "keep").unwrap();
        let legacy = dir.path().join("migrate.PPTX");
        let outside = dir.path().join("same.pptx");
        fs::write(&legacy, "legacy").unwrap();
        fs::write(&outside, "duplicate").unwrap();
        assert!(project_to_trash(&projects, &outside).is_err());
        assert_eq!(list_projects(&projects).unwrap().len(), 2);
        assert_eq!(fs::read_to_string(existing).unwrap(), "keep");
        assert_eq!(fs::read_to_string(outside).unwrap(), "duplicate");
        assert!(!legacy.exists());
    }

    #[test]
    fn links_require_http_or_https() {
        assert!(external_url("https://example.com").is_ok());
        assert!(external_url("file:///C:/Windows/").is_err());
        assert!(external_url("javascript:alert(1)").is_err());
    }
}
