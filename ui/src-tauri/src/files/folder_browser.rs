//! Read-only navigation for the trusted chat window's user-operated folder picker.
//! This is deliberately not a kernel tool and never modifies a workspace grant.
use serde::Serialize;
use std::{
    fs, io,
    os::windows::ffi::OsStrExt,
    path::{Component, Path, PathBuf, Prefix},
};
use windows_sys::Win32::Storage::FileSystem::GetLogicalDrives;

#[derive(Serialize)]
pub(super) struct Folder {
    name: String,
    path: PathBuf,
}

fn io_code(error: io::Error) -> String {
    match error.kind() {
        io::ErrorKind::PermissionDenied => "folder_denied",
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => "folder_missing",
        _ => "folder_unavailable",
    }
    .into()
}

pub(super) fn validate(path: &Path) -> Result<(), String> {
    let mut parts = path.components();
    let allowed = matches!(parts.next(), Some(Component::Prefix(p))
        if matches!(p.kind(), Prefix::Disk(_) | Prefix::UNC(..) | Prefix::VerbatimDisk(_) | Prefix::VerbatimUNC(..)));
    if !allowed
        || !path.is_absolute()
        || path.as_os_str().encode_wide().count() > 32767
        || parts.any(|part| match part {
            Component::Normal(name) => !super::valid_file_name(&name.to_string_lossy()),
            Component::RootDir => false,
            _ => true,
        })
    {
        return Err("folder_invalid".into());
    }
    Ok(())
}

pub(crate) fn confirm(path: PathBuf) -> Result<PathBuf, String> {
    validate(&path)?;
    // Re-check at confirmation: it may have disappeared while the modal was open.
    fs::read_dir(&path).map_err(io_code)?;
    Ok(path)
}

pub(crate) fn cmd_cwd(path: PathBuf) -> Result<PathBuf, String> {
    // CMD silently falls back to Windows on UNC working directories. Never change or
    // map drives implicitly; the user can choose an already mapped drive instead.
    if matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..)))
    {
        return Err("folder_unc_cmd".into());
    }
    confirm(path)
}

pub(super) fn drive_list() -> Result<Vec<Folder>, String> {
    // Enumerate mounted letters only; don't open disks or probe network/optical media.
    let mask = unsafe { GetLogicalDrives() };
    if mask == 0 {
        return Err("folder_unavailable".into());
    }
    Ok((0..26)
        .filter(|n| mask & (1 << n) != 0)
        .map(|n| {
            let name = format!("{}:\\", char::from(b'A' + n));
            Folder {
                path: PathBuf::from(&name),
                name,
            }
        })
        .collect())
}

pub(super) fn parent(path: &Path) -> Result<Option<PathBuf>, String> {
    validate(path)?;
    Ok(path.parent().map(Path::to_owned))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cmd_requires_a_drive_letter_without_connecting_to_any_share() {
        assert_eq!(
            cmd_cwd(PathBuf::from(r"\\example.invalid\share")).unwrap_err(),
            "folder_unc_cmd"
        );
    }
    #[test]
    fn resolves_parent_and_confirms_existing_directories() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        for name in ["Alpha", "beta", "beta/child"] {
            fs::create_dir(base.join(name)).unwrap();
        }
        fs::write(base.join("not-a-folder.txt"), "not exposed").unwrap();
        assert_eq!(parent(&base.join("beta")).unwrap().as_deref(), Some(base));
        assert_eq!(confirm(base.join("beta")).unwrap(), base.join("beta"));
        assert!(confirm(base.join("not-a-folder.txt")).is_err());
        assert_eq!(confirm(base.join("gone")).unwrap_err(), "folder_missing");
        assert!(drive_list()
            .unwrap()
            .iter()
            .all(|f| f.path.is_absolute() && f.path.parent().is_none()));
        assert_eq!(parent(Path::new(r"D:\")).unwrap(), None);
        assert_eq!(
            parent(Path::new(r"D:\demo\test")).unwrap(),
            Some(PathBuf::from(r"D:\demo"))
        );
        for invalid in [
            r".",
            r"..",
            r"X:relative",
            r"C:\folder\..\Windows",
            r"\\.\pipe\something",
            r"\\?\GLOBALROOT\Device\something",
            r"C:\NUL",
        ] {
            assert!(validate(Path::new(invalid)).is_err(), "{invalid}");
        }
    }
}
