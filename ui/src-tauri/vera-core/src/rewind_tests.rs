//! All test data belongs to disposable local profiles/workspaces. No child process, shell, or app is launched.
use super::*;
use rusqlite::params;
use serde_json::{json, Value};
use std::fs;
use std::sync::atomic::AtomicBool;

fn kernel(dir: &Path) -> Arc<Kernel> {
    let k = Kernel::open(dir, "http://127.0.0.1:9/v1", "rewind-test".into()).unwrap();
    k.inner.lock().unwrap().ready = Readiness::Ready;
    k
}
fn session(k: &Kernel, ws: Option<&Path>) -> String {
    let id = k.session(SessionAction::Create).unwrap()["session"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    k.inner.lock().unwrap().history.enter(&id, ws).unwrap();
    id
}
fn user(k: &Kernel, s: &str, t: &str, text: &str) -> u64 {
    k.inner
        .lock()
        .unwrap()
        .history
        .append_user(s, t, text, None, true)
        .unwrap()
}
fn answer(k: &Kernel, s: &str, t: &str, text: &str, names: &[&str]) -> u64 {
    let receipts = names
        .iter()
        .enumerate()
        .map(|(i, name)| ToolReceipt {
            text_offset: 0,
            id: format!("{t}:{i}"),
            name: (*name).into(),
            outcome: "ok".into(),
            error_code: None,
            artifact: None,
        })
        .collect::<Vec<_>>();
    k.inner
        .lock()
        .unwrap()
        .history
        .append_with_tools(s, t, Role::Assistant, text, &receipts)
        .unwrap()
}
fn preview(k: &Kernel, s: &str, r: Option<&Path>, m: u64) -> Result<Value, String> {
    k.session(SessionAction::RewindPreview {
        session_id: s.into(),
        workspace: r.map(Path::to_path_buf),
        message_id: m,
    })
}
fn apply(
    k: &Kernel,
    s: &str,
    r: Option<&Path>,
    m: u64,
    v: &Value,
    files: bool,
) -> Result<Value, String> {
    k.session(SessionAction::RewindApply {
        session_id: s.into(),
        workspace: r.map(Path::to_path_buf),
        message_id: m,
        token: v["token"].as_str().unwrap().into(),
        restore_files: files,
    })
}
fn sql(k: &Kernel, s: &str, q: &str) -> i64 {
    k.inner
        .lock()
        .unwrap()
        .history
        .db
        .query_row(q, [s], |r| r.get(0))
        .unwrap()
}
fn count(k: &Kernel, s: &str) -> i64 {
    sql(k, s, "SELECT count(*) FROM messages WHERE session_id=?")
}
fn edit(
    k: &Kernel,
    s: &str,
    t: &str,
    source: u64,
    root: &Path,
    rel: &str,
    old: Option<&str>,
    content: &str,
) {
    let scope = k
        .inner
        .lock()
        .unwrap()
        .history
        .scope_now(s)
        .unwrap()
        .unwrap();
    let mut args = json!({"path":rel,"content":content});
    if let Some(old) = old {
        args["old"] = json!(old)
    }
    let mut ran = false;
    let r = tools::project::record_change(
        root,
        args,
        false,
        false,
        None,
        &AtomicBool::new(false),
        |path, before, after| {
            rewind::record_file(
                &k.profile_dir,
                s,
                &scope.epoch,
                source,
                t,
                root,
                path,
                before.as_deref(),
                &after,
            )
            .unwrap();
            ran = true
        },
    );
    assert_eq!(r.outcome, "ok", "{}", r.message);
    assert!(ran)
}
fn request(s: &str, root: Option<&Path>, id: &str) -> Request {
    Request {
        task_id: id.into(),
        session_id: s.into(),
        text: "A new task".into(),
        workspace: root.map(Path::to_path_buf),
        attachment_id: None,
        thinking_level: ThinkingLevel::Auto,
        voice_input: false,
        background_voice: false,
    }
}
#[test]
fn rewind_archives_suffix_clears_checkpoint_plan_receipts_pins_and_preserves_prefix_after_restart()
{
    let prof = tempfile::tempdir().unwrap();
    let k = kernel(prof.path());
    let s = session(&k, None);
    let other = session(&k, None);
    let early = user(&k, &s, "early", "Do not alter stable.txt.");
    answer(&k, &s, "early", "Early anchor", &[]);
    let target = user(&k, &s, "selected", "Discard: first obsolete message");
    let assistant = answer(&k, &s, "selected", "Obsolete answer", &["bash"]);
    let foreign = user(&k, &other, "other", "Separate conversation");
    answer(&k, &other, "other", "Independent", &[]);
    let late = user(&k, &s, "future", "Never reuse discarded-ZULU.");
    let head = answer(&k, &s, "future", "Discarded-ZULU was seen", &["terminal"]);
    let scope = k
        .inner
        .lock()
        .unwrap()
        .history
        .scope_now(&s)
        .unwrap()
        .unwrap();
    {
        let inner = k.inner.lock().unwrap();
        let db = &inner.history.db;
        let items = json!([{"id":late,"kind":"constraint","quote":"Never reuse discarded-ZULU."}])
            .to_string();
        db.execute("INSERT INTO session_compactions(id,session_id,epoch,folder,first_id,covers,format,body,partial,status,metrics,created_at) VALUES('past',?1,?2,'',?3,?4,1,?5,0,'ready','{}',0)",params![s,scope.epoch,early as i64,head as i64,items]).unwrap();
        db.execute(
            "UPDATE context_epochs SET active='past' WHERE session_id=?",
            [&s],
        )
        .unwrap();
        db.execute(
            "INSERT INTO vera_plans(session_id,task_id,state) VALUES(?,'future','{}')",
            [&s],
        )
        .unwrap();
    }
    let active = k
        .inner
        .lock()
        .unwrap()
        .history
        .scope_now(&s)
        .unwrap()
        .unwrap();
    assert!(k
        .inner
        .lock()
        .unwrap()
        .history
        .checkpoint_for(&s, &active)
        .unwrap()
        .unwrap()
        .reference()
        .contains("ZULU"));
    assert!(episodes::search(
        prof.path(),
        &other,
        "discarded",
        Arc::new(AtomicBool::new(false))
    )
    .unwrap()
    .contains("ZULU"));
    for bad in [assistant, foreign] {
        assert!(preview(&k, &s, None, bad).is_err());
    }
    let first = preview(&k, &s, None, target).unwrap();
    assert_eq!(count(&k, &s), 6);
    assert_eq!(first["removed_messages"], 4);
    assert_eq!(first["removed_through_id"], head);
    assert!(first["untracked"]
        .as_array()
        .unwrap()
        .contains(&json!("bash")));
    let confirm = preview(&k, &s, None, target).unwrap();
    assert!(apply(&k, &s, None, target, &first, false).is_err());
    let out = apply(&k, &s, None, target, &confirm, false).unwrap();
    assert_eq!(count(&k, &s), 2);
    assert_eq!(count(&k, &other), 2);
    assert_eq!(out["text"], "Discard: first obsolete message");
    assert!(out["checkpoint"].is_null());
    assert!(apply(&k, &s, None, target, &confirm, false).is_err());
    assert!(preview(&k, &s, None, target).is_err());
    drop(k);
    let k = kernel(prof.path());
    assert_eq!(sql(&k,&s,"SELECT count(*) FROM rewind_archive a JOIN session_rewinds s ON s.token=a.token WHERE s.session_id=?"),4);
    assert_eq!(
        sql(&k, &s, "SELECT count(*) FROM vera_plans WHERE session_id=?"),
        0
    );
    assert!(episodes::search(
        prof.path(),
        &other,
        "discarded",
        Arc::new(AtomicBool::new(false))
    )
    .unwrap()
    .is_empty());
    let cur = k
        .inner
        .lock()
        .unwrap()
        .history
        .scope_now(&s)
        .unwrap()
        .unwrap();
    assert_ne!(cur.epoch, scope.epoch);
    assert!(cur.active.is_none());
    {
        let inner = k.inner.lock().unwrap();
        assert!(inner
            .history
            .original(&s, &scope.epoch, late as i64)
            .is_err());
        let (raw, view) = inner
            .history
            .raw_context(&s, &cur, i64::MAX, "Replacement branch", 4096)
            .unwrap();
        let raw = raw
            .into_iter()
            .map(|(_, x)| x)
            .collect::<Vec<_>>()
            .join(" ");
        assert!(raw.contains("stable.txt"));
        assert!(!raw.contains("Discard") && !raw.contains("ZULU"));
        assert!(view.rewound && view.checkpoint.is_none());
        assert!(!view.pins.iter().any(|i| i.id >= target as i64));
    }
    let fresh = user(&k, &s, "new", "New branch");
    assert!(fresh > head);
    answer(&k, &s, "new", "Fresh answer", &[]);
    assert_eq!(count(&k, &s), 4);
}
#[test]
fn rewind_multi_file_reverse_chains_new_files_original_bytes_and_session_restore() {
    let prof = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let root = work.path();
    let k = kernel(prof.path());
    let s = session(&k, Some(root));
    let old = user(&k, &s, "pre", "Previous change");
    fs::write(root.join("a.txt"), "alpha\r\n").unwrap();
    edit(&k, &s, "pre", old, root, "keep.rs", None, "unchanged\n");
    answer(&k, &s, "pre", "Done", &["project_write"]);
    let id = user(&k, &s, "one", "Edit a.txt and make b.rs");
    edit(&k, &s, "one", id, root, "a.txt", Some("alpha"), "beta");
    edit(
        &k,
        &s,
        "one",
        id,
        root,
        "b.rs",
        None,
        "pub fn new_file() {}\n",
    );
    answer(
        &k,
        &s,
        "one",
        "Two changes",
        &["project_write", "project_write"],
    );
    let tail = user(&k, &s, "two", "Refine a.txt");
    edit(&k, &s, "two", tail, root, "a.txt", Some("beta"), "gamma");
    answer(&k, &s, "two", "Done", &["project_write"]);
    let view = preview(&k, &s, Some(root), id).unwrap();
    assert_eq!(view["files_revert_possible"], true);
    assert_eq!(view["files"].as_array().unwrap().len(), 2);
    assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "gamma\r\n");
    let out = apply(&k, &s, Some(root), id, &view, true).unwrap();
    assert_eq!(out["restored_files"], 2);
    assert_eq!(fs::read(root.join("a.txt")).unwrap(), b"alpha\r\n");
    assert!(!root.join("b.rs").exists());
    assert_eq!(
        fs::read_to_string(root.join("keep.rs")).unwrap(),
        "unchanged\n"
    );
    assert_eq!(fs::read_dir(root).unwrap().count(), 2);
    // A second rewind of the retained prefix must still have its correct original ownership.
    drop(k);
    let k = kernel(prof.path());
    let v = preview(&k, &s, Some(root), old).unwrap();
    assert_eq!(v["files_revert_possible"], true);
    apply(&k, &s, Some(root), old, &v, true).unwrap();
    assert!(!root.join("keep.rs").exists());
}
#[test]
fn rewind_manual_edits_conflict_and_chat_only_never_touches_files() {
    let prof = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let k = kernel(prof.path());
    let root = work.path();
    let s = session(&k, Some(root));
    let id = user(&k, &s, "a", "Make two files");
    for name in ["a.txt", "b.txt"] {
        edit(&k, &s, "a", id, root, name, None, "from agent");
    }
    answer(&k, &s, "a", "Done", &["project_write", "project_write"]);
    let v = preview(&k, &s, Some(root), id).unwrap();
    fs::write(root.join("b.txt"), "human edit after preview").unwrap();
    assert!(apply(&k, &s, Some(root), id, &v, true).is_err());
    assert_eq!(count(&k, &s), 2);
    assert!(root.join("a.txt").is_file());
    assert_eq!(
        fs::read_to_string(root.join("b.txt")).unwrap(),
        "human edit after preview"
    );
    let v = preview(&k, &s, Some(root), id).unwrap();
    assert_eq!(v["files_revert_possible"], false);
    assert!(v["files"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f["status"] == "conflict" && f["path"] == "b.txt"));
    apply(&k, &s, Some(root), id, &v, false).unwrap();
    assert!(root.join("a.txt").is_file());
    assert_eq!(
        fs::read_to_string(root.join("b.txt")).unwrap(),
        "human edit after preview"
    );
}

