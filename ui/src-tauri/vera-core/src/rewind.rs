//! A message rewind archives an immutable transcript suffix, rotates its context epoch,
//! and optionally reverts only verified native text edits. No shell/Git resets.
use crate::{
    history::History,
    tools::{
        project_memory,
        rewind_files::{self, Edit},
    },
    Language,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
pub(crate) const TABLES:&str="
CREATE TABLE IF NOT EXISTS rewind_file_edits(id INTEGER PRIMARY KEY AUTOINCREMENT,session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
 epoch TEXT NOT NULL,folder TEXT NOT NULL,source INTEGER NOT NULL,task TEXT NOT NULL,rel TEXT NOT NULL,path_key TEXT NOT NULL,
 before_text TEXT,after_text TEXT,bytes INTEGER NOT NULL,tracked INTEGER NOT NULL DEFAULT 1,active INTEGER NOT NULL DEFAULT 1);
CREATE INDEX IF NOT EXISTS rewind_turn_edits ON rewind_file_edits(session_id,epoch,source);
CREATE INDEX IF NOT EXISTS rewind_file_writers ON rewind_file_edits(folder,path_key,id);
CREATE TABLE IF NOT EXISTS session_rewinds(token TEXT PRIMARY KEY,session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,epoch TEXT NOT NULL,
 folder TEXT NOT NULL,target INTEGER NOT NULL,head INTEGER NOT NULL,status TEXT NOT NULL,created INTEGER NOT NULL,manifest TEXT,new_epoch TEXT);
CREATE INDEX IF NOT EXISTS rewind_operations ON session_rewinds(session_id,status,target);
CREATE TABLE IF NOT EXISTS rewind_archive(token TEXT NOT NULL REFERENCES session_rewinds(token) ON DELETE CASCADE,
 id INTEGER NOT NULL,role TEXT NOT NULL,content TEXT NOT NULL,created_at REAL NOT NULL,kind TEXT NOT NULL,metadata_json TEXT,PRIMARY KEY(token,id));
CREATE TABLE IF NOT EXISTS rewind_undo(token TEXT PRIMARY KEY REFERENCES session_rewinds(token) ON DELETE CASCADE,
 session_meta TEXT NOT NULL,plan TEXT,checkpoint TEXT,active_edits TEXT NOT NULL,journal_head INTEGER NOT NULL,root_path TEXT,result TEXT);
CREATE TABLE IF NOT EXISTS rewind_undo_paths(token TEXT NOT NULL REFERENCES rewind_undo(token) ON DELETE CASCADE,path_key TEXT NOT NULL,
 conflict INTEGER NOT NULL DEFAULT 0,PRIMARY KEY(token,path_key));
CREATE TRIGGER IF NOT EXISTS rewind_deleted_session_writers BEFORE DELETE ON sessions BEGIN
 UPDATE rewind_file_edits SET tracked=0,before_text=NULL,after_text=NULL,bytes=0
 WHERE rewind_file_edits.session_id<>OLD.id AND rewind_file_edits.active=1 AND rewind_file_edits.tracked=1 AND EXISTS(
 SELECT 1 FROM rewind_file_edits latest WHERE latest.session_id=OLD.id AND latest.active=1 AND latest.folder=rewind_file_edits.folder AND latest.path_key=rewind_file_edits.path_key AND latest.id>rewind_file_edits.id);
END;";
// Test-only hook immediately before committed file restores: no test thread
// touches the actual user's workspace or pauses a real model.
#[cfg(test)]
thread_local! {
    pub(crate) static BEFORE_RESTORE: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}
fn db_err(_: rusqlite::Error) -> String {
    "rewind_storage".into()
}
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
fn key(path: &str) -> String {
    path.replace('\\', "/").to_lowercase()
}
pub(crate) fn record_file(
    profile: &Path,
    session: &str,
    epoch: &str,
    source: u64,
    task: &str,
    root: &Path,
    rel: &str,
    before: Option<&str>,
    after: &str,
) -> Result<(), String> {
    let folder = project_memory::scope(root).ok_or("workspace_changed")?;
    if crate::tools::project::path(root, rel).is_none()
        || before.is_some_and(|s| s.len() > 262144)
        || after.len() > 262144
    {
        return Err("invalid_file_snapshot".into());
    }
    let mut conn = Connection::open_with_flags(
        profile.join("vera.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
    )
    .map_err(db_err)?;
    conn.busy_timeout(Duration::from_secs(2)).map_err(db_err)?;
    conn.pragma_update(None, "foreign_keys", true)
        .map_err(db_err)?;
    let tx = conn.transaction().map_err(db_err)?;
    let source = i64::try_from(source).map_err(|_| "invalid_source")?;
    // A write from a cancelled/old generation must not contaminate the new timeline.
    let valid:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM context_epochs e JOIN messages m ON m.session_id=e.session_id AND m.id>=e.since WHERE e.session_id=? AND e.epoch=? AND e.folder=? AND m.id=? AND m.role='user')",params![session,epoch,folder,source],|r|r.get(0)).map_err(db_err)?;
    if !valid {
        return Err("stale_scope".into());
    }
    // Preserve foreign ownership even if that chat is deleted before Undo.
    tx.execute("UPDATE rewind_undo_paths SET conflict=1 WHERE path_key=?1 AND token IN (SELECT token FROM session_rewinds WHERE folder=?2 AND session_id<>?3 AND status IN ('staged','cancelling'))",params![key(rel),folder,session]).map_err(db_err)?;
    let bytes = (before.map_or(0, str::len) + after.len()) as i64;
    tx.execute("INSERT INTO rewind_file_edits(session_id,epoch,folder,source,task,rel,path_key,before_text,after_text,bytes) VALUES(?,?,?,?,?,?,?,?,?,?)",params![session,epoch,folder,source,task,rel,key(rel),before,after,bytes]).map_err(db_err)?;
    // Bound retained exact text; leave a small tombstone so nobody promises an undo that is no longer available.
    let mut total: i64 = tx
        .query_row(
            "SELECT coalesce(sum(bytes),0) FROM rewind_file_edits WHERE tracked=1",
            [],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    while total > 64 * 1024 * 1024 {
        let (id, n): (i64, i64) = tx
            .query_row(
                "SELECT id,bytes FROM rewind_file_edits WHERE tracked=1 ORDER BY id LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(db_err)?;
        tx.execute("UPDATE rewind_file_edits SET tracked=0,before_text=NULL,after_text=NULL,bytes=0 WHERE id=?",[id]).map_err(db_err)?;
        total -= n;
    }
    tx.commit().map_err(db_err)
}
#[derive(Clone)]
struct Target {
    head: i64,
    count: i64,
    text: String,
    attachment: Option<String>,
}
struct Batch {
    edits: Vec<Edit>,
    display: Vec<Value>,
    untracked: BTreeSet<String>,
    conflict: bool,
}
fn safe_read(tool: &str) -> bool {
    matches!(
        tool,
        "dialogue_search"
            | "memory_search"
            | "request_search"
            | "calculator"
            | "plan_task"
            | "browser_read"
            | "project_context"
            | "web_search"
            | "web_fetch"
            | "cpu_load"
            | "ram_usage"
            | "disk_usage"
            | "lookup"
            | "read_file"
            | "file_info"
    )
}
impl History {
    pub(crate) fn cleanup_rewind_backups(&self, session: &str, root: Option<&Path>) {
        let Some(root) = root else { return };
        let Some(folder) = project_memory::scope(root) else {
            return;
        };
        let Ok(mut stmt)=self.db.prepare("SELECT token,manifest FROM session_rewinds WHERE session_id=?1 AND folder=?2 AND status='committed' AND manifest IS NOT NULL") else{return};
        let Ok(rows) = stmt.query_map(params![session, folder], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        }) else {
            return;
        };
        for row in rows.flatten() {
            let (token, raw) = row;
            let Ok(edits) = serde_json::from_str::<Vec<Edit>>(&raw) else {
                continue;
            };
            if edits
                .iter()
                .enumerate()
                .all(|(i, e)| rewind_files::cleanup(root, &folder, e, &token, i))
            {
                let _ = self.db.execute(
                    "UPDATE session_rewinds SET manifest=NULL WHERE token=? AND status='committed'",
                    [token],
                );
            }
        }
    }
    pub(crate) fn pending_rewind(&self, session: &str) -> Result<Option<i64>, String> {
        self.db.query_row("SELECT target FROM session_rewinds WHERE session_id=? AND status IN ('applying','cancelling') LIMIT 1",[session],|r|r.get(0)).optional().map_err(db_err)
    }
    fn rewind_scope(
        &self,
        session: &str,
        root: Option<&Path>,
    ) -> Result<crate::compaction::Scope, String> {
        let scope = self.scope_now(session)?.ok_or("rewind_scope")?;
        let folder = match root {
            Some(p) => project_memory::scope(p).ok_or("rewind_scope")?,
            None => String::new(),
        };
        if scope.folder != folder {
            return Err("rewind_scope".into());
        }
        let archived: bool = self
            .db
            .query_row("SELECT archived FROM sessions WHERE id=?", [session], |r| {
                r.get(0)
            })
            .map_err(db_err)?;
        if archived {
            return Err("rewind_archived".into());
        }
        Ok(scope)
    }
    fn rewind_target(
        &self,
        session: &str,
        scope: &crate::compaction::Scope,
        id: i64,
    ) -> Result<Target, String> {
        self.db.query_row("SELECT CASE WHEN json_valid(m.metadata_json) THEN CASE WHEN json_type(m.metadata_json,'$.has_user_text')='false' THEN '' ELSE m.content END ELSE m.content END,CASE WHEN json_valid(m.metadata_json) THEN json_extract(m.metadata_json,'$.attachment_id') END,
    (SELECT max(id) FROM messages WHERE session_id=?1),(SELECT count(*) FROM messages WHERE session_id=?1 AND id>=?2)
    FROM messages m WHERE m.session_id=?1 AND m.id=?2 AND m.id>=?3 AND m.role='user'",params![session,id,scope.since],
    |r|Ok(Target{text:r.get(0)?,attachment:r.get(1)?,head:r.get(2)?,count:r.get(3)?})).optional().map_err(db_err)?.ok_or("rewind_target".into())
    }
    fn batch(
        &self,
        session: &str,
        epoch: &str,
        folder: &str,
        lo: i64,
        root: Option<&Path>,
    ) -> Result<Batch, String> {
        struct Span {
            edit: Edit,
            key: String,
            start: i64,
            conflict: Option<String>,
        }
        let mut paths: BTreeMap<String, Span> = BTreeMap::new();
        let mut untracked = BTreeSet::new();
        let mut byte_total = 0usize;
        let mut tasks = BTreeMap::<String, usize>::new();
        let mut stmt=self.db.prepare("SELECT id,task,rel,path_key,before_text,after_text,tracked,bytes FROM rewind_file_edits e WHERE session_id=?1 AND epoch=?2 AND source>=?3 AND active=1 AND EXISTS(SELECT 1 FROM messages m WHERE m.session_id=e.session_id AND m.id=e.source) ORDER BY id").map_err(db_err)?;
        let mut rows = stmt.query(params![session, epoch, lo]).map_err(db_err)?;
        while let Some(r) = rows.next().map_err(db_err)? {
            let id: i64 = r.get(0).map_err(db_err)?;
            let task: String = r.get(1).map_err(db_err)?;
            let rel: String = r.get(2).map_err(db_err)?;
            let k: String = r.get(3).map_err(db_err)?;
            *tasks.entry(task).or_insert(0) += 1;
            let tracked: bool = r.get(6).map_err(db_err)?;
            let n: i64 = r.get(7).map_err(db_err)?;
            byte_total = byte_total.saturating_add(n.max(0) as usize);
            if paths.len() >= 128 && !paths.contains_key(&k) || byte_total > 16 * 1024 * 1024 {
                untracked.insert("rollback_batch_limit".into());
                continue;
            }
            let before: Option<String> = r.get(4).map_err(db_err)?;
            let after: Option<String> = r.get(5).map_err(db_err)?;
            if let Some(span) = paths.get_mut(&k) {
                if !tracked || before.as_ref() != Some(&span.edit.after) {
                    span.conflict = Some(
                        if !tracked {
                            "snapshot_unavailable"
                        } else {
                            "intervening_edit"
                        }
                        .into(),
                    )
                }
                span.edit.after = after.unwrap_or_default();
                span.edit.order = id;
            } else {
                paths.insert(
                    k.clone(),
                    Span {
                        edit: Edit {
                            path: rel,
                            before,
                            after: after.unwrap_or_default(),
                            order: id,
                        },
                        key: k,
                        start: id,
                        conflict: (!tracked).then(|| "snapshot_unavailable".into()),
                    },
                );
            }
        }
        let mut receipts=self.db.prepare("SELECT m.role,CASE WHEN json_valid(m.metadata_json) THEN json_extract(m.metadata_json,'$.task_id') END,CASE WHEN length(m.metadata_json)<=1048576 AND json_valid(m.metadata_json) THEN json_extract(m.metadata_json,'$.tool_receipts') END FROM messages m WHERE m.session_id=?1 AND m.id>=?2").map_err(db_err)?;
        let mut rx = receipts.query(params![session, lo]).map_err(db_err)?;
        let mut unanswered = BTreeSet::<String>::new();
        while let Some(r) = rx.next().map_err(db_err)? {
            let role: String = r.get(0).map_err(db_err)?;
            let task: Option<String> = r.get(1).map_err(db_err)?;
            let id = task.unwrap_or_default();
            if role == "user" {
                unanswered.insert(id);
                continue;
            } else {
                unanswered.remove(&id);
            }
            let raw: Option<String> = r.get(2).map_err(db_err)?;
            let mut writes = 0usize;
            for tool in raw
                .and_then(|s| serde_json::from_str::<Vec<Value>>(&s).ok())
                .unwrap_or_default()
            {
                let Some(name) = tool["name"].as_str() else {
                    continue;
                };
                if name == "project_write" {
                    if tool["outcome"] == "ok" {
                        writes += 1
                    }
                } else if !safe_read(name) {
                    untracked.insert(name.to_string());
                }
            }
            if writes > tasks.get(&id).copied().unwrap_or(0) {
                untracked.insert("project_write_without_snapshot".into());
            }
        }
        if !unanswered.is_empty() {
            untracked.insert("incomplete_turn".into());
        }
        let mut edits = Vec::new();
        let mut display = Vec::new();
        let mut conflict = untracked.contains("rollback_batch_limit");
        for (_, mut span) in paths {
            // Foreign writes since the earliest selected revision cannot be undone, even if
            // a different conversation happened to put byte-identical text back later.
            let foreign:bool=self.db.query_row("SELECT EXISTS(SELECT 1 FROM rewind_file_edits WHERE folder=? AND path_key=? AND id>? AND active=1 AND NOT(session_id=? AND epoch=? AND source>=?))",
      params![folder,span.key,span.start,session,epoch,lo],|r|r.get(0)).map_err(db_err)?;
            if foreign {
                span.conflict = Some("other_session_or_branch".into())
            }
            if span.conflict.is_none() {
                span.conflict = match root {
                    Some(p) => rewind_files::check(p, folder, &span.edit).err(),
                    None => Some("workspace_changed".into()),
                }
            }
            if let Some(why) = span.conflict {
                conflict = true;
                display.push(json!({"path":span.edit.path,"status":"conflict","reason":why}));
                continue;
            }
            display.push(json!({"path":span.edit.path,"status":if span.edit.before.is_some(){"restore"}else{"delete"}}));
            edits.push(span.edit);
        }
        // Reverse actual chronology across paths; multiple edits of one path have
        // already been checked as a continuous chain and coalesced to its first preimage.
        edits.sort_by_key(|e| std::cmp::Reverse(e.order));
        Ok(Batch {
            edits,
            display,
            untracked,
            conflict,
        })
    }
    fn still_owns(
        &self,
        session: &str,
        epoch: &str,
        folder: &str,
        lo: i64,
        edits: &[Edit],
    ) -> Result<(), String> {
        for edit in edits {
            let valid:bool=self.db.query_row("SELECT EXISTS(SELECT 1 FROM rewind_file_edits e WHERE e.id=?1 AND e.folder=?2 AND e.session_id=?3 AND e.epoch=?4 AND e.source>=?5 AND e.active=1 AND e.tracked=1 AND NOT EXISTS(SELECT 1 FROM rewind_file_edits tomb WHERE tomb.folder=e.folder AND tomb.path_key=e.path_key AND tomb.session_id=e.session_id AND tomb.epoch=e.epoch AND tomb.source>=?5 AND tomb.active=1 AND tomb.tracked=0) AND NOT EXISTS(SELECT 1 FROM rewind_file_edits other WHERE other.folder=e.folder AND other.path_key=e.path_key AND other.active=1 AND other.id>(SELECT min(first.id) FROM rewind_file_edits first WHERE first.session_id=e.session_id AND first.epoch=e.epoch AND first.folder=e.folder AND first.path_key=e.path_key AND first.source>=?5 AND first.active=1) AND NOT(other.session_id=?3 AND other.epoch=?4 AND other.source>=?5)))",params![edit.order,folder,session,epoch,lo],|r|r.get(0)).map_err(db_err)?;
            if !valid {
                return Err("other_session_or_branch".into());
            }
        }
        Ok(())
    }
    pub(crate) fn rewind_preview(
        &mut self,
        session: &str,
        root: Option<&Path>,
        target: u64,
    ) -> Result<Value, String> {
        let id = i64::try_from(target).map_err(|_| "rewind_target")?;
        if self.scope_now(session)?.is_none() {
            self.enter(session, root)?;
        }
        let scope = self.rewind_scope(session, root)?;
        let target = self.rewind_target(session, &scope, id)?;
        let saved:Option<(String,i64,String)>=self.db.query_row("SELECT token,target,manifest FROM session_rewinds WHERE session_id=? AND status='applying'",[session],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional().map_err(db_err)?;
        let (token, files, untracked, allowed, recovery) = if let Some((token, old, raw)) = saved {
            if old != id {
                return Err(format!("rewind_recovery:{old}"));
            }
            let edits: Vec<Edit> = serde_json::from_str(&raw).map_err(|_| "rewind_recovery")?;
            let mut ok = !edits.is_empty();
            let owner = self.still_owns(session, &scope.epoch, &scope.folder, id, &edits);
            let files=edits.iter().enumerate().map(|(i,e)|match owner.clone().and_then(|_|root.ok_or("rewind_scope".into()).and_then(|p|rewind_files::resumable(p,&scope.folder,e,&token,i))){
      Ok(())=>json!({"path":e.path,"status":if e.before.is_none(){"delete"}else{"restore"}}),
      Err(reason)=>{ok=false;json!({"path":e.path,"status":"conflict","reason":reason})}
    }).collect();
            let b = self.batch(session, &scope.epoch, &scope.folder, id, root)?;
            (token, files, b.untracked, ok, true)
        } else {
            let batch = self.batch(session, &scope.epoch, &scope.folder, id, root)?;
            self.db.execute("DELETE FROM session_rewinds WHERE status='preview' AND (session_id=?1 OR created<?2)",params![session,now()-900]).map_err(db_err)?;
            let token = uuid::Uuid::new_v4().simple().to_string();
            self.db.execute("INSERT INTO session_rewinds(token,session_id,epoch,folder,target,head,status,created) VALUES(?,?,?,?,?,?,'preview',?)",params![token,session,scope.epoch,scope.folder,id,target.head,now()]).map_err(db_err)?;
            (
                token,
                batch.display,
                batch.untracked,
                !batch.conflict && !batch.edits.is_empty(),
                false,
            )
        };
        Ok(
            json!({"token":token,"epoch":scope.epoch,"message_id":id,"text":target.text,"attachment_id":target.attachment,
     "removed_through_id":target.head,"removed_messages":target.count,"files":files,"untracked":untracked,"files_revert_possible":allowed,"recovering":recovery}),
        )
    }
    pub(crate) fn rewind_apply(
        &mut self,
        session: &str,
        root: Option<&Path>,
        target_id: u64,
        token: &str,
        files: bool,
    ) -> Result<Value, String> {
        self.rewind_apply_mode(session, root, target_id, token, files, false)
    }
    fn rewind_apply_mode(
        &mut self,
        session: &str,
        root: Option<&Path>,
        target_id: u64,
        token: &str,
        files: bool,
        staged: bool,
    ) -> Result<Value, String> {
        if token.len() != 32 || !token.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err("rewind_stale".into());
        }
        let id = i64::try_from(target_id).map_err(|_| "rewind_target")?;
        let scope = self.rewind_scope(session, root)?;
        let row:Option<(i64,String,i64,Option<String>)>=self.db.query_row("SELECT head,status,created,manifest FROM session_rewinds WHERE token=? AND session_id=? AND epoch=? AND folder=? AND target=?",
   params![token,session,scope.epoch,scope.folder,id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional().map_err(db_err)?;
        let (head, status, created, stored) = row.ok_or("rewind_stale")?;
        let recovering = status == "applying";
        if !recovering && (status != "preview" || now() - created > 900) {
            return Err("rewind_stale".into());
        }
        let target = self.rewind_target(session, &scope, id)?;
        if target.head != head {
            return Err("rewind_stale".into());
        }
        let batch = self.batch(session, &scope.epoch, &scope.folder, id, root)?;
        let edits: Vec<Edit> = if recovering {
            serde_json::from_str(&stored.ok_or("rewind_recovery")?)
                .map_err(|_| "rewind_recovery")?
        } else if files {
            if batch.conflict
                || (batch.edits.is_empty() && !staged)
                || staged && batch.untracked.contains("project_write_without_snapshot")
            {
                return Err("rewind_conflict".into());
            }
            batch.edits
        } else {
            Vec::new()
        };
        if files && !edits.is_empty() {
            self.still_owns(session, &scope.epoch, &scope.folder, id, &edits)
                .map_err(|_| "rewind_conflict")?;
            let root = root.ok_or("rewind_scope")?;
            for (i, e) in edits.iter().enumerate() {
                if recovering {
                    rewind_files::resumable(root, &scope.folder, e, token, i)
                } else {
                    rewind_files::unstarted(root, &scope.folder, e, token, i)
                }
                .map_err(|_| "rewind_conflict")?
            }
        }
        if !recovering {
            let manifest = serde_json::to_string(&edits).map_err(|_| "rewind_storage")?;
            let n=self.db.execute("UPDATE session_rewinds SET status='applying',manifest=?2 WHERE token=?1 AND status='preview' AND NOT EXISTS(SELECT 1 FROM session_rewinds s WHERE s.session_id=?3 AND s.status='applying')",
      params![token,manifest,session]).map_err(db_err)?;
            if n != 1 {
                return Err("rewind_stale".into());
            }
        }
        let undo_files = |edits: &[Edit]| -> Result<(), String> {
            if edits.is_empty() {
                return Ok(());
            }
            let root = root.ok_or("rewind_scope")?;
            for (i, e) in edits.iter().enumerate().rev() {
                rewind_files::compensate(root, &scope.folder, e, token, i)?
            }
            Ok(())
        };
        if recovering && !files {
            undo_files(&edits).map_err(|_| "rewind_recovery_conflict")?
        }
        if files && !edits.is_empty() {
            let root = root.ok_or("rewind_scope")?;
            #[cfg(test)]
            BEFORE_RESTORE.with(|hook| { if let Some(run)=hook.borrow_mut().take(){run()} });
            for (i, e) in edits.iter().enumerate() {
                if let Err(reason) = rewind_files::apply(root, &scope.folder, e, token, i) {
                    if undo_files(&edits).is_ok() {
                        self.db.execute("UPDATE session_rewinds SET status='aborted',manifest=NULL WHERE token=?",[token]).map_err(db_err)?;
                        return Err(format!("rewind_conflict:{reason}"));
                    }
                    return Err("rewind_recovery_conflict".into());
                }
            }
        }
        if files && !edits.is_empty() {
            let root = root.ok_or("rewind_scope")?;
            let mut verified = self.still_owns(session, &scope.epoch, &scope.folder, id, &edits);
            for (i, e) in edits.iter().enumerate() {
                verified = verified
                    .and_then(|_| rewind_files::verify_applied(root, &scope.folder, e, token, i));
            }
            if verified.is_err() {
                if undo_files(&edits).is_err() {
                    return Err("rewind_recovery_conflict".into());
                }
                self.db
                    .execute(
                        "UPDATE session_rewinds SET status='aborted',manifest=NULL WHERE token=?",
                        [token],
                    )
                    .map_err(db_err)?;
                return Err("rewind_conflict".into());
            }
        }
        // The archive, active message deletion (including FTS triggers), checkpoint reset,
        // plan and receipt invalidation, new epoch and committed marker are ONE transaction.
        // If SQLite or the process fails, the durable 'applying' manifest allows re-entry.
        let tx = self.db.transaction().map_err(db_err)?;
        let new_epoch = uuid::Uuid::new_v4().simple().to_string();
        let attachment_meta: Option<String> = if staged {
            tx.query_row(
                "SELECT metadata_json FROM messages WHERE session_id=? AND id=?",
                params![session, id],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)?
            .flatten()
        } else {
            None
        };
        if staged {
            Self::save_undo_snapshot(&tx, session, root, token, &scope, id)?;
            for e in &edits {
                tx.execute(
                    "INSERT INTO rewind_undo_paths(token,path_key) VALUES(?,?)",
                    params![token, key(&e.path)],
                )
                .map_err(db_err)?;
            }
        }
        let fenced=tx.execute("UPDATE context_epochs SET epoch=?1,active=NULL WHERE session_id=?2 AND epoch=?3 AND folder=?4 AND (SELECT max(id) FROM messages WHERE session_id=?2)=?5",params![new_epoch,session,scope.epoch,scope.folder,head]).map_err(db_err)?;
        if fenced != 1 {
            return Err("rewind_stale".into());
        }
        tx.execute("INSERT INTO rewind_archive(token,id,role,content,created_at,kind,metadata_json) SELECT ?1,id,role,content,created_at,kind,metadata_json FROM messages WHERE session_id=?2 AND id>=?3",params![token,session,id]).map_err(db_err)?;
        let removed = tx
            .execute(
                "DELETE FROM messages WHERE session_id=? AND id>=?",
                params![session, id],
            )
            .map_err(db_err)?;
        tx.execute("DELETE FROM vera_plans WHERE session_id=?", [session])
            .map_err(db_err)?;
        tx.execute("UPDATE context_constraints SET epoch=?1 WHERE session_id=?2 AND epoch=?3 AND message_id<?4",params![new_epoch,session,scope.epoch,id]).map_err(db_err)?;
        tx.execute("UPDATE rewind_file_edits SET epoch=?1 WHERE session_id=?2 AND epoch=?3 AND source<?4 AND active=1",params![new_epoch,session,scope.epoch,id]).map_err(db_err)?;
        // Chat-only changes remain on disk and must remain visible as foreign-branch
        // writers to any future operation. Reverted-only revisions are marked inactive.
        if files {
            tx.execute("UPDATE rewind_file_edits SET active=0 WHERE session_id=? AND epoch=? AND source>=?",params![session,scope.epoch,id]).map_err(db_err)?;
        }
        tx.execute("UPDATE sessions SET preview=coalesce((SELECT substr(content,1,100) FROM messages WHERE session_id=?1 AND role='user' ORDER BY id DESC LIMIT 1),''),updated_at=unixepoch(),last_error=NULL,active_task_id=NULL WHERE id=?1",[session]).map_err(db_err)?;
        let mut result = json!({"epoch":new_epoch,"message_id":id,"text":target.text,"attachment_id":target.attachment,
          "removed_through_id":head,"removed_messages":removed,"restored_files":if files{edits.len()}else{0},"untracked":batch.untracked,"report":null,"checkpoint":null});
        if staged {
            if let Some(meta) = attachment_meta.and_then(|m| serde_json::from_str::<Value>(&m).ok())
            {
                result["attachment_name"] = meta["file_name"].clone();
                result["attachment_size"] = meta["file_size"].clone();
                result["attachment_kind"] = meta["attachment_kind"].clone();
            }
            result["undo_token"] = json!(token);
            result["undo_available"] = json!(true);
            result["workspace"] = json!(root.map(|p| p.to_string_lossy()));
            result["scope_mismatch"] = json!(false);
            result["recovering"] = json!(false);
            tx.execute(
                "UPDATE rewind_undo SET result=?2 WHERE token=?1",
                params![token, result.to_string()],
            )
            .map_err(db_err)?;
        }
        tx.execute("UPDATE session_rewinds SET status=?4,manifest=CASE WHEN ?3 THEN manifest ELSE NULL END,new_epoch=?2 WHERE token=?1 AND status='applying'",params![token,new_epoch,files,if staged{"staged"}else{"committed"}]).map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        self.costs.borrow_mut().clear();
        if files && !staged {
            self.cleanup_rewind_backups(session, root)
        }
        Ok(result)
    }
}
impl History {
    pub(crate) fn staged_target(&self, session: &str) -> Result<Option<i64>, String> {
        self.db.query_row("SELECT target FROM session_rewinds WHERE session_id=? AND status IN ('staged','cancelling') LIMIT 1",[session],|r|r.get(0)).optional().map_err(db_err)
    }
    fn save_undo_snapshot(
        tx: &rusqlite::Transaction<'_>,
        session: &str,
        root: Option<&Path>,
        token: &str,
        scope: &crate::compaction::Scope,
        id: i64,
    ) -> Result<(), String> {
        let meta:String=tx.query_row("SELECT json_object('title',title,'preview',preview,'updated_at',updated_at,'last_error',last_error,'active_task_id',active_task_id) FROM sessions WHERE id=?",[session],|r|r.get(0)).map_err(db_err)?;
        let plan:Option<String>=tx.query_row("SELECT json_object('task',task_id,'state',state,'ready',ready,'completed',completed) FROM vera_plans WHERE session_id=?",[session],|r|r.get(0)).optional().map_err(db_err)?;
        let journal_head: i64 = tx
            .query_row(
                "SELECT coalesce(max(id),0) FROM rewind_file_edits",
                [],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        let active_edits:String=tx.query_row("SELECT json_group_array(id) FROM rewind_file_edits WHERE session_id=? AND epoch=? AND source>=? AND active=1",params![session,scope.epoch,id],|r|r.get(0)).map_err(db_err)?;
        tx.execute("INSERT INTO rewind_undo(token,session_meta,plan,checkpoint,active_edits,journal_head,root_path) VALUES(?,?,?,?,?,?,?)",params![token,meta,plan,scope.active,active_edits,journal_head,root.map(|p|p.to_string_lossy())]).map_err(db_err)?;
        Ok(())
    }
    pub(crate) fn rewind_start(
        &mut self,
        session: &str,
        root: Option<&Path>,
        id: u64,
    ) -> Result<Value, String> {
        if self.staged_target(session)?.is_some() {
            return Err("rewind_pending".into());
        }
        let preview = self.rewind_preview(session, root, id)?;
        if preview["recovering"] != true
            && (preview["files"]
                .as_array()
                .is_some_and(|files| files.iter().any(|f| f["status"] == "conflict"))
                || preview["untracked"].as_array().is_some_and(|items| {
                    items.iter().any(|u| {
                        matches!(
                            u.as_str(),
                            Some("rollback_batch_limit" | "project_write_without_snapshot")
                        )
                    })
                }))
        {
            return Err("rewind_atomic_conflict".into());
        }
        let token = preview["token"].as_str().ok_or("rewind_stale")?;
        self.rewind_apply_mode(session, root, id, token, true, true)
            .map_err(|e| {
                if e.starts_with("rewind_conflict") {
                    "rewind_atomic_conflict".into()
                } else {
                    e
                }
            })
    }
    pub(crate) fn rewind_state(
        &mut self,
        session: &str,
        root: Option<&Path>,
        safe_to_recover: bool,
    ) -> Result<Value, String> {
        let row:Option<(String,Option<String>,String)>=self.db.query_row("SELECT u.result,u.root_path,r.status FROM rewind_undo u JOIN session_rewinds r ON r.token=u.token WHERE r.session_id=? AND r.status IN ('staged','cancelling')",[session],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional().map_err(db_err)?;
        if let Some((raw, path, status)) = row {
            let mut dto: Value = serde_json::from_str(&raw).map_err(|_| "rewind_storage")?;
            dto["recovering"] = json!(status == "cancelling");
            dto["workspace"] = json!(path);
            dto["scope_mismatch"] = json!(self.rewind_scope(session, root).is_err());
            return Ok(json!({"pending":dto}));
        }
        // Interrupted before archive publication: original chat still exists.
        if let Some(target) = self.pending_rewind(session)? {
            if !safe_to_recover {
                return Err("rewind_busy".into());
            }
            let scope = self.rewind_scope(session, root)?;
            let (token,raw):(String,String)=self.db.query_row("SELECT token,manifest FROM session_rewinds WHERE session_id=? AND status='applying'",[session],|r|Ok((r.get(0)?,r.get(1)?))).map_err(db_err)?;
            let edits: Vec<Edit> = serde_json::from_str(&raw).map_err(|_| "rewind_recovery")?;
            if !edits.is_empty() {
                let p = root.ok_or("rewind_scope")?;
                for (i, e) in edits.iter().enumerate().rev() {
                    rewind_files::compensate(p, &scope.folder, e, &token, i)
                        .map_err(|_| format!("rewind_recovery:{target}"))?;
                }
            }
            self.db
                .execute(
                    "UPDATE session_rewinds SET status='aborted',manifest=NULL WHERE token=?",
                    [token],
                )
                .map_err(db_err)?;
        }
        Ok(json!({"pending":null}))
    }
    pub(crate) fn finish_staged_rewind(
        &self,
        session: &str,
        root: Option<&Path>,
    ) -> Result<(), String> {
        if self.staged_target(session)?.is_none() {
            return Ok(());
        }
        if self.pending_rewind(session)?.is_some() {
            return Err("rewind_recovery".into());
        }
        let scope = self.rewind_scope(session, root)?;
        let tx = self.db.unchecked_transaction().map_err(db_err)?;
        let n=tx.execute("UPDATE session_rewinds SET status='committed' WHERE session_id=? AND new_epoch=? AND status='staged'",params![session,scope.epoch]).map_err(db_err)?;
        if n != 1 {
            return Err("rewind_stale".into());
        }
        tx.execute("DELETE FROM rewind_undo WHERE token IN (SELECT token FROM session_rewinds WHERE session_id=? AND status='committed')",[session]).map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        self.cleanup_rewind_backups(session, root);
        Ok(())
    }
    pub(crate) fn rewind_cancel(
        &mut self,
        session: &str,
        root: Option<&Path>,
        token: &str,
    ) -> Result<Value, String> {
        let scope = self.rewind_scope(session, root)?;
        let row:Option<(String,i64,i64,String,String,String,Option<String>,Option<String>,String,i64)>=self.db.query_row("SELECT r.epoch,r.target,r.head,r.status,r.manifest,u.session_meta,u.plan,u.checkpoint,u.active_edits,u.journal_head FROM session_rewinds r JOIN rewind_undo u ON u.token=r.token WHERE r.token=?1 AND r.session_id=?2 AND r.new_epoch=?3 AND r.folder=?4 AND r.status IN ('staged','cancelling')",params![token,session,scope.epoch,scope.folder],
           |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?,r.get(7)?,r.get(8)?,r.get(9)?))).optional().map_err(db_err)?;
        let (old_epoch, target, head, status, raw, meta, plan, checkpoint, active, mark) =
            row.ok_or("rewind_stale")?;
        if self
            .db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM messages WHERE session_id=? AND id>=?)",
                params![session, target],
                |r| r.get::<_, bool>(0),
            )
            .map_err(db_err)?
        {
            return Err("rewind_stale".into());
        }
        let edits: Vec<Edit> = serde_json::from_str(&raw).map_err(|_| "rewind_storage")?;
        let recovering = status == "cancelling";
        if !edits.is_empty() {
            let root = root.ok_or("rewind_scope")?;
            let ownership = |e: &Edit| {
                self.db.query_row("SELECT EXISTS(SELECT 1 FROM rewind_file_edits WHERE folder=?1 AND path_key=?2 AND id>?3) OR EXISTS(SELECT 1 FROM rewind_undo_paths WHERE token=?4 AND path_key=?2 AND conflict=1)",params![scope.folder,key(&e.path),mark,token],|r|r.get::<_,bool>(0)).map_err(db_err)
            };
            // Full preflight, including ownership, before moving even one file.
            for (i, e) in edits.iter().enumerate() {
                if ownership(e)? {
                    return Err("rewind_cancel_conflict".into());
                }
                let check = if recovering {
                    rewind_files::can_compensate(root, &scope.folder, e, token, i)
                } else {
                    rewind_files::verify_applied(root, &scope.folder, e, token, i)
                };
                check.map_err(|_| "rewind_cancel_conflict")?;
            }
            if !recovering {
                self.db.execute("UPDATE session_rewinds SET status='cancelling' WHERE token=? AND status='staged'",[token]).map_err(db_err)?;
            }
            let mut compensated = Ok(());
            for (i, e) in edits.iter().enumerate().rev() {
                compensated = compensated
                    .and_then(|_| rewind_files::compensate(root, &scope.folder, e, token, i));
            }
            for (i, e) in edits.iter().enumerate() {
                compensated = compensated.and_then(|_| {
                    rewind_files::verify_compensated(root, &scope.folder, e, token, i)
                });
            }
            if compensated.is_err() {
                // Re-establish the staged version for every file we safely restored.
                // If a concurrent editor or an interrupted scratch move obstructs
                // recovery, keep the durable operation and do not touch their bytes.
                let mut all = true;
                for (i, e) in edits.iter().enumerate() {
                    if rewind_files::verify_applied(root, &scope.folder, e, token, i).is_ok() {
                        continue;
                    }
                    if rewind_files::verify_compensated(root, &scope.folder, e, token, i).is_ok() {
                        all &= rewind_files::apply(root, &scope.folder, e, token, i).is_ok();
                    } else {
                        all = false
                    }
                }
                if all {
                    self.db
                        .execute(
                            "UPDATE session_rewinds SET status='staged' WHERE token=?",
                            [token],
                        )
                        .map_err(db_err)?;
                    return Err("rewind_cancel_conflict".into());
                }
                return Err("rewind_recovery_conflict".into());
            }
        }
        let tx = self.db.transaction().map_err(db_err)?;
        let fenced = tx
            .execute(
                "UPDATE context_epochs SET epoch=?1,active=?2 WHERE session_id=?3 AND epoch=?4",
                params![old_epoch, checkpoint, session, scope.epoch],
            )
            .map_err(db_err)?;
        if fenced != 1 {
            return Err("rewind_stale".into());
        }
        tx.execute("INSERT INTO messages(id,session_id,role,content,created_at,kind,metadata_json) SELECT id,?2,role,content,created_at,kind,metadata_json FROM rewind_archive WHERE token=?1 ORDER BY id",params![token,session]).map_err(db_err)?;
        tx.execute("UPDATE context_constraints SET epoch=?1 WHERE session_id=?2 AND epoch=?3 AND message_id<?4",params![old_epoch,session,scope.epoch,target]).map_err(db_err)?;
        tx.execute(
            "UPDATE rewind_file_edits SET epoch=?1 WHERE session_id=?2 AND epoch=?3 AND source<?4",
            params![old_epoch, session, scope.epoch, target],
        )
        .map_err(db_err)?;
        tx.execute("UPDATE rewind_file_edits SET active=1 WHERE id IN (SELECT value FROM json_each(?1)) AND session_id=?2 AND epoch=?3",params![active,session,old_epoch]).map_err(db_err)?;
        tx.execute("DELETE FROM vera_plans WHERE session_id=?", [session])
            .map_err(db_err)?;
        if let Some(p) = plan {
            tx.execute("INSERT INTO vera_plans(session_id,task_id,state,ready,completed) VALUES(?1,json_extract(?2,'$.task'),json_extract(?2,'$.state'),json_extract(?2,'$.ready'),json_extract(?2,'$.completed'))",params![session,p]).map_err(db_err)?;
        }
        tx.execute("UPDATE sessions SET title=json_extract(?2,'$.title'),preview=json_extract(?2,'$.preview'),updated_at=json_extract(?2,'$.updated_at'),last_error=json_extract(?2,'$.last_error'),active_task_id=json_extract(?2,'$.active_task_id') WHERE id=?1",params![session,meta]).map_err(db_err)?;
        tx.execute("DELETE FROM rewind_archive WHERE token=?", [token])
            .map_err(db_err)?;
        tx.execute("DELETE FROM rewind_undo WHERE token=?", [token])
            .map_err(db_err)?;
        tx.execute(
            "UPDATE session_rewinds SET status='cancelled',manifest=NULL WHERE token=?",
            [token],
        )
        .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        self.costs.borrow_mut().clear();
        let restored = self.scope_now(session)?.ok_or("rewind_scope")?;
        Ok(
            json!({"epoch":restored.epoch,"report":null,"checkpoint":self.checkpoint_for(session,&restored)?,"message_id":target,"removed_through_id":head,"restored_files":edits.len()}),
        )
    }
}
pub(crate) fn localized(lang: Language, msg: String) -> String {
    let code = msg.split(':').next().unwrap_or(&msg);
    let (ru,en)=match code{
 "rewind_pending"=>("Сначала отмените изменение или отправьте новый текст.","Undo this edit or send the new text first."),
 "rewind_atomic_conflict"=>("Откат не выполнен: файлы изменены либо снимки недоступны. Переписка не изменена.","Cannot rewind: files changed or snapshots are missing. Conversation unchanged."),
 "rewind_cancel_conflict"=>("Отмена недоступна: файлы изменились после отката. Ничего не перезаписано.","Cannot undo: files changed after rewind. Nothing overwritten."),
 "rewind_busy"=>("Сначала завершите или остановите текущую задачу.","Finish or stop the active task first."),
 "rewind_scope"=>("Сообщение относится к другой рабочей папке или её предыдущему посещению.","This message belongs to another workspace or an earlier visit."),
 "rewind_target"=>("Это пользовательское сообщение недоступно в текущей ветке.","This user message is unavailable in the current branch."),
 "rewind_archived"=>("Сначала разархивируйте сессию.","Unarchive this session first."),
 "rewind_stale"=>("Диалог изменился или подтверждение устарело. Откройте предпросмотр заново.","The chat changed or the confirmation expired. Open a fresh preview."),
 "rewind_conflict"=>("Файлы изменились или не имеют полных снимков. Откат файлов не выполнен. Обновите просмотр или выберите «Только переписку».","Files changed or complete snapshots are unavailable. File rewind was not applied. Refresh the preview or choose conversation only."),
 "rewind_recovery"|"rewind_recovery_conflict"=>("Предыдущий откат прерван. Вернитесь к указанному сообщению в исходной папке и проверьте конфликт. Исходная переписка сохранена.","A previous rewind was interrupted. Reopen its message in the original workspace and review the conflict. The original conversation is intact."),
 _=>("Не удалось безопасно завершить откат. Проверьте локальное хранилище и заново откройте предпросмотр.","The rewind could not finish safely. Check local storage and reopen the preview.")};
    if let Some((_, id)) = msg
        .split_once(':')
        .filter(|(_, s)| s.bytes().all(|b| b.is_ascii_digit()))
    {
        format!("{} (#{id})", lang.pick(ru, en))
    } else {
        lang.pick(ru, en).into()
    }
}
