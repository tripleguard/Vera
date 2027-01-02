use super::ToolResult;
use std::{fs::File, io, io::Read, path::Path};

const MAX_PATH: usize = 1024;
const MAX_READ: u64 = 16 * 1024;
const MAX_TEXT: usize = 3072;

pub(crate) fn explicit_paths(text: &str, limit: usize) -> Vec<String> {
    let mut paths = Vec::new();
    for path in literals(text).into_iter().filter_map(local_path) {
        if !paths.iter().any(|old: &String| same_path(old, &path)) {
            paths.push(path);
            if paths.len() == limit {
                break;
            }
        }
    }
    paths
}

pub(super) fn path_token(token: &str) -> bool {
    drive_root(trim_token(token))
}

fn literals(mut text: &str) -> Vec<&str> {
    let mut entries = Vec::new();
    while let Some((at, quote, close)) = text.char_indices().find_map(|(at,ch)| path_quote_at(text, at, ch).map(|end|(at,ch,end))) {
        entries.extend(text[..at].split_whitespace().map(trim_token));
        text = &text[at + quote.len_utf8()..];
        let Some(end) = text.find(close) else {
            return entries;
        };
        entries.push(text[..end].trim());
        text = &text[end + close.len_utf8()..];
    }
    entries.extend(text.split_whitespace().map(trim_token));
    entries
}

pub(crate) fn end_quote(ch: char) -> Option<char> {
    match ch {
        '«' => Some('»'),
        '„' => Some('“'),
        '“' => Some('”'),
        '"' | '`' | '\'' => Some(ch),
        _ => None,
    }
}

// An angle pair is a delimiter only when the entire standalone token encloses
// a valid absolute local path. Never treat HTML or arbitrary <prose> as a path.
pub(crate) fn path_quote_at(text: &str, at: usize, ch: char) -> Option<char> {
    if ch != '<' { return end_quote(ch); }
    if at > 0 && !text[..at].chars().next_back()?.is_whitespace() { return None; }
    let rest = &text[at + 1..];
    if !drive_root(rest) { return None; }
    let bounded = &rest[..rest.floor_char_boundary((MAX_PATH + 1).min(rest.len()))];
    let end = bounded.find('>')?;
    if rest[end+1..].chars().next().is_some_and(|c| !c.is_whitespace() && !".,;!?)]}".contains(c)) { return None; }
    local_path(&rest[..end]).map(|_| '>')
}

pub(crate) fn quoted_literal(text: &str) -> Option<(&str, &str)> {
    let opening = text.chars().next()?;
    let closing = path_quote_at(text, 0, opening)?;
    let text = &text[opening.len_utf8()..];
    let end = text.find(closing)?;
    Some((&text[..end], &text[end + closing.len_utf8()..]))
}

fn trim_token(token: &str) -> &str {
    token
        .trim_start_matches(['(', '[', '{'])
        .trim_end_matches([')', ']', '}', '.', ',', ';', '!', '?'])
}

fn drive_root(text: &str) -> bool {
    matches!(text.as_bytes(), [letter, b':', b'\\' | b'/', ..] if letter.is_ascii_alphabetic())
}

pub(crate) fn local_path(text: &str) -> Option<String> {
    if text.len() > MAX_PATH || !drive_root(text) {
        return None;
    }
    let mut normalized = text.replace('/', "\\");
    if normalized.len() > 3 && normalized.ends_with('\\') {
        normalized.pop();
    }
    let tail = &normalized[3..];
    if !tail.is_empty() && !tail.split('\\').all(crate::windows_name::valid_component) {
        return None;
    }
    Some(normalized)
}

