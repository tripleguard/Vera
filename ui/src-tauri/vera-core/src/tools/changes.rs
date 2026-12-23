//! Short local undo stack for Vera's verified file edits, never shell output.
use super::{local_path, project};
use std::{
    collections::VecDeque,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
};
#[derive(Default)]
pub(crate) struct History(Mutex<VecDeque<Revision>>);
struct Revision {
    id: String,
    root: PathBuf,
    rel: String,
    before: Option<String>,
    after: String,
}
impl Revision {
    fn bytes(&self) -> usize {
        self.before.as_ref().map_or(0, String::len) + self.after.len()
    }
    fn diff(&self) -> String {
        let original = self.before.as_deref().unwrap_or("");
        let offset = original
            .lines()
            .zip(self.after.lines())
            .take_while(|(l, r)| l == r)
            .count();
        let section = |s: &str, prefix: &str| {
            s.lines()
                .skip(offset)
                .take(4)
                .map(|l| format!("{prefix} {}\n", l.chars().take(100).collect::<String>()))
                .collect::<String>()
        };
        format!(
            "{} · {} · строка {}\n```diff\n{}{}```\n",
            self.rel,
            if self.before.is_none() {
                "создан"
            } else {
                "изменён"
            },
            offset + 1,
            section(original, "-"),
            section(&self.after, "+")
        )
    }
    fn undo(&self, stop: &AtomicBool) -> Option<String> {
        let path = project::path(&self.root, &self.rel)?;
        let dir = path.parent()?;
        let _pins = local_path::pin_directory_tree(dir).ok()?;
        let read = || -> Option<String> {
            let mut s = String::new();
            local_path::pin_file(path.to_str()?)
                .ok()?
                .take(262145)
                .read_to_string(&mut s)
                .ok()?;
            Some(s)
        };
        if stop.load(Ordering::Acquire) || read().as_ref() != Some(&self.after) {
            return None;
        }
        if let Some(before) = &self.before {
            let mut temp = tempfile::NamedTempFile::new_in(dir).ok()?;
            temp.write_all(before.as_bytes()).ok()?;
            temp.flush().ok()?;
            if stop.load(Ordering::Acquire) || read().as_ref() != Some(&self.after) {
                return None;
            }
            temp.persist(&path).ok()?;
            if read().as_ref() != Some(before) {
                return Some(
                    "Запись прошла, но восстановление не подтверждено. Проверьте файл.".into(),
                );
            }
            Some(format!("Восстановлен файл {}.", self.rel))
        } else {
            // Keep the new file recoverable, even on a concurrent external edit.
            let backup = dir.join(format!(".vera-undo-{}.bak", uuid::Uuid::new_v4().simple()));
            std::fs::rename(&path, &backup).ok()?;
            Some(format!(
                "Создание {} отменено. Резервная копия сохранена в {}.",
                self.rel,
                backup.display()
            ))
        }
    }
}
impl History {
    pub fn forget(&self, id: &str) {
        self.0.lock().unwrap().retain(|r| r.id != id)
    }
    pub fn push(&self, id: &str, root: &Path, rel: &str, before: Option<String>, after: String) {
        let mut q = self.0.lock().unwrap();
        q.push_back(Revision {
            id: id.into(),
            root: root.into(),
            rel: rel.into(),
            before,
            after,
        });
        while q.len() > 16 || q.iter().map(Revision::bytes).sum::<usize>() > 2097152 {
            q.pop_front();
        }
    }
    pub fn command(&self, id: &str, root: &Path, undo: Option<&str>, stop: &AtomicBool) -> String {
        let mut q = self.0.lock().unwrap();
        let matches = |r: &Revision| r.id == id && r.root == root;
        let none = "В этом чате для выбранной папки нет подходящих правок Веры.";
        if let Some(name) = undo {
            let Some(i) = q
                .iter()
                .rposition(|r| matches(r) && r.rel.replace('\\', "/") == name.replace('\\', "/"))
            else {
                return none.into();
            };
            let Some(note) = q[i].undo(stop) else {
                return "Откат пропущен. Файл изменился или недоступен.".into();
            };
            q.remove(i);
            return note;
        }
        let mut text = String::new();
        for rev in q.iter().rev().filter(|r| matches(r)) {
            text.push_str(&rev.diff());
        }
        if text.is_empty() {
            return none.into();
        }
        format!("Последние записи Веры, от новых к старым. Показаны фрагменты. Для отмены одной записи — /откат путь\n\n{text}")
    }
}
#[cfg(all(test, windows))]
#[test]
fn undo_only_own_edits() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("main.js");
    let h = History::default();
    let stop = AtomicBool::new(false);
    h.push("a", d.path(), "main.js", Some("old".into()), "new".into());
    std::fs::write(&file, "external").unwrap();
    let undo = |id| h.command(id, d.path(), Some("main.js"), &stop);
    assert!(undo("a").contains("пропущен"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "external");
    std::fs::write(&file, "new").unwrap();
    assert!(undo("b").contains("нет"));
    assert!(undo("a").contains("Восстановлен"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "old");
}
