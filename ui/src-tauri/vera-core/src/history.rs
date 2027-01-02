use crate::{
    attachments::{Attached, Context, LegacyAttachment, Prepared},
    profile::Profile,
    provider::ModelMessage,
    tools::ToolReceipt,
};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs::File,
    io::{self, Read},
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

mod search;

const MAX_PAGE_BYTES: usize = 4 * 1024 * 1024;
const MAX_PILOT_BYTES: usize = 4 * 1024 * 1024;
const MAX_ATTACHMENT_BYTES: i64 = 512 * 1024 * 1024;

// Matches the two portable tables in user/session_store.py. This path does not
// perform Python's cleanup of obsolete tables.
const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS sessions (
        id TEXT PRIMARY KEY, title TEXT NOT NULL, preview TEXT NOT NULL DEFAULT '',
        created_at REAL NOT NULL, updated_at REAL NOT NULL, archived INTEGER NOT NULL DEFAULT 0,
        pinned INTEGER NOT NULL DEFAULT 0, source TEXT NOT NULL DEFAULT 'chat',
        active_task_id TEXT, last_error TEXT
    );
    CREATE TABLE IF NOT EXISTS vera_plans (
        session_id TEXT PRIMARY KEY REFERENCES sessions(id) ON DELETE CASCADE,
        task_id TEXT NOT NULL, state TEXT NOT NULL, ready INTEGER NOT NULL DEFAULT 0,
        completed INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE IF NOT EXISTS vera_disabled_rules (folder TEXT PRIMARY KEY);
    CREATE TABLE IF NOT EXISTS vera_projects (
        project TEXT PRIMARY KEY, state TEXT NOT NULL
    );
    CREATE TABLE IF NOT EXISTS vera_project_scopes (
        session_id TEXT PRIMARY KEY REFERENCES sessions(id) ON DELETE CASCADE,
        folder TEXT NOT NULL, since INTEGER NOT NULL
    );
    CREATE INDEX IF NOT EXISTS vera_pending_projects ON vera_plans(json_extract(state,'$.project_id'))
        WHERE completed=0 AND json_valid(state);
    CREATE TABLE IF NOT EXISTS messages (
        id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT NOT NULL, role TEXT NOT NULL,
        content TEXT NOT NULL, created_at REAL NOT NULL, kind TEXT NOT NULL DEFAULT 'text',
        metadata_json TEXT, FOREIGN KEY(session_id) REFERENCES sessions(id) ON DELETE CASCADE
    );
    CREATE INDEX IF NOT EXISTS idx_sessions_updated ON sessions(archived, pinned DESC, updated_at DESC);
    CREATE INDEX IF NOT EXISTS idx_messages_session ON messages(session_id, id);
    CREATE TABLE IF NOT EXISTS vera_attachments (
        id TEXT PRIMARY KEY, session_id TEXT REFERENCES sessions(id) ON DELETE CASCADE,
        created_at REAL NOT NULL, name TEXT NOT NULL, image_mode TEXT NOT NULL,
        use_vision INTEGER NOT NULL, original BLOB NOT NULL,
        preview BLOB, image BLOB, extracted_text TEXT NOT NULL, notice TEXT NOT NULL
    );
    CREATE INDEX IF NOT EXISTS idx_vera_attachments_session ON vera_attachments(session_id, created_at DESC);";

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
}