// Decode only presentation differences in a model-supplied argument. Never use
// this as authority: match the result to the original user/offer literal first.
pub(crate) fn argument_path(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.len() > MAX_PATH * 2 + 8 { return None; }
    let raw = match raw.chars().next().and_then(|ch| path_quote_at(raw, 0, ch)) {
        Some(_) => {
            let (literal, tail) = quoted_literal(raw)?;
            if !tail.is_empty() { return None; }
            literal
        }
        None => raw,
    };
    if !drive_root(raw) { return None; }
    let mut path = String::with_capacity(raw.len().min(MAX_PATH + 1));
    for ch in raw.chars() {
        if matches!(ch, '/' | '\\') {
            if !path.ends_with('\\') { path.push('\\'); }
        } else {
            path.push(ch);
        }
    }
    local_path(&path)
}

// Only a genuine missing file can justify a scoped directory listing. Sharing
// violations, policy/permission errors and other I/O failures are not misses.
pub(super) fn open_error_code(err: &io::Error, missing: &'static str) -> &'static str {
    #[cfg(windows)]
    if matches!(err.raw_os_error(), Some(32 | 33)) { return "file_locked"; }
    match err.kind() {
        io::ErrorKind::NotFound => missing,
        io::ErrorKind::NotADirectory => "not_a_directory",
        io::ErrorKind::PermissionDenied => "access_denied",
        _ => "file_io",
    }
}

pub(super) fn open_error(err: &io::Error, missing: &'static str, hint: &str) -> ToolResult {
    let code = open_error_code(err, missing);
    ToolResult::error(code, match code {
        "file_locked" => "Файл занят другим приложением.",
        "not_a_directory" => "Один из компонентов пути не является папкой.",
        "access_denied" => "Доступ запрещён; не пытайся обойти ограничение.",
        "file_io" => "Не удалось безопасно открыть файл или папку.",
        _ => hint,
    })
}

pub(super) fn execute(raw: &str, user_text: &str, read: bool) -> ToolResult {
    let Some(requested) = argument_path(raw) else {
        return ToolResult::error(
            "invalid_path",
            "Аргумент path должен содержать полный путь из списка текущего запроса.",
        );
    };
    let Some(path) = literals(user_text)
        .into_iter()
        .filter_map(local_path)
        .find(|candidate| same_path(candidate, &requested))
    else {
        return ToolResult::error(
            "path_not_requested",
            "Этот путь не запрашивался. Не обращайся к нему: path может содержать только путь из запроса.",
        );
    };
    if read
        && !Path::new(&path)
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                [
                    "txt", "md", "markdown", "csv", "tsv", "log", "json", "ini", "toml", "yaml",
                    "yml",
                ]
                .iter()
                .any(|allowed| ext.eq_ignore_ascii_case(allowed))
            })
    {
        return ToolResult::error(
            "unsupported_format",
            "Укажите поддерживаемый текстовый файл.",
        );
    }
    match open_local(&path, read) {
        Ok(file) if read => read_text(file, &path),
        Ok(file) => match file.metadata() {
            Ok(metadata) if metadata.is_file() => ToolResult::ok(format!("Файл найден: {path}")),
            Ok(metadata) if metadata.is_dir() => ToolResult::ok(format!("Папка найдена: {path}")),
            _ => ToolResult::error("invalid_path", "Поддерживаются обычные файлы и папки."),
        },
        Err(err) => open_error(&err, "not_found", "По указанному пути ничего не найдено. Проверьте адрес."),
    }
}

#[cfg(windows)]
pub(crate) fn same_path(left: &str, right: &str) -> bool {
    use windows_sys::Win32::Globalization::{CompareStringOrdinal, CSTR_EQUAL};
    if left == right {
        return true;
    }
    let left: Vec<_> = left.encode_utf16().collect();
    let right: Vec<_> = right.encode_utf16().collect();
    unsafe {
        CompareStringOrdinal(
            left.as_ptr(),
            left.len() as i32,
            right.as_ptr(),
            right.len() as i32,
            1,
        ) == CSTR_EQUAL
    }
}

#[cfg(not(windows))]
pub(crate) fn same_path(left: &str, right: &str) -> bool {
    left == right
}

