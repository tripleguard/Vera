use crate::Profile;
use rusqlite::{Connection, OpenFlags};
use std::{fs, io, path::Path};

fn is_reparse(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    let reparse = {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    };
    #[cfg(not(windows))]
    let reparse = meta.is_symlink();
    reparse
}

fn checked_directory(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_dir() || is_reparse(&meta) {
        return Err(io::Error::other("Недопустимый каталог вложений."));
    }
    Ok(())
}

fn copy_entry(source: &Path, target: &Path, depth: u8) -> io::Result<()> {
    let meta = fs::symlink_metadata(source)?;
    if depth > 24 || is_reparse(&meta) {
        return Err(io::Error::other(
            "Копирование профиля не поддерживает ссылки и переходы между каталогами.",
        ));
    }
    if meta.is_file() {
        fs::copy(source, target)?;
    } else if meta.is_dir() {
        fs::create_dir(target)?;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            let name = entry.file_name();
            if matches!(
                name.to_str(),
                Some("Cache" | "Code Cache" | "GPUCache" | "Crashpad")
            ) {
                continue;
            }
            copy_entry(&entry.path(), &target.join(name), depth + 1)?;
        }
    }
    Ok(())
}

/// Copy a closed profile while holding the lock shared with legacy versions.
pub fn copy_profile(source_base: &Path, target_base: &Path) -> Result<(), String> {
    if !source_base.is_absolute() || !target_base.is_absolute() {
        return Err("Укажите абсолютный путь к корню профиля.".into());
    }
    let source = source_base.join("Vera");
    let source_data = source.join("data");
    checked_directory(&source)
        .and_then(|_| checked_directory(&source_data))
        .map_err(|e| e.to_string())?;
    let _source_lock = Profile::lock_existing(&source_data)?;
    let target = target_base.join("Vera");
    if target.try_exists().map_err(|e| e.to_string())? {
        return Err("Профиль назначения уже существует. Выберите новый каталог для копии.".into());
    }
    fs::create_dir_all(target_base).map_err(|e| e.to_string())?;
    checked_directory(target_base).map_err(|e| e.to_string())?;
    let staging = tempfile::Builder::new()
        .prefix(".vera-import-")
        .tempdir_in(target_base)
        .map_err(|e| e.to_string())?;
    let candidate = staging.path().join("Vera");
    let data = candidate.join("data");
    fs::create_dir_all(&data).map_err(|e| e.to_string())?;
    let copy_optional = |source: &Path, target: &Path| match copy_entry(source, target, 0) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound && !source.exists() => Ok(()),
        Err(error) => Err(format!(
            "Не удалось скопировать {}: {error}",
            source.display()
        )),
    };
    // Preserve user-authored files when importing existing profiles.
    for name in [
        "config.json",
        "memory.json",
        "CORE.md",
        "IDENTITY.md",
        "SOUL.md",
        "TOOLS.md",
        "USER.md",
        "system_prompt.txt",
        "vera.db",
        "vera.db-wal",
        "heartbeat_tasks.json",
        "reminders.json",
        "scheduled_apps.json",
        "attachments",
        "uploads",
        "llama-runtime",
        "audit",
    ] {
        copy_optional(&source_data.join(name), &data.join(name))?;
    }
    copy_optional(&source.join("desktop"), &candidate.join("desktop"))?;
    copy_optional(&source.join("skills"), &candidate.join("skills"))?;
    if data.join("vera.db").is_file() {
        let db =
            Connection::open_with_flags(data.join("vera.db"), OpenFlags::SQLITE_OPEN_READ_WRITE)
                .map_err(|e| e.to_string())?;
        let integrity: String = db
            .query_row("PRAGMA quick_check", [], |row| row.get(0))
            .map_err(|e| e.to_string())?;
        if integrity != "ok" {
            return Err("В копии не прошла проверка SQLite.".into());
        }
    }
    fs::rename(candidate, target).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_committed_wal_and_never_replaces_a_profile() {
        let sandbox = tempfile::tempdir().unwrap();
        let source = sandbox.path().join("source");
        let target = sandbox.path().join("pilot");
        let data = source.join("Vera/data");
        let profile = Profile::open(&data).unwrap();
        fs::write(data.join("memory.json"), br#"{"profile":{"name":"Example"}}"#).unwrap();
        fs::write(data.join("system_prompt.txt"), b"Keep me").unwrap();
        let skill = source.join("Vera/skills/example");
        fs::create_dir_all(&skill).unwrap();
        fs::write(skill.join("SKILL.md"), b"# Example").unwrap();
        let db = Connection::open(data.join("vera.db")).unwrap();
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; CREATE TABLE fixture (value TEXT); INSERT INTO fixture VALUES('from WAL');").unwrap();
        assert!(data.join("vera.db-wal").is_file());
        assert!(copy_profile(&source, &target).is_err());
        drop(profile);
        copy_profile(&source, &target).unwrap();
        let saved = target.join("Vera/data");
        assert_eq!(fs::read(saved.join("system_prompt.txt")).unwrap(), b"Keep me");
        assert!(saved.join("memory.json").is_file());
        assert_eq!(
            fs::read(target.join("Vera/skills/example/SKILL.md")).unwrap(),
            b"# Example"
        );
        assert!(copy_profile(&source, &target).is_err());
        let cloned = Connection::open(saved.join("vera.db")).unwrap();
        assert_eq!(cloned.query_row("SELECT value FROM fixture", [], |row| row.get::<_, String>(0)).unwrap(), "from WAL");
    }
}