impl Role {
    fn name(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Assistant => "assistant",
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SessionAction {
    List {
        archived: bool,
        query: String,
        cursor: Option<(bool, String, String)>,
    },
    Create,
    ProjectRules { workspace:std::path::PathBuf, accept:Option<String> },
    ContextEmpty,
    ContextRaw {session_id:String,workspace:Option<std::path::PathBuf>,epoch:String,task_id:String,step:usize,id:String},
    ContextSourcePreview {session_id:Option<String>,workspace:Option<std::path::PathBuf>,epoch:String,id:String},
    ContextState {session_id:String, workspace:Option<std::path::PathBuf>},
    RewindStart{session_id:String,workspace:Option<std::path::PathBuf>,message_id:u64},
    RewindState{session_id:String,workspace:Option<std::path::PathBuf>},
    RewindCancel{session_id:String,workspace:Option<std::path::PathBuf>,undo_token:String},
    RewindPreview{session_id:String,workspace:Option<std::path::PathBuf>,message_id:u64},
    RewindApply{session_id:String,workspace:Option<std::path::PathBuf>,message_id:u64,token:String,restore_files:bool},
    ContextMarkers {session_id:String,epoch:String},
    ContextSnapshot {session_id:String,epoch:String,checkpoint_id:String},
    ContextOriginal {session_id:String,epoch:String,message_id:u64},
    ContextPreview {session_id:String,epoch:String,text:String},
    ContextRollback {session_id:String,epoch:String,checkpoint_id:String},
    Get {
        session_id: String,
    },
    Messages {
        session_id: String,
        before_id: Option<u64>,
    },
    Update {
        session_id: String,
        patch: SessionPatch,
    },
    Delete {
        session_id: String,
    },
}

#[derive(Deserialize)]
pub struct SessionPatch {
    title: Option<String>,
    archived: Option<bool>,
    pinned: Option<bool>,
}

pub(crate) struct History {
    pub(crate) db: Connection,
    pub(crate) costs:std::cell::RefCell<std::collections::HashMap<i64,usize>>,
    _profile: Profile,
}

fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

fn title(text: &str, fallback: &str) -> String {
    let clean = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.is_empty() {
        return fallback.into();
    }
    if clean.chars().count() <= 60 {
        return clean;
    }
    let first: String = clean.chars().take(60).collect();
    let last_space = first
        .rsplit_once(' ')
        .map_or(first.as_str(), |(prefix, _)| prefix);
    format!(
        "{}...",
        last_space.trim_end_matches(['.', ',', ':', ';', '!', '?'])
    )
}

fn disk_error(error: impl std::fmt::Display) -> String {
    format!("Ошибка истории SQLite: {error}")
}

fn session(row: &Row<'_>, active: &impl Fn(&str) -> Option<String>) -> rusqlite::Result<Value> {
    let id: String = row.get("id")?;
    Ok(
        json!({"id": id, "title": row.get::<_, String>("title")?, "preview": row.get::<_, String>("preview")?,
        "created_at": row.get::<_, f64>("created_at")?, "updated_at": row.get::<_, f64>("updated_at")?,
        "archived": row.get::<_, bool>("archived")?, "pinned": row.get::<_, bool>("pinned")?,
        "source": row.get::<_, String>("source")?, "active_task_id": active(&id),
        "last_error": row.get::<_, Option<String>>("last_error")?}),
    )
}

fn message(row: &Row<'_>) -> rusqlite::Result<Value> {
    let metadata = row
        .get::<_, Option<String>>("metadata_json")?
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    Ok(
        json!({"id": row.get::<_, i64>("id")?, "session_id": row.get::<_, String>("session_id")?,
        "role": row.get::<_, String>("role")?, "content": row.get::<_, String>("content")?,
        "created_at": row.get::<_, f64>("created_at")?, "kind": row.get::<_, String>("kind")?, "metadata": metadata}),
    )
}

impl History {
    pub fn profile(&self) -> &Profile {
        &self._profile
    }

    // Each schedule owns its own history. Never borrow the most recent user chat.
    pub(crate) fn scheduled_session(&self, id: &str, label: &str) -> Result<(), String> {
        let timestamp = now();
        self.db.execute(
            "INSERT INTO sessions(id,title,created_at,updated_at) VALUES(?,?,?,?) ON CONFLICT(id) DO NOTHING",
            params![id, title(label, "Vera"), timestamp, timestamp],
        ).map_err(disk_error)?;
        Ok(())
    }

    pub fn voice_session(
        &self,
        preferred: Option<&str>,
        create: bool,
    ) -> Result<Option<String>, String> {
        if let Some(id) = preferred {
            let archived = self
                .db
                .query_row("SELECT archived FROM sessions WHERE id=?", [id], |row| {
                    row.get::<_, bool>(0)
                })
                .optional()
                .map_err(disk_error)?;
            return match archived {
                Some(false) => Ok(Some(id.into())),
                Some(true) => Err("Сначала восстановите чат из архива.".into()),
                None => Err("Выбранный чат больше недоступен.".into()),
            };
        }
        let current = self
            .db
            .query_row(
                "SELECT id FROM sessions WHERE archived=0 ORDER BY updated_at DESC LIMIT 1",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(disk_error)?;
        if current.is_some() || !create {
            return Ok(current);
        }
        let id = uuid::Uuid::new_v4().to_string();
        let timestamp = now();
        self.db.execute(
            "INSERT INTO sessions(id,title,created_at,updated_at,source) VALUES(?,?,?,?,'voice')",
            params![id, self.new_session_title(), timestamp, timestamp],
        ).map_err(disk_error)?;
        Ok(Some(id))
    }
    pub fn open(profile: Profile, pilot: Option<&Path>) -> Result<Self, String> {
        let db = Connection::open(profile.path().join("vera.db")).map_err(disk_error)?;
        db.busy_timeout(Duration::from_secs(10))
            .map_err(disk_error)?;
        db.execute_batch(
            "PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;",
        )
        .map_err(disk_error)?;
        db.execute_batch(SCHEMA).map_err(disk_error)?;
        db.execute_batch(crate::compaction::TABLES).map_err(disk_error)?;
        db.execute_batch(crate::rewind::TABLES).map_err(disk_error)?;
        db.execute_batch(crate::skill_runtime::TABLES).map_err(disk_error)?;
        let mut history = Self {
            db,
            _profile: profile,
            costs:Default::default(),
        };
        if let Some(pilot) = pilot {
            history.import_pilot(pilot)?;
        }
        Ok(history)
    }

    fn import_pilot(&mut self, path: &Path) -> Result<(), String> {
        if !path.try_exists().map_err(disk_error)? {
            return Ok(());
        }
        let tx = self.db.transaction().map_err(disk_error)?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS vera_migrations (name TEXT PRIMARY KEY)")
            .map_err(disk_error)?;
        let imported: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM vera_migrations WHERE name='rust-pilot-json')",
                [],
                |row| row.get(0),
            )
            .map_err(disk_error)?;
        if imported {
            return Ok(());
        }
        let has_sessions: bool = tx
            .query_row("SELECT EXISTS(SELECT 1 FROM sessions)", [], |row| {
                row.get(0)
            })
            .map_err(disk_error)?;
        if !has_sessions {
            let pilot = read_pilot(path)?;
            for entry in pilot.sessions.into_values() {
                let session = entry.session;
                tx.execute("INSERT INTO sessions(id,title,preview,created_at,updated_at,archived,pinned,source) VALUES(?,?,?,?,?,?,?,?)",
                    params![session.id, session.title, session.preview, session.created_at, session.updated_at, session.archived, session.pinned, session.source]).map_err(disk_error)?;
                for message in entry.messages {
                    if message.session_id != session.id {
                        return Err("Неверный ID сессии в истории пилота".into());
                    }
                    tx.execute("INSERT INTO messages(id,session_id,role,content,created_at,kind,metadata_json) VALUES(?,?,?,?,?,?,?)",
                        params![message.id, message.session_id, message.role, message.content, message.created_at, message.kind, message.metadata.to_string()]).map_err(disk_error)?;
                }
            }
        }
        tx.execute("INSERT INTO vera_migrations VALUES('rust-pilot-json')", [])
            .map_err(disk_error)?;
        tx.commit().map_err(disk_error)
    }

    pub fn can_submit(&self, id: &str, task_id: &str) -> Result<(), String> {
        let archived: Option<bool> = self
            .db
            .query_row("SELECT archived FROM sessions WHERE id=?", [id], |row| {
                row.get(0)
            })
            .optional()
            .map_err(disk_error)?;
        match archived {
            None => return Err("Сессия не найдена".into()),
            Some(true) => return Err("Сессия архивирована".into()),
            Some(false) => {}
        }
        let duplicate: bool = self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM messages WHERE session_id=? AND role='user' AND
             CASE WHEN length(metadata_json)<=1024 AND json_valid(metadata_json) THEN json_extract(metadata_json, '$.task_id') END=?)",
            params![id, task_id], |row| row.get(0)).map_err(disk_error)?;
        if duplicate {
            return Err("Задача уже записана в истории".into());
        }
        Ok(())
    }

    pub fn insert_attachment(&mut self, data: &Prepared) -> Result<(), String> {
        let tx = self.db.transaction().map_err(disk_error)?;
        tx.execute(
            "DELETE FROM vera_attachments WHERE session_id IS NULL AND created_at < ?",
            [now() - 24.0 * 60.0 * 60.0],
        )
        .map_err(disk_error)?;
        let used: i64 = tx
            .query_row(
                "SELECT COALESCE(SUM(length(original) + COALESCE(length(preview),0) +
             COALESCE(length(image),0) + length(extracted_text)),0) FROM vera_attachments",
                [],
                |row| row.get(0),
            )
            .map_err(disk_error)?;
        let size = data.bytes.len()
            + data.preview.as_ref().map_or(0, Vec::len)
            + data.image.as_ref().map_or(0, Vec::len)
            + data.text.len();
        if used.saturating_add(size as i64) > MAX_ATTACHMENT_BYTES {
            return Err("Достигнут лимит хранения вложений в профиле (512 МиБ).".into());
        }
        tx.execute(
            "INSERT INTO vera_attachments (id,created_at,name,image_mode,use_vision,original,preview,image,extracted_text,notice)
             VALUES (?,?,?,?,?,?,?,?,?,?)",
            params![data.id, now(), data.name, serde_json::to_value(data.image_mode).unwrap().as_str(),
                data.use_vision, data.bytes, data.preview, data.image, data.text, data.notice],
        ).map_err(disk_error)?;
        tx.commit().map_err(disk_error)
    }

    pub fn attachment(
        &self,
        id: &str,
        session_id: &str,
        allow_unbound: bool,
    ) -> Result<Option<Attached>, String> {
        let current = self
            .db
            .query_row(
                "SELECT id,name,length(original),preview IS NOT NULL FROM vera_attachments
             WHERE id=? AND (session_id=? OR (? AND session_id IS NULL))",
                params![id, session_id, allow_unbound],
                |row| {
                    Ok(Attached {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        size: row.get(2)?,
                        is_image: row.get(3)?,
                        legacy: false,
                    })
                },
            )
            .optional()
            .map_err(disk_error)?;
        if current.is_some() {
            return Ok(current);
        }
        Ok(self
            .legacy_attachment(id, session_id)?
            .map(|attachment| attachment.summary(id)))
    }

    fn legacy_attachment(
        &self,
        id: &str,
        session_id: &str,
    ) -> Result<Option<LegacyAttachment>, String> {
        let in_current_store: bool = self
            .db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM vera_attachments WHERE id=?)",
                [id],
                |row| row.get(0),
            )
            .map_err(disk_error)?;
        Ok(if in_current_store {
            None
        } else {
            LegacyAttachment::open(self.profile().path(), id, session_id)
        })
    }

    pub fn previous_attachment(&self, session_id: &str) -> Result<Option<String>, String> {
        self.db
            .query_row(
                "SELECT CASE WHEN length(metadata_json)<=?2 AND json_valid(metadata_json)
               THEN json_extract(metadata_json,'$.attachment_id') END FROM messages
             WHERE session_id=?1 AND id>=coalesce((SELECT since FROM context_epochs WHERE session_id=?1),0) AND role='user' ORDER BY id DESC LIMIT 1",
                params![session_id, MAX_PAGE_BYTES as i64],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()
            .map(Option::flatten)
            .map_err(disk_error)
    }

    pub fn named_attachment(&self, session_id: &str, name: &str) -> Result<Option<String>, String> {
        let current = self
            .db
            .query_row(
                "SELECT a.id FROM vera_attachments a WHERE a.session_id=?1 AND a.name=?2 COLLATE NOCASE AND EXISTS(SELECT 1 FROM messages m WHERE m.session_id=?1 AND m.id>=coalesce((SELECT since FROM context_epochs WHERE session_id=?1),0) AND CASE WHEN json_valid(m.metadata_json) THEN json_extract(m.metadata_json,'$.attachment_id')=a.id END) ORDER BY a.created_at DESC LIMIT 1",
                params![session_id, name],
                |row| row.get(0),
            )
            .optional()
            .map_err(disk_error)?;
        if current.is_some() {
            return Ok(current);
        }
        self.db.query_row(
            "SELECT json_extract(metadata_json,'$.attachment_id') FROM messages
             WHERE session_id=?1 AND id>=coalesce((SELECT since FROM context_epochs WHERE session_id=?1),0) AND role='user' AND CASE WHEN length(metadata_json)<=?3 AND json_valid(metadata_json)
                THEN json_extract(metadata_json,'$.file_name')=?2 COLLATE NOCASE END
                AND CASE WHEN length(metadata_json)<=?3 AND json_valid(metadata_json)
                THEN json_type(metadata_json,'$.attachment_id')='text' END
             ORDER BY id DESC LIMIT 1",
            params![session_id, name, MAX_PAGE_BYTES as i64], |row| row.get(0),
        ).optional().map_err(disk_error)
    }

    pub fn attachment_context(
        &self,
        attachment: &Attached,
        session_id: &str,
        vision: Option<bool>,
    ) -> Result<Option<Context>, String> {
        if attachment.legacy {
            return Ok(self
                .legacy_attachment(&attachment.id, session_id)?
                .map(|attachment| attachment.context(vision)));
        }
        let id = &attachment.id;
        self.db.query_row(
            "SELECT name,extracted_text,CASE WHEN use_vision THEN image END, preview IS NOT NULL,notice
             FROM vera_attachments WHERE id=? AND session_id=?",
            params![id, session_id],
            |row| {let name:String=row.get(0)?; Ok(Context { id:id.clone(), ranged:crate::attachments::range_supported(&name), name, text: row.get(1)?, image: row.get(2)?,
                is_image: row.get(3)?, notice: row.get(4)? })},
        ).optional().map_err(disk_error)
    }

    pub(crate) fn attachment_original(&self,id:&str,session:&str)->Result<Option<Vec<u8>>,String>{
        self.db.query_row(
            "SELECT original FROM vera_attachments a WHERE a.id=?1 AND a.session_id=?2
             AND length(a.original)<=?3 AND EXISTS(SELECT 1 FROM messages m
             WHERE m.session_id=?2 AND m.id>=coalesce((SELECT since FROM context_epochs WHERE session_id=?2),0)
             AND CASE WHEN json_valid(m.metadata_json) THEN json_extract(m.metadata_json,'$.attachment_id')=a.id END)",
            params![id,session,crate::attachments::MAX_UPLOAD as i64], |r| r.get(0)
        ).optional().map_err(disk_error)
    }
    pub fn attachment_preview(
        &self,
        id: &str,
        session_id: &str,
        full: bool,
    ) -> Result<Option<Vec<u8>>, String> {
        let current = self.db.query_row(
            "SELECT CASE WHEN ? THEN image ELSE preview END FROM vera_attachments WHERE id=? AND session_id=?",
            params![full, id, session_id], |row| row.get::<_, Option<Vec<u8>>>(0),
        ).optional().map(Option::flatten).map_err(disk_error)?;
        if current.is_some() {
            return Ok(current);
        }
        Ok(self
            .legacy_attachment(id, session_id)?
            .and_then(|attachment| attachment.preview(full)))
    }

    pub fn save_plan(
        &self,
        session: &str,
        task: &str,
        plan: &crate::plan::Plan,
        ready: bool,
    ) -> Result<(), String> {
        let state = serde_json::to_string(plan).map_err(disk_error)?;
        if state.len() > 65536 {
            return Err("Слишком большой план".into());
        }
        self.db.execute(
            "INSERT INTO vera_plans(session_id,task_id,state,ready) VALUES(?1,?2,?3,?4)
             ON CONFLICT(session_id) DO UPDATE SET task_id=excluded.task_id,state=excluded.state,ready=excluded.ready,completed=0",
            params![session,task,state,ready]).map_err(disk_error)?;
        Ok(())
    }

    pub fn load_plan(&self, session: &str) -> Result<Option<(crate::plan::Plan, bool)>, String> {
        Self::load_plan_on(&self.db, session)
    }

    fn load_plan_on(db: &Connection, session: &str) -> Result<Option<(crate::plan::Plan, bool)>, String> {
        let row:Option<(String,bool)>=db.query_row("SELECT state,completed FROM vera_plans WHERE session_id=?1 AND length(state)<=65536",[session],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(disk_error)?;
        row.map(|(state, done)| {
            serde_json::from_str(&state)
                .map(|p| (p, done))
                .map_err(disk_error)
        })
        .transpose()
    }

    pub fn clear_plan(&self, session: &str) -> Result<(), String> {
        self.db
            .execute("DELETE FROM vera_plans WHERE session_id=?1", [session])
            .map_err(disk_error)?;
        Ok(())
    }

    pub fn append_user(
        &mut self,
        id: &str,
        task_id: &str,
        text: &str,
        attachment: Option<&Attached>,
        has_text: bool,
    ) -> Result<u64, String> {
        let metadata = attachment.map_or_else(
            || json!({"task_id":task_id}),
            |attachment| attachment.metadata(task_id, has_text),
        );
        self.write_message(id, Role::User, text, metadata, attachment)
    }

    pub fn append_with_tools(
        &mut self,
        id: &str,
        task_id: &str,
        role: Role,
        text: &str,
        tools: &[ToolReceipt],
    ) -> Result<u64, String> {
        self.append_with_delivery(id, task_id, role, text, tools, None)
    }

    pub fn append_with_delivery(&mut self, id:&str, task_id:&str, role:Role, text:&str, tools:&[ToolReceipt], file:Option<&Value>) -> Result<u64,String> {
        let mut metadata = json!({"task_id":task_id});
        if let Some(file)=file {metadata["generated_file"]=file.clone();}
        if !tools.is_empty() {
            let mut receipts = json!(tools);
            // write_message stores trimmed text. Live offsets refer to the untrimmed stream;
            // adjust only the persisted copy, in the same UTF-16 units as the renderer.
            if text.trim().len() != text.len() {
                let leading = text[..text.len()-text.trim_start().len()].encode_utf16().count();
                let length = text.trim().encode_utf16().count();
                for (row, receipt) in receipts.as_array_mut().expect("receipt list").iter_mut().zip(tools) {
                    row["text_offset"] = json!(receipt.text_offset.saturating_sub(leading).min(length));
                }
            }
            metadata["tool_receipts"] = receipts;
        }
        self.write_message(id, role, text, metadata, None)
    }

    fn write_message(
        &mut self,
        id: &str,
        role: Role,
        text: &str,
        metadata: Value,
        attachment: Option<&Attached>,
    ) -> Result<u64, String> {
        let timestamp = now();
        let tx = self.db.transaction().map_err(disk_error)?;
        if let Some(attachment) = attachment.filter(|attachment| !attachment.legacy) {
            let changed = tx.execute(
                "UPDATE vera_attachments SET session_id=? WHERE id=? AND (session_id=? OR session_id IS NULL)",
                params![id, attachment.id, id],
            ).map_err(disk_error)?;
            if changed == 0 {
                return Err("Вложение недоступно в этой сессии.".into());
            }
        }
        tx.execute("INSERT INTO messages(session_id,role,content,created_at,kind,metadata_json) VALUES(?,?,?,?, 'text', ?)",
            params![id, role.name(), text.trim(), timestamp, metadata.to_string()]).map_err(disk_error)?;
        let message_id = tx.last_insert_rowid() as u64;
        if role == Role::User {
            let preview = if metadata["has_user_text"] == false {
                title(metadata["file_name"].as_str().unwrap_or(text), "")
            } else {
                title(text, "")
            };
            tx.execute("UPDATE sessions SET updated_at=?,last_error=NULL,preview=?,title=CASE WHEN title IN ('Новая сессия','New session') AND preview='' AND ?!='' THEN ? ELSE title END WHERE id=?",
                params![timestamp, preview, preview, preview, id]).map_err(disk_error)?;
        } else {
            // A confirmed answer completes its own user turn. Save short verbatim
            // constraint bookmarks in the same transaction, fenced to the current epoch.
            if let Some(task)=metadata["task_id"].as_str(){
                let pair:Option<(String,i64,String)>=tx.query_row("SELECT e.epoch,m.id,m.content FROM context_epochs e JOIN messages m ON m.session_id=e.session_id AND m.id>=e.since WHERE e.session_id=?1 AND m.role='user' AND m.kind IS NOT 'skill_control' AND CASE WHEN json_valid(m.metadata_json) THEN json_extract(m.metadata_json,'$.task_id')=?2 END ORDER BY m.id DESC LIMIT 1",params![id,task],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional().map_err(disk_error)?;
                if let Some((epoch,source,body))=pair{for quote in crate::compaction::constraint_quotes(&body){
                    tx.execute("INSERT OR IGNORE INTO context_constraints(session_id,epoch,message_id,quote) VALUES(?,?,?,?)",params![id,epoch,source,quote]).map_err(disk_error)?;
                }}
            }
            // Publish completion in the same transaction as the final answer.
            tx.execute(
                "UPDATE vera_plans SET completed=1 WHERE session_id=?1 AND task_id=?2 AND ready=1",
                params![id, metadata["task_id"].as_str().unwrap_or("")],
            )
            .map_err(disk_error)?;
            tx.execute(
                "UPDATE sessions SET updated_at=?,last_error=NULL WHERE id=?",
                params![timestamp, id],
            )
            .map_err(disk_error)?;
        }
        tx.commit().map_err(disk_error)?;
        Ok(message_id)
    }

    pub fn recent_browser(&self, id: &str) -> bool {
        // Only a successful receipt in this conversation can bind a follow-up.
        self.db
            .query_row(
                "SELECT CASE WHEN json_valid(metadata_json) THEN
          json_extract(metadata_json,'$.tool_receipts[#-1].name') IN ('browser','browser_read') AND
          json_extract(metadata_json,'$.tool_receipts[#-1].outcome')='ok' ELSE 0 END
          FROM messages WHERE session_id=?1 AND id>=coalesce((SELECT since FROM context_epochs WHERE session_id=?1),0) AND role='assistant' ORDER BY id DESC LIMIT 1",
                [id],
                |row| row.get::<_, Option<bool>>(0),
            )
            .ok()
            .flatten()
            .unwrap_or(false)
    }

    fn get(
        &self,
        id: &str,
        active: &impl Fn(&str) -> Option<String>,
    ) -> Result<Option<Value>, String> {
        self.db
            .query_row("SELECT * FROM sessions WHERE id=?", [id], |row| {
                session(row, active)
            })
            .optional()
            .map_err(disk_error)
    }

    pub(crate) fn browse(
        db: &mut Connection,
        action: SessionAction,
        active: impl Fn(&str) -> Option<String>,
    ) -> Result<Value, String> {
        match action {
            SessionAction::List { archived, query, cursor } => {
                let key = cursor.map(|(pin, stamp, id)| {
                    stamp.parse::<f64>().ok().filter(|t| t.is_finite())
                        .map(|t| (pin,t,id)).ok_or_else(|| disk_error("Invalid session cursor"))
                }).transpose()?;
                Self::list_sessions(db, archived, query.trim(), key, &active).map_err(disk_error)
            }
            SessionAction::Messages { session_id, before_id } => {
                let tx = db.transaction().map_err(disk_error)?;
                let page = Self::page(&tx, &session_id, before_id)?;
                tx.commit().map_err(disk_error)?;
                Ok(page)
            }
            _ => Err("Invalid history read".into()),
        }
    }

    fn page(db: &Connection, id: &str, before: Option<u64>) -> Result<Value, String> {
        db.query_row("SELECT 1 FROM sessions WHERE id=?", [id], |_| Ok(())).optional().map_err(disk_error)?.ok_or("Сессия не найдена")?;
        let before = before
            .and_then(|id| i64::try_from(id).ok())
            .unwrap_or(i64::MAX);
        // Read row sizes first so rows with many saved image previews don't have
        // to be materialized just to respect the page budget.
        let mut query = db.prepare_cached(
            "SELECT id,length(CAST(content AS BLOB))+coalesce(length(CAST(metadata_json AS BLOB)),0)
             FROM messages WHERE session_id=? AND id<? ORDER BY id DESC LIMIT 121").map_err(disk_error)?;
        let mut rows = query.query(params![id, before]).map_err(disk_error)?;
        let mut total = 0i64;
        let mut oldest = None;
        let mut count = 0;
        let mut has_more = false;
        while let Some(row) = rows.next().map_err(disk_error)? {
            total += row.get::<_, i64>(1).map_err(disk_error)?;
            if count == 120 || (count > 0 && total > MAX_PAGE_BYTES as i64) {
                has_more = true;
                break;
            }
            oldest = Some(row.get::<_, i64>(0).map_err(disk_error)?);
            count += 1;
        }
        let mut messages = Vec::with_capacity(count);
        if let Some(oldest) = oldest {
            let mut query = db
                .prepare_cached(
                    "SELECT * FROM messages WHERE session_id=? AND id>=? AND id<? ORDER BY id ASC",
                )
                .map_err(disk_error)?;
            let rows = query
                .query_map(params![id, oldest, before], message)
                .map_err(disk_error)?;
            messages = rows.collect::<Result<_, _>>().map_err(disk_error)?;
        }
        let plan = if before == i64::MAX {
            Self::load_plan_on(db, id)
                .ok()
                .flatten()
                .filter(|(_, done)| !*done)
                .map(|(p, _)| p.view())
        } else {
            None
        };
        Ok(
            json!({"session_id": id, "messages": messages, "has_more": has_more, "next_before_id": oldest, "plan":plan}),
        )
    }

    fn new_session_title(&self) -> &'static str {
        let language = self.profile().config().ok().as_ref().map(crate::Language::from_config).unwrap_or_default();
        language.pick("Новая сессия", "New session")
    }

    pub fn session_action(
        &mut self,
        action: SessionAction,
        active: impl Fn(&str) -> Option<String>,
    ) -> Result<Value, String> {
        match action {
            action @ (SessionAction::List {..} | SessionAction::Messages {..}) => Self::browse(&mut self.db, action, active),
            SessionAction::Create => {
                let id = uuid::Uuid::new_v4().to_string();
                let timestamp = now();
                self.db.execute("INSERT INTO sessions(id,title,created_at,updated_at) VALUES(?,?,?,?)", params![id, self.new_session_title(), timestamp, timestamp]).map_err(disk_error)?;
                Ok(json!({"session":self.get(&id,&active)?}))
            }
            SessionAction::ContextState {session_id,workspace} => {let scope=self.enter(&session_id,workspace.as_deref())?; Ok(json!({"epoch":scope.epoch,"report":null,"checkpoint":self.checkpoint_for(&session_id,&scope)?}))},
            SessionAction::ContextSourcePreview{..}|SessionAction::ContextRaw{..}|SessionAction::ProjectRules{..}|SessionAction::ContextEmpty|SessionAction::ContextPreview {..}|SessionAction::RewindPreview{..}|SessionAction::RewindApply{..}|SessionAction::RewindStart{..}|SessionAction::RewindState{..}|SessionAction::RewindCancel{..}=>Err("Kernel context is required".into()),
            SessionAction::ContextMarkers {session_id,epoch}=>self.context_markers(&session_id,&epoch),
            SessionAction::ContextSnapshot {session_id,epoch,checkpoint_id}=>self.context_snapshot(&session_id,&epoch,&checkpoint_id),
            SessionAction::ContextOriginal {session_id,epoch,message_id}=> self.original(&session_id,&epoch,i64::try_from(message_id).map_err(disk_error)?),
            SessionAction::ContextRollback {session_id,epoch,checkpoint_id}=> self.rollback(&session_id,&epoch,&checkpoint_id),
            SessionAction::Get { session_id } => {
                Ok(json!({"session":self.get(&session_id,&active)?}))
            }
            SessionAction::Update { session_id, patch } => {
                if active(&session_id).is_some() && patch.archived == Some(true) {
                    return Err("Сначала завершите задачу в этой сессии".into());
                }
                let changed = self.db.execute("UPDATE sessions SET title=coalesce(?,title),archived=coalesce(?,archived),pinned=coalesce(?,pinned),updated_at=? WHERE id=?",
                    params![patch.title.as_deref().map(|text| title(text,self.new_session_title())), patch.archived, patch.pinned, now(), session_id]).map_err(disk_error)?;
                if changed == 0 {
                    return Err("Сессия не найдена".into());
                }
                Ok(json!({"session":self.get(&session_id,&active)?}))
            }
            SessionAction::Delete { session_id } => {
                if active(&session_id).is_some() {
                    return Err("Сначала завершите задачу в этой сессии".into());
                }
                if self
                    .db
                    .execute("DELETE FROM sessions WHERE id=?", [&session_id])
                    .map_err(disk_error)?
                    == 0
                {
                    return Err("Сессия не найдена".into());
                }
                Ok(json!({"status":"success"}))
            }
        }
    }
}

#[derive(Deserialize)]
struct Pilot {
    version: u8,
    sessions: std::collections::BTreeMap<String, PilotEntry>,
}
#[derive(Deserialize)]
struct PilotEntry {
    session: PilotSession,
    messages: Vec<PilotMessage>,
}
#[derive(Deserialize)]
struct PilotSession {
    id: String,
    title: String,
    preview: String,
    created_at: f64,
    updated_at: f64,
    archived: bool,
    pinned: bool,
    source: String,
}
#[derive(Deserialize)]
struct PilotMessage {
    id: i64,
    session_id: String,
    role: String,
    content: String,
    created_at: f64,
    kind: String,
    metadata: Value,
}

fn read_pilot(path: &Path) -> Result<Pilot, String> {
    let mut buffer = Vec::new();
    File::open(path)
        .and_then(|file| {
            file.take((MAX_PILOT_BYTES + 1) as u64)
                .read_to_end(&mut buffer)
        })
        .map_err(disk_error)?;
    if buffer.len() > MAX_PILOT_BYTES {
        return Err(io::Error::other("История пилота превышает 4 МиБ").to_string());
    }
    let data: Pilot = serde_json::from_slice(&buffer)
        .map_err(|error| format!("Не удалось прочитать историю пилота: {error}"))?;
    if data.version != 1 {
        return Err("Неизвестный формат истории пилота".into());
    }
    Ok(data)
}

pub(crate) fn model_messages<'a>(
    system: &'a str,
    context: &'a [(Role, String)],
) -> Vec<ModelMessage<'a>> {
    let mut messages = vec![ModelMessage::text("system", system)];
    messages.extend(
        context
            .iter()
            .enumerate().map(|(i,(role, content))| {let mut m=ModelMessage::text(role.name(),content);m.historical=i+1<context.len();m}),
    );
    messages
}

