//! Rewind only verified, journalled text writes. No shell, Git, recursive deletion,
//! symlink following or overwriting a newly created destination.
use super::{local_path, project, project_memory};
use serde::{Deserialize, Serialize};
use std::{
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Edit {
    pub path: String,
    pub before: Option<String>,
    pub after: String,
    pub order: i64,
}
fn error(s: &str) -> String {
    s.to_owned()
}
fn target(root: &Path, scope: &str, e: &Edit) -> Result<PathBuf, String> {
    if project_memory::scope(root).as_deref() != Some(scope) {
        return Err(error("workspace_changed"));
    }
    project::path(root, &e.path).ok_or_else(|| error("unsafe_path"))
}
fn is_missing(path: &Path) -> bool {
    matches!(std::fs::symlink_metadata(path),Err(ref e) if e.kind()==io::ErrorKind::NotFound)
}
fn read(path: &Path) -> Result<Option<String>, String> {
    if is_missing(path) {
        return Ok(None);
    }
    let mut text = String::new();
    local_path::pin_file(path.to_str().ok_or("unsafe_path")?)
        .map_err(|_| error("unreadable"))?
        .take(262145)
        .read_to_string(&mut text)
        .map_err(|_| error("unreadable"))?;
    if text.len() > 262144 || text.contains('\0') {
        return Err(error("unreadable"));
    }
    Ok(Some(text))
}
#[cfg(windows)]
fn move_new(src: &Path, dst: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_WRITE_THROUGH};
    let a: Vec<_> = src.as_os_str().encode_wide().chain([0]).collect();
    let b: Vec<_> = dst.as_os_str().encode_wide().chain([0]).collect();
    // No MOVEFILE_REPLACE_EXISTING: a file that appears concurrently is never overwritten.
    if unsafe { MoveFileExW(a.as_ptr(), b.as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0 {
        return Err(error("file_changed_or_busy"));
    }
    Ok(())
}
#[cfg(not(windows))]
fn move_new(_: &Path, _: &Path) -> Result<(), String> {
    Err(error("unsupported_platform"))
}
fn publish_new(path: &Path, value: &str) -> Result<(), String> {
    let dir = path.parent().ok_or("unsafe_path")?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|_| error("file_io"))?;
    tmp.write_all(value.as_bytes())
        .and_then(|_| tmp.as_file().sync_all())
        .map_err(|_| error("file_io"))?;
    tmp.persist_noclobber(path)
        .map_err(|_| error("destination_changed"))?;
    Ok(())
}
fn backup(path: &Path, token: &str, i: usize) -> Result<PathBuf, String> {
    if token.len() != 32 || !token.bytes().all(|c| c.is_ascii_hexdigit()) || i >= 128 {
        return Err(error("invalid_operation"));
    }
    Ok(path
        .parent()
        .ok_or("unsafe_path")?
        .join(format!(".vera-rewind-{token}-{i}.bak")))
}
pub(crate) fn check(root: &Path, scope: &str, e: &Edit) -> Result<(), String> {
    let path = target(root, scope, e)?;
    let _pins = local_path::pin_directory_tree(path.parent().ok_or("unsafe_path")?)
        .map_err(|_| error("unsafe_path"))?;
    if read(&path)?.as_ref() != Some(&e.after) {
        return Err(error("file_changed"));
    }
    Ok(())
}
// Durable recovery state is described by the pre-recorded operation and these exact byte images.
// backup absent + path==after: not started; backup==after + absent path: moved;
// backup==after + path==before: applied. Everything else is a conflict, not a permission.
pub(crate) fn resumable(
    root: &Path,
    scope: &str,
    e: &Edit,
    token: &str,
    i: usize,
) -> Result<(), String> {
    let p = target(root, scope, e)?;
    let _pins = local_path::pin_directory_tree(p.parent().ok_or("unsafe_path")?)
        .map_err(|_| error("unsafe_path"))?;
    let b = backup(&p, token, i)?;
    let current = read(&p)?;
    let scratch = b.with_extension("restore-tmp");
    if !is_missing(&scratch) {
        return Err(error("compensation_pending"));
    }
    match read(&b)? {
        None if current.as_ref() == Some(&e.after) => Ok(()),
        Some(s) if s == e.after && (current.is_none() || current == e.before) => Ok(()),
        _ => Err(error("recovery_conflict")),
    }
}
pub(crate) fn unstarted(
    root: &Path,
    scope: &str,
    e: &Edit,
    token: &str,
    i: usize,
) -> Result<(), String> {
    let p = target(root, scope, e)?;
    let _pins = local_path::pin_directory_tree(p.parent().ok_or("unsafe_path")?)
        .map_err(|_| error("unsafe_path"))?;
    let b = backup(&p, token, i)?;
    if !is_missing(&b) || !is_missing(&b.with_extension("restore-tmp")) {
        return Err(error("backup_collision"));
    }
    if read(&p)?.as_ref() != Some(&e.after) {
        return Err(error("file_changed"));
    }
    Ok(())
}
pub(crate) fn verify_applied(
    root: &Path,
    scope: &str,
    e: &Edit,
    token: &str,
    i: usize,
) -> Result<(), String> {
    let p = target(root, scope, e)?;
    let _pins = local_path::pin_directory_tree(p.parent().ok_or("unsafe_path")?)
        .map_err(|_| error("unsafe_path"))?;
    let b = backup(&p, token, i)?;
    if read(&b)?.as_ref() != Some(&e.after) || read(&p)? != e.before {
        return Err(error("file_changed"));
    }
    Ok(())
}
pub(crate) fn apply(
    root: &Path,
    scope: &str,
    e: &Edit,
    token: &str,
    i: usize,
) -> Result<(), String> {
    let p = target(root, scope, e)?;
    let _pins = local_path::pin_directory_tree(p.parent().ok_or("unsafe_path")?)
        .map_err(|_| error("unsafe_path"))?;
    let b = backup(&p, token, i)?;
    if !is_missing(&b.with_extension("restore-tmp")) {
        return Err(error("compensation_pending"));
    }
    if is_missing(&b) {
        if read(&p)?.as_ref() != Some(&e.after) {
            return Err(error("file_changed"));
        }
        move_new(&p, &b)?;
    }
    // Recheck the *moved* object. If an external editor won a race, put its bytes
    // back intact if the destination is still free, never overwrite a replacement.
    if read(&b)?.as_ref() != Some(&e.after) {
        if is_missing(&p) {
            let _ = move_new(&b, &p);
        }
        return Err(error("file_changed"));
    }
    let current = read(&p)?;
    if current != e.before {
        if current.is_some() {
            return Err(error("destination_changed"));
        }
        if let Some(before) = &e.before {
            publish_new(&p, before)?
        }
    }
    if read(&p)? != e.before {
        return Err(error("verification_failed"));
    }
    Ok(())
}
pub(crate) fn compensate(
    root: &Path,
    scope: &str,
    e: &Edit,
    token: &str,
    i: usize,
) -> Result<(), String> {
    let p = target(root, scope, e)?;
    let _pins = local_path::pin_directory_tree(p.parent().ok_or("unsafe_path")?)
        .map_err(|_| error("unsafe_path"))?;
    let b = backup(&p, token, i)?;
    let scratch = b.with_extension("restore-tmp");
    // Recovery after a crash between either move in compensation. Never replace
    // a destination that a human has recreated while Vera was closed.
    if !is_missing(&scratch) {
        if e.before.is_none() || read(&scratch)? != e.before {
            return Err(error("recovery_conflict"));
        }
        if is_missing(&b) {
            if read(&p)?.as_ref() != Some(&e.after) {
                return Err(error("recovery_conflict"));
            }
        } else {
            if read(&b)?.as_ref() != Some(&e.after) || !is_missing(&p) {
                return Err(error("recovery_conflict"));
            }
            move_new(&b, &p)?;
        }
        if read(&p)?.as_ref() != Some(&e.after) {
            return Err(error("recovery_conflict"));
        }
        std::fs::remove_file(&scratch).map_err(|_| error("recovery_conflict"))?;
        return Ok(());
    }
    if is_missing(&b) {
        return Ok(());
    }
    if read(&b)?.as_ref() != Some(&e.after) {
        return Err(error("recovery_conflict"));
    }
    if let Some(current) = read(&p)? {
        if Some(&current) != e.before.as_ref() {
            return Err(error("recovery_conflict"));
        }
        move_new(&p, &scratch)?;
        if read(&scratch)?.as_ref() != e.before.as_ref() {
            if is_missing(&p) {
                let _ = move_new(&scratch, &p);
            }
            return Err(error("recovery_conflict"));
        }
        if let Err(e) = move_new(&b, &p) {
            let _ = move_new(&scratch, &p);
            return Err(e);
        }
        // This is our private, verified temp, never a project path supplied by a model.
        if read(&scratch).ok().flatten().as_ref() == e.before.as_ref() {
            let _ = std::fs::remove_file(scratch);
        }
    } else {
        move_new(&b, &p)?
    }
    if read(&p)?.as_ref() != Some(&e.after) {
        return Err(error("recovery_conflict"));
    }
    Ok(())
}
pub(crate) fn cleanup(root: &Path, scope: &str, e: &Edit, token: &str, i: usize) -> bool {
    let Ok(p) = target(root, scope, e) else {
        return false;
    };
    let Some(dir) = p.parent() else { return false };
    let Ok(_pins) = local_path::pin_directory_tree(dir) else {
        return false;
    };
    let Ok(b) = backup(&p, token, i) else {
        return false;
    };
    if is_missing(&b) {
        return true;
    }
    if read(&b).ok().flatten().as_ref() == Some(&e.after) {
        return std::fs::remove_file(b).is_ok();
    }
    false
}

pub(crate) fn can_compensate(
    root: &Path,
    scope: &str,
    e: &Edit,
    token: &str,
    i: usize,
) -> Result<(), String> {
    let p = target(root, scope, e)?;
    let _pins = local_path::pin_directory_tree(p.parent().ok_or("unsafe_path")?)
        .map_err(|_| error("unsafe_path"))?;
    let b = backup(&p, token, i)?;
    let scratch = b.with_extension("restore-tmp");
    let current = read(&p)?;
    let prior = read(&b)?;
    let scratch = read(&scratch)?;
    let valid = match (prior, scratch) {
        (None, None) => current.as_ref() == Some(&e.after),
        (None, Some(ref s)) => e.before.as_ref() == Some(s) && current.as_ref() == Some(&e.after),
        (Some(ref b), None) => b == &e.after && (current.is_none() || current == e.before),
        (Some(ref b), Some(ref s)) => {
            b == &e.after && e.before.as_ref() == Some(s) && current.is_none()
        }
    };
    if valid {
        Ok(())
    } else {
        Err(error("recovery_conflict"))
    }
}
pub(crate) fn verify_compensated(
    root: &Path,
    scope: &str,
    e: &Edit,
    token: &str,
    i: usize,
) -> Result<(), String> {
    let p = target(root, scope, e)?;
    let _pins = local_path::pin_directory_tree(p.parent().ok_or("unsafe_path")?)
        .map_err(|_| error("unsafe_path"))?;
    let b = backup(&p, token, i)?;
    if read(&p)?.as_ref() != Some(&e.after)
        || !is_missing(&b)
        || !is_missing(&b.with_extension("restore-tmp"))
    {
        return Err(error("recovery_conflict"));
    }
    Ok(())
}
