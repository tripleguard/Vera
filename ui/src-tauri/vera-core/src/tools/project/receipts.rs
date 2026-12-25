use super::{local_path, path};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    io::Read,
    path::Path,
};

// One entry per successful write target, bounded by the turn's action limit.
// Detect changes between readback and completion without storing file bodies.
#[derive(Default)]
pub(crate) struct Writes(Vec<(String, u64)>);

fn fingerprint(bytes: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

#[cfg(all(test, windows))]
#[test]
fn only_latest_revision_at_the_requested_path_counts() {
    let rt=tokio::runtime::Builder::new_current_thread().build().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let mut writes = Writes::default();
    writes.record("src/a.js", "first");
    writes.record("src/a.js", "final");
    std::fs::write(root.join("a.js"), "final").unwrap();
    assert!(rt.block_on(writes.verify(root)).is_err());
    std::fs::create_dir(root.join("src")).unwrap();
    std::fs::write(root.join("src/a.js"), "final").unwrap();
    assert!(rt.block_on(writes.verify(root)).is_ok());
    std::fs::write(root.join("src/a.js"), "changed").unwrap();
    assert!(rt.block_on(writes.verify(root)).is_err());
}

impl Writes {
    pub fn record(&mut self, name: &str, text: &str) {
        self.0.retain(|(p, _)| !p.eq_ignore_ascii_case(name));
        self.0.push((name.to_owned(), fingerprint(text.as_bytes())));
    }

    /// Order-independent latest verified file revisions; no additional disk reads.
    pub(crate) fn progress_stamp(&self) -> u64 {
        let revisions=self.0.iter().fold(0u64,|acc,(path,version)| {
            let mut hash=DefaultHasher::new();
            path.hash(&mut hash);
            version.hash(&mut hash);
            acc ^ hash.finish()
        });
        let mut hash=DefaultHasher::new();
        self.0.len().hash(&mut hash);
        revisions.hash(&mut hash);
        hash.finish()
    }

    pub async fn verify(&self, root: &Path) -> Result<(), String> {
        if self.0.is_empty() {
            return Ok(());
        }
        let root = root.to_owned();
        let files = self.0.clone();
        tokio::task::spawn_blocking(move || {
            let mut buffer = Vec::new();
            for (name, expected) in files {
                buffer.clear();
                let ok = path(&root, &name).and_then(|p| {
                    let _dir = local_path::pin_directory_tree(p.parent()?).ok()?;
                    local_path::pin_file(p.to_str()?)
                        .ok()?
                        .take(262145)
                        .read_to_end(&mut buffer)
                        .ok()?;
                    Some(fingerprint(&buffer) == expected)
                });
                if ok != Some(true) {
                    return Err(name);
                }
            }
            Ok(())
        })
        .await
        .unwrap_or_else(|_| Err(".".into()))
    }

    pub fn list(&self) -> String {
        self.0
            .iter()
            .map(|(p, _)| format!("• `{p}`"))
            .collect::<Vec<_>>()
            .join("\n")
    }
}