#[cfg(windows)]
pub(crate) fn open_local(path: &str, read: bool) -> io::Result<File> {
    open_local_shared(path, read, true, true)
}

#[cfg(windows)]
pub(super) fn pin_file(path: &str) -> io::Result<File> {
    open_local_shared(path, true, false, true)
}

#[cfg(not(windows))]
pub(super) fn pin_file(_: &str) -> io::Result<File> {
    Err(io::ErrorKind::Unsupported.into())
}

// Executables and launch shortcuts remain byte-stable through ShellExecute;
// do not permit another process to replace, delete or rewrite a pinned target.
#[cfg(windows)]
pub(super) fn pin_launch_file(path: &str) -> io::Result<File> {
    open_local_shared(path, true, false, false)
}
#[cfg(not(windows))]
pub(super) fn pin_launch_file(_: &str) -> io::Result<File> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(windows)]
pub(super) fn pin_directory(path: &Path) -> io::Result<File> {
    let raw = path.to_str().ok_or(io::ErrorKind::InvalidInput)?;
    let pinned = open_local_shared(raw, false, false, true)?;
    if !pinned.metadata()?.is_dir() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    Ok(pinned)
}

#[cfg(not(windows))]
pub(super) fn pin_directory(_: &Path) -> io::Result<File> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(windows)]
pub(crate) fn pin_directory_tree(path: &Path) -> io::Result<Vec<File>> {
    let mut ancestors: Vec<_> = path.ancestors().collect();
    ancestors.reverse();
    ancestors
        .into_iter()
        .filter(|ancestor| ancestor.parent().is_some())
        .map(pin_directory)
        .collect()
}

