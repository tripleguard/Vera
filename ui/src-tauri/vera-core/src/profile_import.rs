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
    // Copy only files used by the current Rust profile. The source stays intact.
    for name in [
        "config.json",
        "memory.json",
        "CORE.md",
        "system_prompt.txt",
        "vera.db",
        "vera.db-wal",
        "heartbeat_tasks.json",
        "reminders.json",
        "attachments",
        "llama-runtime",
    ] {
        copy_optional(&source_data.join(name), &data.join(name))?;
    }
    copy_optional(&source.join("desktop"), &candidate.join("desktop"))?;
    copy_optional(&source.join("skills"), &candidate.join("skills"))?;
    crate::skills::manager::copy_managed(&source_data,&data)?;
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

    const RETIRED_PROMPTS: [&str; 4] = ["IDENTITY.md", "SOUL.md", "TOOLS.md", "USER.md"];
    const RETIRED_PROFILE_ENTRIES: [&str; 4]=["scheduled_apps.json","uploads","audit","app_index.json"];

    #[test]
    fn fresh_profile_uses_embedded_prompt_without_retired_files() {
        let sandbox = tempfile::tempdir().unwrap();
        let data = sandbox.path().join("Vera/data");
        let profile = Profile::open(&data).unwrap();
        assert_eq!(profile.prompt().unwrap().content(), include_str!("default_prompt.md").trim());
        for name in RETIRED_PROMPTS.into_iter().chain(["CORE.md", "system_prompt.txt"]) {
            assert!(!data.join(name).exists(), "unexpected profile file: {name}");
        }
        assert!(data.join("config.json").is_file());
    }

    #[test]
    fn import_skips_retired_prompts_but_preserves_active_profile() {
        let sandbox = tempfile::tempdir().unwrap();
        let source = sandbox.path().join("source");
        let target = sandbox.path().join("pilot");
        let data = source.join("Vera/data");
        let profile = Profile::open(&data).unwrap();
        let config = fs::read(data.join("config.json")).unwrap();
        let memory = br#"{"profile":{"name":"Example"},"facts":[]}"#;
        let core = b"# Core\n\nExisting base";
        let custom = "Explicit override";
        fs::write(data.join("memory.json"), memory).unwrap();
        fs::write(data.join("CORE.md"), core).unwrap();
        profile.save_prompt(Some(custom)).unwrap();
        for name in RETIRED_PROMPTS.into_iter().chain(RETIRED_PROFILE_ENTRIES) {
            fs::write(data.join(name), b"Unused legacy fixture").unwrap();
        }
        let skill = source.join("Vera/skills/example");
        fs::create_dir_all(&skill).unwrap();
        fs::write(skill.join("SKILL.md"), b"# Example").unwrap();
        drop(profile);

        copy_profile(&source, &target).unwrap();
        let saved = target.join("Vera/data");
        for name in RETIRED_PROMPTS.into_iter().chain(RETIRED_PROFILE_ENTRIES) {
            assert!(!saved.join(name).exists(), "unused profile entry was copied: {name}");
            assert_eq!(fs::read(data.join(name)).unwrap(), b"Unused legacy fixture");
        }
        assert_eq!(fs::read(saved.join("config.json")).unwrap(), config);
        assert_eq!(fs::read(saved.join("memory.json")).unwrap(), memory);
        assert_eq!(fs::read(saved.join("CORE.md")).unwrap(), core);
        assert_eq!(fs::read(saved.join("system_prompt.txt")).unwrap(), custom.as_bytes());
        assert!(crate::skills::catalog(&saved).contains_key("example"));
        let memory = crate::memory::Memory::new(&saved).api(crate::memory::MemoryAction::Read).unwrap();
        assert_eq!(memory["profile"]["name"], "Example");
        let copied = Profile::open(&saved).unwrap();
        assert_eq!(copied.prompt().unwrap().content(), custom);
        copied.save_prompt(None).unwrap();
        assert_eq!(copied.prompt().unwrap().content(), "Existing base");
        assert_eq!(fs::read(data.join("system_prompt.txt")).unwrap(), custom.as_bytes());
    }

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
