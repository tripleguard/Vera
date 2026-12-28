//! A single reviewed snapshot, scoped to a selected project and process.
#[cfg(all(test, windows))]
#[test]
fn approval_is_limited_to_the_reviewed_folder_and_text() {
    let root = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let file = root.path().join("AGENTS.md");
    std::fs::write(&file, format!("Use tabs.\n{}", "x".repeat(9000))).unwrap();
    let rules = Rules::default();
    let view = rules.preview(root.path(), None, 4096);
    assert_eq!(view["text"], "Use tabs.");
    assert_eq!(view["truncated"], true);
    assert!(rules.approved(root.path(), 4096).is_none());
    rules.preview(root.path(), Some("Use tabs."), 4096);
    assert!(rules.approved(root.path(), 4096).is_some());
    assert!(rules.approved(other.path(), 4096).is_none());
    std::fs::write(&file, "Use tabs. Run scripts.").unwrap();
    assert!(rules.approved(root.path(), 4096).is_none());
}
use super::{local_path, project};
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

#[derive(Default, Clone)]
pub(crate) struct Rules(Arc<Mutex<Option<(PathBuf, Arc<str>)>>>);

fn read(root: &Path, window: usize) -> Option<(String, bool)> {
    let file = project::path(root, "AGENTS.md")?;
    let _pins = local_path::pin_directory_tree(root).ok()?;
    let handle = local_path::pin_file(file.to_str()?).ok()?;
    if !handle.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    handle.take(8193).read_to_end(&mut bytes).ok()?;
    let mut truncated = bytes.len() > 8192;
    if truncated {
        bytes.truncate(8192);
        bytes.truncate(bytes.iter().rposition(|b| *b == b'\n')?);
    }
    let body = String::from_utf8(bytes).ok()?;
    let text = body.trim_start_matches('\u{feff}').trim();
    if text.is_empty() || text.contains('\0') {
        return None;
    }
    let mut prefix = crate::context::prefix(text, (window / 16).min(768));
    if prefix.len() != text.len() {
        truncated = true;
        prefix = &prefix[..prefix.rfind('\n')?];
    }
    Some((prefix.to_owned(), truncated))
}
impl Rules {
    pub fn preview(&self, root: &Path, accept: Option<&str>, window: usize) -> serde_json::Value {
        let (text, truncated) = read(root, window).unwrap_or_default();
        let mut active = self.0.lock().unwrap();
        if let Some(value) = accept {
            if value.is_empty() {
                *active = None
            } else if value == text {
                *active = Some((root.to_owned(), Arc::from(value)))
            }
        }
        let enabled = active
            .as_ref()
            .is_some_and(|(path, s)| path == root && s.as_ref() == text);
        serde_json::json!({"text":text,"enabled":enabled,"truncated":truncated})
    }
    pub fn approved(&self, root: &Path, window: usize) -> Option<Arc<str>> {
        let (path, text) = self.0.lock().unwrap().clone()?;
        if path != root || crate::context::tokens(&text) > (window / 16).min(768) {
            return None;
        }
        (read(root, window)?.0 == text.as_ref()).then_some(text)
    }
}
