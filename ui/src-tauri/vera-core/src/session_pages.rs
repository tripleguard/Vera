use super::{History, Kernel, SessionAction};
use serde_json::Value;

impl Kernel {
    // The page connection may update derived FTS data. Release it before
    // sampling the task queue so that cancellation never waits on this lock.
    pub(super) fn browse_sessions(&self, action: SessionAction) -> Result<Value, String> {
        use rusqlite::OpenFlags;
        let mut slot = self.session_pages.lock().unwrap();
        if slot.is_none() {
            let db = rusqlite::Connection::open_with_flags(
                self.profile_dir.join("vera.db"),
                OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )
            .map_err(|e| e.to_string())?;
            db.busy_timeout(std::time::Duration::from_secs(10))
                .and_then(|_| {
                    db.execute_batch("PRAGMA synchronous=NORMAL; PRAGMA cache_size=-512;")
                })
                .map_err(|e| e.to_string())?;
            *slot = Some(db);
        }
        let mut result = History::browse(slot.as_mut().unwrap(), action, |_| None)?;
        drop(slot);
        if let Some(rows) = result.get_mut("sessions").and_then(Value::as_array_mut) {
            let active: Vec<_> = {
                let inner = self.inner.lock().unwrap();
                inner
                    .active
                    .iter()
                    .map(|a| &a.request)
                    .chain(inner.queue.iter())
                    .map(|r| (r.session_id.clone(), r.task_id.clone()))
                    .collect()
            };
            for row in rows {
                if let Some((_, task)) = active.iter().find(|(id, _)| row["id"] == *id) {
                    row["active_task_id"] = Value::String(task.clone());
                }
            }
        }
        Ok(result)
    }
}