#[test]
fn rewind_foreign_writes_even_byte_identical_and_deleted_session_block_file_rollback() {
    let prof = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let k = kernel(prof.path());
    let root = work.path();
    let a = session(&k, Some(root));
    let b = session(&k, Some(root));
    let id = user(&k, &a, "a", "Create shared");
    edit(&k, &a, "a", id, root, "shared.txt", None, "green");
    answer(&k, &a, "a", "Done", &["project_write"]);
    let j = user(&k, &b, "b", "Change shared twice");
    edit(&k, &b, "b", j, root, "shared.txt", Some("green"), "red");
    edit(&k, &b, "b", j, root, "shared.txt", Some("red"), "green");
    answer(&k, &b, "b", "Done", &["project_write", "project_write"]);
    let v = preview(&k, &a, Some(root), id).unwrap();
    assert_eq!(v["files"][0]["reason"], "other_session_or_branch");
    assert!(apply(&k, &a, Some(root), id, &v, true).is_err());
    k.session(SessionAction::Delete { session_id: b }).unwrap();
    let v = preview(&k, &a, Some(root), id).unwrap();
    assert_eq!(v["files"][0]["reason"], "snapshot_unavailable");
    assert_eq!(
        fs::read_to_string(root.join("shared.txt")).unwrap(),
        "green"
    );
}
#[test]
fn rewind_rejects_stale_heads_other_roots_busy_work_and_invalid_paths() {
    let prof = tempfile::tempdir().unwrap();
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    let root = first.path();
    let k = kernel(prof.path());
    let s = session(&k, Some(root));
    let t = session(&k, Some(root));
    let id = user(&k, &s, "one", "Rewind me");
    answer(&k, &s, "one", "Done", &[]);
    let orig = preview(&k, &s, Some(root), id).unwrap();
    assert!(apply(&k, &t, Some(root), id, &orig, false).is_err());
    assert!(preview(&k, &s, Some(second.path()), id).is_err());
    user(&k, &s, "two", "After preview");
    assert!(apply(&k, &s, Some(root), id, &orig, false).is_err());
    k.submit(request(&s, Some(root), "busy")).unwrap();
    assert!(preview(&k, &s, Some(root), id).is_err());
    k.cancel("busy");
    assert!(preview(&k, &s, Some(root), id).is_ok());
    {
        let mut inner = k.inner.lock().unwrap();
        let h = &mut inner.history;
        let old = h.scope_now(&s).unwrap().unwrap().epoch;
        h.enter(&s, Some(second.path())).unwrap();
        h.enter(&s, Some(root)).unwrap();
        assert!(rewind::record_file(
            &k.profile_dir,
            &s,
            &old,
            id,
            "late",
            root,
            "late.txt",
            None,
            "irrelevant"
        )
        .is_err());
        assert!(rewind::record_file(
            &k.profile_dir,
            &s,
            &old,
            id,
            "late",
            root,
            "../outside.txt",
            None,
            "irrelevant"
        )
        .is_err());
    }
    assert!(apply(&k, &s, Some(root), id, &orig, false).is_err());
    assert!(preview(&k, &s, Some(root), id).is_err());
}
fn capture_partial(k: &Kernel, s: &str, root: &Path, id: u64, v: &Value) {
    use tools::rewind_files::{self, Edit};
    let inner = k.inner.lock().unwrap();
    let db = &inner.history.db;
    let cur = inner.history.scope_now(s).unwrap().unwrap();
    let mut st=db.prepare("SELECT rel,before_text,after_text,id FROM rewind_file_edits WHERE session_id=?1 AND source>=?2 ORDER BY id DESC").unwrap();
    let edits = st
        .query_map(params![s, id as i64], |r| {
            Ok(Edit {
                path: r.get(0)?,
                before: r.get(1)?,
                after: r.get(2)?,
                order: r.get(3)?,
            })
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(edits.len(), 2);
    let token = v["token"].as_str().unwrap();
    db.execute(
        "UPDATE session_rewinds SET status='applying',manifest=?2 WHERE token=?1",
        params![token, serde_json::to_string(&edits).unwrap()],
    )
    .unwrap();
    rewind_files::apply(root, &cur.folder, &edits[0], token, 0).unwrap();
}
#[test]
fn rewind_interrupt_after_first_fs_change_reopens_and_finishes_or_compensates() {
    for complete in [true, false] {
        let prof = tempfile::tempdir().unwrap();
        let work = tempfile::tempdir().unwrap();
        let root = work.path();
        let k = kernel(prof.path());
        let s = session(&k, Some(root));
        fs::write(root.join("b.txt"), "before").unwrap();
        let id = user(&k, &s, "one", "Edit two files");
        edit(&k, &s, "one", id, root, "a.txt", None, "new");
        edit(&k, &s, "one", id, root, "b.txt", Some("before"), "after");
        answer(&k, &s, "one", "Done", &["project_write", "project_write"]);
        let v = preview(&k, &s, Some(root), id).unwrap();
        capture_partial(&k, &s, root, id, &v);
        drop(k);
        assert_eq!(fs::read_to_string(root.join("b.txt")).unwrap(), "before");
        assert!(root.join("a.txt").exists());
        let k = kernel(prof.path());
        assert_eq!(count(&k, &s), 2);
        assert!(k.submit(request(&s, Some(root), "cannot-run-yet")).is_err());
        let recovered = preview(&k, &s, Some(root), id).unwrap();
        assert_eq!(recovered["recovering"], true);
        assert_eq!(recovered["token"], v["token"]);
        assert_eq!(recovered["files_revert_possible"], true);
        let out = apply(&k, &s, Some(root), id, &recovered, complete).unwrap();
        assert_eq!(out["restored_files"], if complete { 2 } else { 0 });
        assert_eq!(count(&k, &s), 0);
        assert_eq!(
            fs::read_to_string(root.join("b.txt")).unwrap(),
            if complete { "before" } else { "after" }
        );
        assert_eq!(root.join("a.txt").exists(), !complete);
        assert!(fs::read_dir(root).unwrap().all(|e| !e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".vera-rewind")));
    }
}
#[test]
fn rewind_no_workspace_interrupted_chat_only_and_attachment_only_placeholder() {
    let prof = tempfile::tempdir().unwrap();
    let k = kernel(prof.path());
    let s = session(&k, None);
    let id = user(&k, &s, "only", "internal attachment placeholder");
    answer(&k, &s, "only", "OK", &[]);
    {
        let guard = k.inner.lock().unwrap();
        guard.history.db.execute("UPDATE messages SET metadata_json=? WHERE id=?",params![json!({"task_id":"only","attachment_id":"shared-owned-id","has_user_text":false}).to_string(),id as i64]).unwrap();
    }
    let v = preview(&k, &s, None, id).unwrap();
    assert_eq!(v["attachment_id"], "shared-owned-id");
    assert_eq!(v["text"], "");
    {
        let guard = k.inner.lock().unwrap();
        guard
            .history
            .db
            .execute(
                "UPDATE session_rewinds SET status='applying',manifest='[]' WHERE token=?",
                [v["token"].as_str().unwrap()],
            )
            .unwrap();
    }
    drop(k);
    let k = kernel(prof.path());
    let v = preview(&k, &s, None, id).unwrap();
    assert_eq!(v["recovering"], true);
    assert_eq!(v["files_revert_possible"], false);
    let out = apply(&k, &s, None, id, &v, false).unwrap();
    assert_eq!(out["attachment_id"], "shared-owned-id");
    assert_eq!(out["text"], "");
    assert_eq!(count(&k, &s), 0);
}
#[test]
fn rewind_project_conflict_in_incomplete_compensation_keeps_user_bytes_and_can_resume_after_review()
{
    use tools::rewind_files::{self, Edit};
    let w = tempfile::tempdir().unwrap();
    let root = w.path();
    let scope = tools::project_memory::scope(root).unwrap();
    let token = uuid::Uuid::new_v4().simple().to_string();
    let e = Edit {
        path: "file.txt".into(),
        before: Some("before".into()),
        after: "after".into(),
        order: 1,
    };
    fs::write(root.join("file.txt"), "after").unwrap();
    rewind_files::apply(root, &scope, &e, &token, 0).unwrap();
    let backup = root.join(format!(".vera-rewind-{token}-0.bak"));
    let scratch = backup.with_extension("restore-tmp");
    fs::rename(root.join("file.txt"), &scratch).unwrap(); // process died during reverse compensation
    fs::write(root.join("file.txt"), "human during interruption").unwrap();
    assert!(rewind_files::compensate(root, &scope, &e, &token, 0).is_err());
    assert_eq!(
        fs::read_to_string(root.join("file.txt")).unwrap(),
        "human during interruption"
    );
    assert_eq!(fs::read_to_string(&backup).unwrap(), "after");
    let user_saved = root.join("human-reviewed-copy.txt");
    fs::rename(root.join("file.txt"), &user_saved).unwrap();
    rewind_files::compensate(root, &scope, &e, &token, 0).unwrap();
    assert_eq!(fs::read_to_string(root.join("file.txt")).unwrap(), "after");
    assert_eq!(
        fs::read_to_string(user_saved).unwrap(),
        "human during interruption"
    );
    assert!(!scratch.exists() && !backup.exists());
}

#[test]
fn rewind_stress_129_paths_is_atomic_or_chat_only_not_a_partial_128() {
    let profile = tempfile::tempdir().unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    let k = kernel(profile.path());
    let s = session(&k, Some(root));
    let target = user(&k, &s, "bulk", "Generate only the test fixtures.");
    for i in 0..129 {
        edit(
            &k,
            &s,
            "bulk",
            target,
            root,
            &format!("sample-{i:03}.txt"),
            None,
            "synthetic",
        );
    }
    answer(&k, &s, "bulk", "Done", &[]);
    let preview1 = preview(&k, &s, Some(root), target).unwrap();
    assert_eq!(preview1["files_revert_possible"], false);
    assert!(preview1["untracked"]
        .as_array()
        .unwrap()
        .contains(&json!("rollback_batch_limit")));
    assert!(apply(&k, &s, Some(root), target, &preview1, true).is_err());
    assert_eq!(count(&k, &s), 2);
    assert_eq!(fs::read_dir(root).unwrap().count(), 129);
    let ok = apply(&k, &s, Some(root), target, &preview1, false).unwrap();
    assert_eq!(ok["restored_files"], 0);
    assert_eq!(fs::read_dir(root).unwrap().count(), 129);
}
#[test]
fn rewind_stress_thousand_turns_archived_once_and_only_prefix_survives() {
    let profile = tempfile::tempdir().unwrap();
    let k = kernel(profile.path());
    let s = session(&k, None);
    // Seed in one SQLite transaction so the stress cost here measures rewind/archive,
    // not two thousand independent fsyncs while stress-testing a user's computer.
    let target = {
        let mut inner = k.inner.lock().unwrap();
        let db = &mut inner.history.db;
        let tx = db.transaction().unwrap();
        let mut target = 0;
        {
            let mut q=tx.prepare("INSERT INTO messages(session_id,role,content,created_at,kind,metadata_json) VALUES(?1,?2,?3,0,'text',?4)").unwrap();
            for i in 0..1_000 {
                let meta = json!({"task_id":format!("seed-{i}")}).to_string();
                q.execute(params![s, "user", format!("prompt-sequence-{i:04}"), meta])
                    .unwrap();
                if i == 32 {
                    target = tx.last_insert_rowid() as u64;
                }
                q.execute(params![
                    s,
                    "assistant",
                    format!("answer-sequence-{i:04}"),
                    meta
                ])
                .unwrap();
            }
        }
        tx.commit().unwrap();
        target
    };
    let card = preview(&k, &s, None, target).unwrap();
    assert_eq!(card["removed_messages"], 1936);
    let out = apply(&k, &s, None, target, &card, false).unwrap();
    assert_eq!(out["removed_messages"], 1936);
    assert_eq!(count(&k, &s), 64);
    assert!(apply(&k, &s, None, target, &card, false).is_err());
    drop(k);
    let k = kernel(profile.path());
    assert_eq!(sql(&k,&s,"SELECT count(*) FROM rewind_archive a JOIN session_rewinds s ON s.token=a.token WHERE s.session_id=?"),1936);
    let inner = k.inner.lock().unwrap();
    let h = &inner.history;
    let scope = h.scope_now(&s).unwrap().unwrap();
    let (pairs, _) = h
        .raw_context(&s, &scope, i64::MAX, "New branch", 8192)
        .unwrap();
    assert!(pairs.iter().any(|(_, v)| v == "prompt-sequence-0031"));
    assert!(!pairs
        .iter()
        .any(|(_, v)| v == "prompt-sequence-0032" || v == "answer-sequence-0999"));
}

fn immediate(k: &Kernel, s: &str, root: Option<&Path>, id: u64) -> Result<Value, String> {
    k.session(SessionAction::RewindStart {
        session_id: s.into(),
        workspace: root.map(Path::to_path_buf),
        message_id: id,
    })
}
fn pending(k: &Kernel, s: &str, root: Option<&Path>) -> Result<Value, String> {
    k.session(SessionAction::RewindState {
        session_id: s.into(),
        workspace: root.map(Path::to_path_buf),
    })
}
fn cancel_edit(k: &Kernel, s: &str, root: Option<&Path>, dto: &Value) -> Result<Value, String> {
    k.session(SessionAction::RewindCancel {
        session_id: s.into(),
        workspace: root.map(Path::to_path_buf),
        undo_token: dto["undo_token"].as_str().unwrap().into(),
    })
}
#[test]
fn immediate_edit_cancel_restores_exact_chat_checkpoint_plan_and_files_after_restart() {
    let prof = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let root = work.path();
    let k = kernel(prof.path());
    let s = session(&k, Some(root));
    let old = user(&k, &s, "early", "Keep stable.txt untouched");
    answer(&k, &s, "early", "OK", &[]);
    fs::write(root.join("a.txt"), "alpha\r\n").unwrap();
    let id = user(&k, &s, "edit", "Edit two files");
    edit(&k, &s, "edit", id, root, "a.txt", Some("alpha"), "beta");
    edit(&k, &s, "edit", id, root, "new.txt", None, "new body");
    let head = answer(
        &k,
        &s,
        "edit",
        "Changed exactly",
        &["project_write", "project_write"],
    );
    let sc = k
        .inner
        .lock()
        .unwrap()
        .history
        .scope_now(&s)
        .unwrap()
        .unwrap();
    let original = {
        let inner = k.inner.lock().unwrap();
        let db = &inner.history.db;
        db.execute("INSERT INTO session_compactions(id,session_id,epoch,folder,first_id,covers,format,body,partial,status,metrics,created_at) VALUES('keep-cp',?1,?2,?3,?4,?5,1,?6,0,'ready','{}',0)",params![s,sc.epoch,sc.folder,old as i64,head as i64,json!([{"id":id,"kind":"goal","quote":"Edit two files"}]).to_string()]).unwrap();
        db.execute(
            "UPDATE context_epochs SET active='keep-cp' WHERE session_id=?",
            [&s],
        )
        .unwrap();
        db.execute("INSERT INTO vera_plans(session_id,task_id,state,ready,completed) VALUES(?,'edit','{}',1,1)",[&s]).unwrap();
        db.query_row("SELECT json_group_array(json_object('id',id,'role',role,'body',content,'time',created_at,'meta',metadata_json)) FROM messages WHERE session_id=?",[&s],|r|r.get::<_,String>(0)).unwrap()
    };
    let dto = immediate(&k, &s, Some(root), id).unwrap();
    assert_eq!(dto["text"], "Edit two files");
    assert_eq!(dto["restored_files"], 2);
    assert_eq!(dto["undo_available"], true);
    assert_eq!(count(&k, &s), 2);
    assert_eq!(fs::read(root.join("a.txt")).unwrap(), b"alpha\r\n");
    assert!(!root.join("new.txt").exists());
    assert!(immediate(&k, &s, Some(root), old).is_err());
    drop(k);
    let k = kernel(prof.path());
    assert_eq!(
        pending(&k, &s, Some(root)).unwrap()["pending"]["undo_token"],
        dto["undo_token"]
    );
    assert_eq!(
        pending(&k, &s, None).unwrap()["pending"]["scope_mismatch"],
        true
    );
    assert!(cancel_edit(&k, &s, None, &dto).is_err());
    let outcome = cancel_edit(&k, &s, Some(root), &dto).unwrap();
    assert_eq!(outcome["epoch"], sc.epoch);
    assert_eq!(outcome["checkpoint"]["id"], "keep-cp");
    assert_eq!(count(&k, &s), 4);
    assert_eq!(fs::read(root.join("a.txt")).unwrap(), b"beta\r\n");
    assert_eq!(
        fs::read_to_string(root.join("new.txt")).unwrap(),
        "new body"
    );
    assert_eq!(fs::read_dir(root).unwrap().count(), 2);
    let inner = k.inner.lock().unwrap();
    let db = &inner.history.db;
    let body:String=db.query_row("SELECT json_group_array(json_object('id',id,'role',role,'body',content,'time',created_at,'meta',metadata_json)) FROM messages WHERE session_id=?",[&s],|r|r.get(0)).unwrap();
    assert_eq!(body, original);
    assert_eq!(
        db.query_row(
            "SELECT task_id FROM vera_plans WHERE session_id=?",
            [&s],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "edit"
    );
    drop(inner);
    assert!(pending(&k, &s, Some(root)).unwrap()["pending"].is_null());
    assert!(cancel_edit(&k, &s, Some(root), &dto).is_err());
}
#[test]
fn immediate_edit_atomic_conflicts_and_cancel_never_overwrite_an_external_edit() {
    let prof = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let root = work.path();
    let k = kernel(prof.path());
    let s = session(&k, Some(root));
    let id = user(&k, &s, "edit", "Create two files");
    for name in ["a.txt", "b.txt"] {
        edit(&k, &s, "edit", id, root, name, None, "from Vera");
    }
    answer(&k, &s, "edit", "Done", &["project_write", "project_write"]);
    fs::write(root.join("b.txt"), "manual-before").unwrap();
    assert!(immediate(&k, &s, Some(root), id).is_err());
    assert_eq!(count(&k, &s), 2);
    assert!(root.join("a.txt").exists());
    assert_eq!(
        fs::read_to_string(root.join("b.txt")).unwrap(),
        "manual-before"
    );
    fs::write(root.join("b.txt"), "from Vera").unwrap();
    let dto = immediate(&k, &s, Some(root), id).unwrap();
    assert_eq!(count(&k, &s), 0);
    fs::write(root.join("a.txt"), "manual-after").unwrap();
    assert!(cancel_edit(&k, &s, Some(root), &dto).is_err());
    assert_eq!(count(&k, &s), 0);
    assert!(!root.join("b.txt").exists());
    assert_eq!(
        fs::read_to_string(root.join("a.txt")).unwrap(),
        "manual-after"
    );
    assert_eq!(
        pending(&k, &s, Some(root)).unwrap()["pending"]["undo_token"],
        dto["undo_token"]
    );
    // A different session's new write invalidates Undo even if its output matches.
    let t = session(&k, Some(root));
    let foreign = user(&k, &t, "foreign", "Create b");
    edit(&k, &t, "foreign", foreign, root, "b.txt", None, "from Vera");
    answer(&k, &t, "foreign", "Done", &["project_write"]);
    assert!(cancel_edit(&k, &s, Some(root), &dto).is_err());
    assert_eq!(fs::read_to_string(root.join("b.txt")).unwrap(), "from Vera");
}
#[test]
fn immediate_edit_send_finalizes_only_valid_user_turn_not_other_commands() {
    let prof = tempfile::tempdir().unwrap();
    let k = kernel(prof.path());
    let s = session(&k, None);
    let id = user(&k, &s, "edit", "Selected original");
    answer(&k, &s, "edit", "Old answer", &[]);
    let dto = immediate(&k, &s, None, id).unwrap();
    assert_eq!(count(&k, &s), 0);
    let mut cmd = request(&s, None, "compact-command");
    cmd.text = "/compact".into();
    assert!(k.submit(cmd).is_err());
    let mut voice = request(&s, None, "voice-command");
    voice.voice_input = true;
    assert!(k.submit(voice).is_err());
    let mut invalid = request(&s, None, "invalid");
    invalid.attachment_id = Some("missing".into());
    assert!(k.submit(invalid).is_err());
    assert_eq!(
        pending(&k, &s, None).unwrap()["pending"]["undo_token"],
        dto["undo_token"]
    );
    k.submit(request(&s, None, "new-message")).unwrap();
    assert!(pending(&k, &s, None).unwrap()["pending"].is_null());
    assert!(cancel_edit(&k, &s, None, &dto).is_err());
    k.cancel("new-message");
    assert_eq!(sql(&k,&s,"SELECT count(*) FROM rewind_archive a JOIN session_rewinds r ON r.token=a.token WHERE r.session_id=?"),2);
}
#[test]
fn immediate_cancel_resumes_interrupted_reverse_restore() {
    use tools::rewind_files::{self, Edit};
    let p = tempfile::tempdir().unwrap();
    let w = tempfile::tempdir().unwrap();
    let root = w.path();
    let k = kernel(p.path());
    let s = session(&k, Some(root));
    let id = user(&k, &s, "ed", "Create two");
    for n in ["a.txt", "b.txt"] {
        edit(&k, &s, "ed", id, root, n, None, n);
    }
    answer(&k, &s, "ed", "Done", &["project_write", "project_write"]);
    let dto = immediate(&k, &s, Some(root), id).unwrap();
    let token = dto["undo_token"].as_str().unwrap();
    {
        let inner = k.inner.lock().unwrap();
        let db = &inner.history.db;
        let (raw, folder): (String, String) = db
            .query_row(
                "SELECT manifest,folder FROM session_rewinds WHERE token=?",
                [token],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        let edits: Vec<Edit> = serde_json::from_str(&raw).unwrap();
        db.execute(
            "UPDATE session_rewinds SET status='cancelling' WHERE token=?",
            [token],
        )
        .unwrap();
        rewind_files::compensate(root, &folder, &edits[0], token, 0).unwrap();
    }
    drop(k);
    let k = kernel(p.path());
    assert_eq!(
        pending(&k, &s, Some(root)).unwrap()["pending"]["recovering"],
        true
    );
    assert!(k.submit(request(&s, Some(root), "cannot-run-yet")).is_err());
    cancel_edit(&k, &s, Some(root), &dto).unwrap();
    assert_eq!(count(&k, &s), 2);
    assert_eq!(fs::read_dir(root).unwrap().count(), 2);
}

#[test]
fn immediate_undo_remembers_foreign_writer_even_if_that_chat_is_deleted() {
    let prof = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let root = work.path();
    let k = kernel(prof.path());
    let s = session(&k, Some(root));
    let foreign = session(&k, Some(root));
    fs::write(root.join("a.txt"), "before").unwrap();
    let id = user(&k, &s, "edit", "Edit a");
    edit(&k, &s, "edit", id, root, "a.txt", Some("before"), "after");
    answer(&k, &s, "edit", "Done", &["project_write"]);
    let dto = immediate(&k, &s, Some(root), id).unwrap();
    let n = user(&k, &foreign, "f", "Edit and restore");
    edit(
        &k,
        &foreign,
        "f",
        n,
        root,
        "a.txt",
        Some("before"),
        "foreign",
    );
    edit(
        &k,
        &foreign,
        "f",
        n,
        root,
        "a.txt",
        Some("foreign"),
        "before",
    );
    answer(
        &k,
        &foreign,
        "f",
        "Done",
        &["project_write", "project_write"],
    );
    k.session(SessionAction::Delete {
        session_id: foreign,
    })
    .unwrap();
    assert!(cancel_edit(&k, &s, Some(root), &dto).is_err());
    assert_eq!(count(&k, &s), 0);
    assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "before");
}


#[test]
#[ignore="isolated Windows contention benchmark; intentionally holds the restore barrier for 120 ms"]
fn benchmark_rewind_contention_with_independent_active_turn() {
    use std::{sync::mpsc,thread,time::{Duration,Instant}};
    for simulated_delay in [Duration::ZERO, Duration::from_millis(120)] {
        let profile=tempfile::tempdir().unwrap();
        let workspace=tempfile::tempdir().unwrap();
        let other_workspace=tempfile::tempdir().unwrap();
        let root=workspace.path();
        let k=kernel(profile.path());
        let target_session=session(&k,Some(root));
        let other_session=session(&k,Some(other_workspace.path()));
        let target=user(&k,&target_session,"bulk-create","Create synthetic files");
        let body="isolated test content ".repeat(512);
        for i in 0..48 { edit(&k,&target_session,"bulk-create",target,root,&format!("sample-{i:03}.txt"),None,&body); }
        answer(&k,&target_session,"bulk-create","Synthetic done",&["project_write"]);
        let dto=preview(&k,&target_session,Some(root),target).unwrap();
        assert_eq!(dto["files_revert_possible"],true);
        k.submit(request(&other_session,Some(other_workspace.path()),"independent")).unwrap();
        let mut turn=k.begin().expect("active independent request");
        let (entered_tx,entered_rx)=mpsc::channel();
        let (release_tx,release_rx)=mpsc::channel();
        let worker=k.clone();
        let root=root.to_path_buf();
        let apply_thread=thread::spawn(move|| {
            rewind::BEFORE_RESTORE.with(|hook|*hook.borrow_mut()=Some(Box::new(move||{
                entered_tx.send(()).unwrap();
                release_rx.recv_timeout(Duration::from_secs(10)).unwrap();
            })));
            let t=Instant::now();
            let result=apply(&worker,&target_session,Some(&root),target,&dto,true).unwrap();
            (t.elapsed(),result)
        });
        entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        let (called_tx,called_rx)=mpsc::channel();
        let (done_tx,done_rx)=mpsc::channel();
        let stopper=k.clone();
        let stop_thread=thread::spawn(move||{
            let t=Instant::now();
            called_tx.send(()).unwrap();
            stopper.cancel("independent");
            done_tx.send(t.elapsed()).unwrap();
        });
        called_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        if !simulated_delay.is_zero() {
            thread::sleep(simulated_delay);
            assert!(done_rx.try_recv().is_err(),"Stop should be blocked by current global mutex");
        }
        let release=Instant::now();
        release_tx.send(()).unwrap();
        let stop_latency=done_rx.recv_timeout(Duration::from_secs(30)).unwrap();
        let (rewind_duration,result)=apply_thread.join().unwrap();
        stop_thread.join().unwrap();
        assert_eq!(result["restored_files"],48);
        assert!(turn.cancelled.try_recv().is_ok());
        assert_eq!(std::fs::read_dir(workspace.path()).unwrap().filter_map(Result::ok)
            .filter(|e|e.file_name().to_string_lossy().starts_with("sample-")).count(),0);
        println!("rewind files=48 bytes_per_file={} intentional_delay_ms={} stop_wait_us={} full_rewind_us={} after_release_us={}",
            body.len(),simulated_delay.as_millis(),stop_latency.as_micros(),rewind_duration.as_micros(),release.elapsed().as_micros());
    }
}
