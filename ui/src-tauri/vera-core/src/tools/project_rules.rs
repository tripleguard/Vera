//! Only the explicitly selected local root. Never search ancestor or user directories.
use super::{local_path, project};
use std::{io::Read, path::Path};

#[derive(Debug)]
pub(crate) struct Document {
    pub text: String,
    pub truncated: bool,
}

pub(crate) fn read(root: &Path, window: usize, scope: &str) -> Option<Document> {
    let path = project::path(root, "AGENTS.md")?;
    let _pins = local_path::pin_directory_tree(root).ok()?;
    // Bind contents to the same folder identity as the selected workspace.
    // A rename/replacement between selecting the root and opening this file
    // must not attach rules from a different directory to the old session.
    if super::project_memory::scope(root)?.as_str() != scope {
        return None;
    }
    let file = local_path::pin_file(path.to_str()?).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut buf = Vec::new();
    file.take(8193).read_to_end(&mut buf).ok()?;
    let cut = buf.len() > 8192;
    buf.truncate(8192);
    let valid = match std::str::from_utf8(&buf) {
        Ok(v) => v,
        Err(e) if cut && e.error_len().is_none() => {
            std::str::from_utf8(&buf[..e.valid_up_to()]).ok()?
        }
        _ => return None,
    };
    let body = valid.trim_start_matches('\u{feff}').trim();
    if body.is_empty() || body.contains('\0') {
        return None;
    }
    let prefix = crate::context::prefix(body, (window / 16).min(768));
    let truncated = cut || prefix.len() != body.len();
    let prefix = if truncated {
        prefix
            .rsplit_once('\n')
            .map(|(p, _)| p.trim_end())
            .filter(|p| !p.is_empty())
            .unwrap_or(prefix)
    } else {
        prefix
    };
    (!prefix.is_empty()).then(|| Document {
        text: prefix.into(),
        truncated,
    })
}
impl Document {
    /// Escape template-looking markers; the entire payload stays in a user-role message.
    pub fn quoted(&self) -> String {
        serde_json::json!({"AGENTS.md":self.text})
            .to_string()
            .replace('<', r"\u003c")
            .replace('>', r"\u003e")
    }
}
pub(crate) fn enabled(db: &rusqlite::Connection, key: &str) -> Result<bool, String> {
    db.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM vera_disabled_rules WHERE folder=?1)",
        [key],
        |r| r.get(0),
    )
    .map_err(|e| e.to_string())
}
pub(crate) fn set_enabled(
    db: &rusqlite::Connection,
    key: &str,
    enabled: bool,
) -> Result<(), String> {
    let sql = if enabled {
        "DELETE FROM vera_disabled_rules WHERE folder=?1"
    } else {
        "INSERT OR IGNORE INTO vera_disabled_rules(folder) VALUES(?1)"
    };
    db.execute(sql, [key])
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    fn bounded_unicode_long_line_invalid_or_absent() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("AGENTS.md");
        let scope = super::super::project_memory::scope(dir.path()).unwrap();
        assert!(read(dir.path(), 8192, &scope).is_none());
        std::fs::write(&f, "😀".repeat(9000)).unwrap();
        let d = read(dir.path(), 4096, &scope).unwrap();
        assert!(d.truncated && !d.text.is_empty() && crate::context::tokens(&d.text) <= 256);
        std::fs::write(&f, b"hello\0world").unwrap();
        assert!(read(dir.path(), 8192, &scope).is_none());
        std::fs::write(&f, b"hello\xffworld").unwrap();
        assert!(read(dir.path(), 8192, &scope).is_none());
        std::fs::write(&f, "first\nsecond line\n".to_owned() + &"x".repeat(20000)).unwrap();
        let d = read(dir.path(), 4096, &scope).unwrap();
        assert_eq!(d.text, "first\nsecond line");
        assert!(d.truncated);
        let child = dir.path().join("nested");
        std::fs::create_dir(&child).unwrap();
        let child_scope = super::super::project_memory::scope(&child).unwrap();
        assert!(
            read(&child, 8192, &child_scope).is_none(),
            "no ancestor lookup"
        );
        std::fs::write(child.join("AGENTS.md"), "OTHER ROOT").unwrap();
        assert!(
            read(&child, 8192, &scope).is_none(),
            "different folder identity rejected"
        );
        assert_eq!(read(&child, 8192, &child_scope).unwrap().text, "OTHER ROOT");
    }
}