#[cfg(not(windows))]
pub(crate) fn pin_directory_tree(_: &Path) -> io::Result<Vec<File>> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(windows)]
fn open_local_shared(path: &str, read: bool, share_delete: bool, share_write: bool) -> io::Result<File> {
    use std::{
        fs,
        os::windows::{
            ffi::OsStrExt,
            fs::{MetadataExt, OpenOptionsExt},
            io::AsRawHandle,
        },
    };
    use windows_sys::Win32::{
        Storage::FileSystem::{
            GetDriveTypeW, GetFinalPathNameByHandleW, FILE_ATTRIBUTE_REPARSE_POINT,
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY,
            FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
        },
        System::WindowsProgramming::{DRIVE_CDROM, DRIVE_FIXED, DRIVE_RAMDISK, DRIVE_REMOVABLE},
    };
    let denied = || io::Error::from(io::ErrorKind::PermissionDenied);
    let root: Vec<_> = Path::new(&path[..3])
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect();
    if !matches!(
        unsafe { GetDriveTypeW(root.as_ptr()) },
        DRIVE_FIXED | DRIVE_REMOVABLE | DRIVE_CDROM | DRIVE_RAMDISK
    ) {
        return Err(denied());
    }
    let mut ancestors: Vec<_> = Path::new(path).ancestors().collect();
    ancestors.reverse();
    for ancestor in ancestors {
        let metadata = fs::symlink_metadata(ancestor)?;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(denied());
        }
    }
    let mut options = fs::OpenOptions::new();
    options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS);
    if !share_delete {
        options.share_mode(FILE_SHARE_READ | if share_write { FILE_SHARE_WRITE } else { 0 });
    }
    if read {
        options.read(true);
    } else if !share_delete {
        options.access_mode(FILE_LIST_DIRECTORY);
    } else {
        options.access_mode(FILE_READ_ATTRIBUTES);
    }
    let file = options.open(path)?;
    let mut actual = vec![0u16; MAX_PATH + 8];
    // Validate the opened handle before reading bytes, even if an ancestor changed during open.
    let count = unsafe {
        GetFinalPathNameByHandleW(
            file.as_raw_handle(),
            actual.as_mut_ptr(),
            actual.len() as u32,
            0,
        )
    } as usize;
    if count == 0 || count >= actual.len() {
        return Err(denied());
    }
    let actual = String::from_utf16(&actual[..count]).map_err(|_| denied())?;
    if !same_path(actual.strip_prefix(r"\\?\").unwrap_or(&actual), path)
        || file.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    {
        return Err(denied());
    }
    Ok(file)
}

#[cfg(not(windows))]
pub(crate) fn open_local(_: &str, _: bool) -> io::Result<File> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

fn read_text(file: File, path: &str) -> ToolResult {
    if !file.metadata().is_ok_and(|metadata| metadata.is_file()) {
        return ToolResult::error("not_a_file", "Укажите путь к обычному текстовому файлу.");
    }
    let mut bytes = Vec::new();
    if file.take(MAX_READ + 1).read_to_end(&mut bytes).is_err() {
        let mut failure = ToolResult::error("file_io", "Не удалось прочитать файл.");
        failure.started = true;
        return failure;
    }
    let clipped = bytes.len() as u64 > MAX_READ;
    bytes.truncate(MAX_READ as usize);
    let Some(mut text) = decode(&bytes, clipped).filter(|text| {
        text.chars()
            .all(|ch| !ch.is_control() || matches!(ch, '\r' | '\n' | '\t'))
    }) else {
        let mut failure = ToolResult::error(
            "invalid_text",
            "Файл содержит неподдерживаемый текст или двоичные данные.",
        );
        failure.started = true;
        return failure;
    };
    let mut result = ToolResult::ok(format!("Прочитан файл: {path}"));
    if clipped || text.len() > MAX_TEXT {
        text.truncate(text.floor_char_boundary(MAX_TEXT.min(text.len())));
        result.outcome = "partial";
        result.error_code = Some("text_limit");
        result.message = format!("Прочитан начальный фрагмент файла: {path}");
    }
    result.detail = Some(text);
    result
}

pub(crate) fn decode(bytes: &[u8], clipped: bool) -> Option<String> {
    if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        let little = bytes[0] == 0xff;
        let chunks = bytes[2..].chunks_exact(2);
        if !chunks.remainder().is_empty() && !clipped {
            return None;
        }
        let mut units: Vec<_> = chunks
            .map(|chunk| {
                if little {
                    u16::from_le_bytes([chunk[0], chunk[1]])
                } else {
                    u16::from_be_bytes([chunk[0], chunk[1]])
                }
            })
            .collect();
        if clipped
            && units
                .last()
                .is_some_and(|last| (0xd800..=0xdbff).contains(last))
        {
            units.pop();
        }
        return String::from_utf16(&units).ok();
    }
    let utf8_bom = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]);
    let bytes = utf8_bom.unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(text.into()),
        Err(error) if clipped && error.error_len().is_none() => {
            std::str::from_utf8(&bytes[..error.valid_up_to()])
                .ok()
                .map(str::to_owned)
        }
        Err(_) if utf8_bom.is_none() => decode_1251(bytes),
        Err(_) => None,
    }
}

#[cfg(windows)]
pub(super) fn decode_1251(bytes: &[u8]) -> Option<String> {
    use windows_sys::Win32::Globalization::{MultiByteToWideChar, MB_ERR_INVALID_CHARS};
    let mut output = vec![0u16; bytes.len()];
    let count = unsafe {
        MultiByteToWideChar(
            1251,
            MB_ERR_INVALID_CHARS,
            bytes.as_ptr(),
            bytes.len() as i32,
            output.as_mut_ptr(),
            output.len() as i32,
        )
    };
    (count > 0)
        .then(|| String::from_utf16(&output[..count as usize]).ok())
        .flatten()
}