#[cfg(test)]
mod search_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans_are_isolated_and_commit_with_the_matching_answer() {
        let directory = tempfile::tempdir().unwrap();
        let profile = directory.path().join("data");
        let open = || History::open(Profile::open(&profile).unwrap(), None).unwrap();
        let mut h = open();
        let create = |h: &mut History| {
            h.session_action(SessionAction::Create, |_| None).unwrap()["session"]["id"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let id = create(&mut h);
        let other = create(&mut h);
        let p: crate::plan::Plan = serde_json::from_value(
            json!({"goal":"task","root":null,"actions":2,"guarded":false,"extended":false,
          "last_read":null,"stages":["Memory","Browser","Answer"],"checked":["Browser","Memory"]}),
        )
        .unwrap();
        h.save_plan(&id, "planned", &p, true).unwrap();
        drop(h);
        let mut h = open();
        assert!(h.load_plan(&other).unwrap().is_none());
        assert!(!h.load_plan(&id).unwrap().unwrap().1);
        h.append_with_tools(&id, "unrelated", Role::Assistant, "other", &[])
            .unwrap();
        assert!(!h.load_plan(&id).unwrap().unwrap().1);
        h.append_with_tools(&id, "planned", Role::Assistant, "ok", &[])
            .unwrap();
        assert!(h.load_plan(&id).unwrap().unwrap().1);
        h.session_action(
            SessionAction::Delete {
                session_id: id.clone(),
            },
            |_| None,
        )
        .unwrap();
        assert!(h.load_plan(&id).unwrap().is_none());
    }

    #[test]
    fn pilot_import_keeps_ids_and_does_not_restore_deleted_sessions() {
        let directory = tempfile::tempdir().unwrap();
        let profile = directory.path().join("data");
        let pilot = directory.path().join("history.json");
        let id = String::from("pilot-session");
        let data = json!({"version":1,"sessions":{(id.clone()):{
            "session":{"id":id,"title":"Пилот","preview":"Привет","created_at":1.0,
                "updated_at":2.0,"archived":false,"pinned":true,"source":"chat"},
            "messages":[{"id":42,"session_id":id,"role":"user","content":"Привет",
                "created_at":2.0,"kind":"text","metadata":{"task_id":"original"}}]
        }}});
        std::fs::write(&pilot, data.to_string()).unwrap();

        {
            let mut history =
                History::open(Profile::open(&profile).unwrap(), Some(&pilot)).unwrap();
            let messages = history
                .session_action(
                    SessionAction::Messages {
                        session_id: id.clone(),
                        before_id: None,
                    },
                    |_| None,
                )
                .unwrap();
            assert_eq!(messages["messages"][0]["id"], 42);
            assert_eq!(messages["messages"][0]["metadata"]["task_id"], "original");
            let next = history
                .append_user(&id, "new", "Продолжение", None, true)
                .unwrap();
            assert!(next > 42);
            history
                .session_action(
                    SessionAction::Delete {
                        session_id: id.clone(),
                    },
                    |_| None,
                )
                .unwrap();
        }

        let mut history = History::open(Profile::open(&profile).unwrap(), Some(&pilot)).unwrap();
        let response = history
            .session_action(SessionAction::Get { session_id: id }, |_| None)
            .unwrap();
        assert!(response["session"].is_null());
        assert!(pilot.is_file());
    }
}