#[cfg(not(windows))]
pub(super) fn decode_1251(_: &[u8]) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn angle_quoted_user_address_is_one_path_not_markup_or_nested_prose() {
        assert_eq!(explicit_paths(r"Read <D:\notes\shift card.txt>, please.", 2), [r"D:\notes\shift card.txt"]);
        assert!(explicit_paths(r"Read <span>D:\notes\shift card.txt</span>.", 2).is_empty());
        assert!(explicit_paths(r"Read https://example.test/<D:/notes/data.txt>", 2).is_empty());
        assert!(explicit_paths(r"Read <D:\notes\..\other.txt>.", 2).is_empty());
        assert!(explicit_paths(r#""example: <D:\notes\shift card.txt>""#, 2).is_empty());
        assert!(explicit_paths(r"Read <D:\notes\shift card.txt", 2).is_empty());
        assert!(explicit_paths(r"Read <D:\notes\shift card.txt>suffix", 2).is_empty());
    }

    #[test]
    fn argument_spellings_require_the_same_authorized_drive_path() {
        for raw in [r#" "D:\\Project\\data one.txt" "#, "«D:/Project/data one.txt»", r"D:\Project\data one.txt"] {
            assert_eq!(argument_path(raw).as_deref(), Some(r"D:\Project\data one.txt"));
        }
        for raw in [r"data.txt", r"D:data.txt", r"\\server\share\a.txt", r"\\?\D:\a.txt", r"D:\p\..\a.txt", r"D:\p\NUL.txt", r"D:\p\a:stream", r#""D:\a.txt" "D:\b.txt""#] {
            assert!(argument_path(raw).is_none());
        }
        let location = r#"read "D:\Project\grant.txt""#;
        for raw in [r"D:\other\grant.txt", r#""D:\\Project\\other.txt""#] {
            assert_eq!(execute(raw, location, true).error_code, Some("path_not_requested"));
        }
    }

    #[test]
    fn quoted_literals_and_unsafe_paths() {
        assert_eq!(
            literals(r#"Прочитай «D:\русские файлы\факт.txt», затем D:/факт.txt. "#),
            [
                "Прочитай",
                r"D:\русские файлы\факт.txt",
                "",
                "затем",
                "D:/факт.txt"
            ]
        );
        for path in [
            r"D:\..\private.txt",
            r"\\server\share\file.txt",
            r"\\?\GLOBALROOT\file",
            r"D:\file.txt:secret",
            r"D:\NUL.txt",
            r"D:\folder.\private.txt",
        ] {
            assert!(local_path(path).is_none(), "{path}");
        }
        assert_eq!(
            execute(r"D:\safe.txt", r#"Прочитай D:\safe.txt.bak"#, true).error_code,
            Some("path_not_requested")
        );
        assert_eq!(
            execute(r"D:\safe.txt", r#"Прочитай «это пример D:\safe.txt»"#, true).error_code,
            Some("path_not_requested")
        );
    }

    #[cfg(windows)]
    #[test]
    fn reads_windows_text_and_limits_preview_without_splitting_utf8() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("текст проверки.txt");
        let path = source.to_str().unwrap();
        let prompt = format!("Прочитай «{path}».");

        std::fs::write(&source, b"\xcf\xf0\xe8\xe2\xe5\xf2").unwrap();
        assert_eq!(
            execute(path, &prompt, true).detail.as_deref(),
            Some("Привет")
        );
        let encoded: Vec<_> = [0xff, 0xfe]
            .into_iter()
            .chain("Привет".encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        std::fs::write(&source, encoded).unwrap();
        assert_eq!(
            execute(path, &prompt, true).detail.as_deref(),
            Some("Привет")
        );

        std::fs::write(&source, format!("!{}", "Я".repeat(12_000))).unwrap();
        let preview = execute(path, &prompt, true);
        assert_eq!(preview.outcome, "partial");
        assert_eq!(preview.detail.unwrap().len(), MAX_TEXT - 1);
        std::fs::write(&source, b"bad\0text").unwrap();
        assert_eq!(
            execute(path, &prompt, true).error_code,
            Some("invalid_text")
        );
    }
}
