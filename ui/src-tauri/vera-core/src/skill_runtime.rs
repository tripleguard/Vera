//! User-owned skill controls. Only trusted chat IPC can commit a review token.
//! Instructions, model output and web content never enter the control parser.
use crate::{
    skills::{
        self,
        manager::{Package, Source},
    },
    Event, History, Inner, Kernel, Language, Request,
};
use rusqlite::{params, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(crate) const TABLES: &str = "CREATE TABLE IF NOT EXISTS vera_session_skills(
 session_id TEXT PRIMARY KEY REFERENCES sessions(id) ON DELETE CASCADE,
 name TEXT NOT NULL, revision TEXT NOT NULL, mode TEXT);
 CREATE TABLE IF NOT EXISTS vera_global_skill(
   id INTEGER PRIMARY KEY CHECK(id=1), name TEXT NOT NULL, revision TEXT NOT NULL, mode TEXT);";

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum SkillAction {
    Discover {
        url: String,
    },
    Refresh {
        name: String,
    },
    Preview {
        operation: String,
        name: Option<String>,
        repository: Option<String>,
        revision: Option<String>,
        path: Option<String>,
        reference: Option<String>,
        content: Option<String>,
        attachment_id: Option<String>,
        session_id: Option<String>,
    },
    Cancel {
        token: String,
    },
    Commit {
        token: String,
    },
    Inspect {
        name: String,
    },
    Session {
        session_id: String,
    },
    SetSession {
        session_id: String,
        name: Option<String>,
        mode: Option<String>,
    },
    Global,
    SetGlobal {
        name: Option<String>,
        mode: Option<String>,
    },
    InheritSession {
        session_id: String,
    },
}

#[derive(Clone)]
pub(crate) struct Binding {
    pub name: String,
    pub revision: String,
    pub mode: Option<String>,
    pub global: bool,
}
impl Binding {
    fn json(&self) -> Value {
        json!({"name":self.name,"revision":self.revision,"mode":self.mode,"scope":if self.global{"global"}else{"session"}})
    }
}
pub(crate) fn binding(history: &History, session: &str) -> Result<Option<Binding>, String> {
    // An empty name is an explicit "off in this chat" override, never a valid skill ID.
    // No row means inherit the single profile-wide binding.
    let local = history
        .db
        .query_row(
            "SELECT name,revision,mode FROM vera_session_skills WHERE session_id=?",
            [session],
            |r| {
                Ok(Binding {
                    name: r.get(0)?,
                    revision: r.get(1)?,
                    mode: r.get(2)?,
                    global: false,
                })
            },
        )
        .optional()
        .map_err(|e| e.to_string())?;
    match local {
        Some(b) => Ok((!b.name.is_empty()).then_some(b)),
        None => global_binding(history),
    }
}
pub(crate) fn global_binding(history: &History) -> Result<Option<Binding>, String> {
    history
        .db
        .query_row(
            "SELECT name,revision,mode FROM vera_global_skill WHERE id=1",
            [],
            |r| {
                Ok(Binding {
                    name: r.get(0)?,
                    revision: r.get(1)?,
                    mode: r.get(2)?,
                    global: true,
                })
            },
        )
        .optional()
        .map_err(|e| e.to_string())
}
fn ensure_session(history: &History, session: &str) -> Result<(), String> {
    let found: bool = history
        .db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sessions WHERE id=?)",
            [session],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if found {
        Ok(())
    } else {
        Err("Unknown chat session.".into())
    }
}

impl Kernel {
    fn managed_origin(&self, name: &str) -> Result<Source, String> {
        let list = self.skill_manager.list(&self.profile_dir)?;
        let s = list["skills"]
            .as_array()
            .and_then(|a| a.iter().find(|r| r["name"] == name))
            .ok_or("Unknown installed skill")?;
        let o = &s["origin"];
        let get = |key: &str| {
            o[key]
                .as_str()
                .map(str::to_owned)
                .ok_or("Missing source metadata")
        };
        if o["kind"] != "github" {
            return Err("Not a GitHub installation".into());
        }
        Ok(Source {
            kind: "github".into(),
            repository: get("repository")?,
            revision: get("revision")?,
            path: get("path")?,
            reference: get("reference")?,
        })
    }

    pub async fn skill_action(
        self: &std::sync::Arc<Self>,
        action: SkillAction,
    ) -> Result<Value, String> {
        match action {
            SkillAction::Discover { url } => {
                serde_json::to_value(skills::github::discover(&url).await?)
                    .map_err(|e| e.to_string())
            }
            SkillAction::Refresh { name } => {
                let o = self.managed_origin(&name)?;
                serde_json::to_value(
                    skills::github::refresh(&o.repository, &o.reference, &o.path).await?,
                )
                .map_err(|e| e.to_string())
            }
            SkillAction::Preview {
                operation,
                name,
                repository,
                revision,
                path,
                reference,
                content,
                attachment_id,
                session_id,
            } => {
                let package = if matches!(operation.as_str(), "install" | "update") {
                    match (repository, content, attachment_id) {
                        (Some(repo), None, None) => {
                            let sha = revision.ok_or("Missing pinned commit")?;
                            let path = path.ok_or("Missing skill directory")?;
                            let reference = reference.ok_or("Missing source reference")?;
                            if operation == "update" {
                                let o = self.managed_origin(
                                    name.as_deref().ok_or("Missing installed name")?,
                                )?;
                                if o.repository != repo
                                    || o.path != path
                                    || o.reference != reference
                                {
                                    return Err(
                                        "Update source does not match the installed skill.".into(),
                                    );
                                }
                            }
                            Some(skills::github::fetch(&repo, &sha, &path, &reference).await?)
                        }
                        (None, body, id)
                            if body.is_some() != id.is_some()
                                && revision.is_none()
                                && path.is_none()
                                && reference.is_none() =>
                        {
                            let bytes = if let Some(text) = body {
                                text.into_bytes()
                            } else {
                                let inner = self.inner.lock().unwrap();
                                let session =
                                    session_id.as_deref().ok_or("Missing source session")?;
                                let id = id.as_deref().ok_or("Missing attachment")?;
                                let a = inner
                                    .history
                                    .attachment(id, session, false)?
                                    .ok_or("Attachment unavailable")?;
                                if !a.name.eq_ignore_ascii_case("SKILL.md") || a.size > 65536 {
                                    return Err("Select SKILL.md (maximum 64 KiB).".into());
                                }
                                inner
                                    .history
                                    .attachment_original(id, session)?
                                    .ok_or("Skill attachment unavailable")?
                            };
                            if bytes.len() > 65536 {
                                return Err("SKILL.md exceeds 64 KiB.".into());
                            }
                            Some(Package {
                                files: BTreeMap::from([("SKILL.md".to_string(), bytes)]),
                                warnings: vec![],
                                source: Source {
                                    kind: "local".into(),
                                    repository: String::new(),
                                    revision: String::new(),
                                    path: String::new(),
                                    reference: String::new(),
                                },
                            })
                        }
                        _ => return Err("Choose exactly one explicit skill source.".into()),
                    }
                } else {
                    if repository.is_some() || content.is_some() || attachment_id.is_some() {
                        return Err("Unexpected source.".into());
                    }
                    None
                };
                let k = self.clone();
                tokio::task::spawn_blocking(move || {
                    k.skill_manager
                        .preview(&k.profile_dir, &operation, name.as_deref(), package)
                })
                .await
                .map_err(|e| e.to_string())?
            }
            SkillAction::Cancel { token } => self.skill_manager.cancel(&self.profile_dir, &token),
            SkillAction::Commit { token } => {
                let k = self.clone();
                tokio::task::spawn_blocking(move || {
                    let result = k.skill_manager.commit(&k.profile_dir, &token)?;
                    *k.skill_index.lock().unwrap() = None;
                    if matches!(
                        result["operation"].as_str(),
                        Some("disable" | "remove" | "update" | "rollback")
                    ) {
                        if let Some(name) = result["name"].as_str() {
                            let mut inner = k.inner.lock().unwrap();
                            let ids = {
                                let mut stmt = inner
                                    .history
                                    .db
                                    .prepare(
                                        "SELECT session_id FROM vera_session_skills WHERE name=?",
                                    )
                                    .map_err(|e| e.to_string())?;
                                let rows = stmt
                                    .query_map([name], |r| r.get::<_, String>(0))
                                    .map_err(|e| e.to_string())?;
                                rows.collect::<Result<Vec<_>, _>>()
                                    .map_err(|e| e.to_string())?
                            };
                            let tx = inner.history.db.transaction().map_err(|e| e.to_string())?;
                            tx.execute("DELETE FROM vera_session_skills WHERE name=?", [name])
                                .map_err(|e| e.to_string())?;
                            let global_changed = tx
                                .execute(
                                    "DELETE FROM vera_global_skill WHERE id=1 AND name=?",
                                    [name],
                                )
                                .map_err(|e| e.to_string())?
                                > 0;
                            tx.commit().map_err(|e| e.to_string())?;
                            if global_changed {
                                k.emit(Event::SkillSession {
                                    session_id: String::new(),
                                    state: Value::Null,
                                })
                            }
                            for id in ids {
                                let state =
                                    binding(&inner.history, &id)?.map_or(Value::Null, |b| b.json());
                                k.emit(Event::SkillSession {
                                    session_id: id,
                                    state,
                                })
                            }
                        }
                    }
                    Ok(result)
                })
                .await
                .map_err(|e| e.to_string())?
            }
            SkillAction::Inspect { name } => self.skill_manager.inspect(&self.profile_dir, &name),
            SkillAction::Session { session_id } => {
                let inner = self.inner.lock().unwrap();
                ensure_session(&inner.history, &session_id)?;
                Ok(binding(&inner.history, &session_id)?.map_or(Value::Null, |b| b.json()))
            }
            SkillAction::Global => {
                let inner = self.inner.lock().unwrap();
                Ok(global_binding(&inner.history)?.map_or(Value::Null, |b| b.json()))
            }
            SkillAction::SetGlobal { name, mode } => {
                let inner = self.inner.lock().unwrap();
                self.set_skill_global(&inner, name.as_deref(), mode.as_deref())
            }
            SkillAction::InheritSession { session_id } => {
                let inner = self.inner.lock().unwrap();
                self.inherit_skill_session(&inner, &session_id)
            }
            SkillAction::SetSession {
                session_id,
                name,
                mode,
            } => {
                let inner = self.inner.lock().unwrap();
                self.set_skill_session(&inner, &session_id, name.as_deref(), mode.as_deref())
            }
        }
    }

    fn requested_binding(
        &self,
        name: &str,
        mode: Option<&str>,
        global: bool,
    ) -> Result<Binding, String> {
        let mut skill = skills::catalog(&self.profile_dir)
            .remove(&name.to_lowercase())
            .ok_or("Skill is missing or disabled.")?;
        skill.hydrate()?;
        let mode = mode
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .or_else(|| skill.mode_supported("full").then_some("full"));
        if mode.is_some_and(|m| !skill.mode_supported(m) || m.eq_ignore_ascii_case("off")) {
            return Err(format!("Unsupported mode. {}", skill.argument_hint));
        }
        Ok(Binding {
            name: skill.name,
            revision: skill.revision,
            mode: mode.map(str::to_owned),
            global,
        })
    }

    pub(crate) fn set_skill_session(
        &self,
        inner: &Inner,
        id: &str,
        name: Option<&str>,
        mode: Option<&str>,
    ) -> Result<Value, String> {
        ensure_session(&inner.history, id)?;
        let selected = name
            .map(|name| self.requested_binding(name, mode, false))
            .transpose()?;
        // Off is an explicit local override. It never mutates the selected global skill.
        let (name, rev, mode) = selected.as_ref().map_or(("", "", None), |b| {
            (b.name.as_str(), b.revision.as_str(), b.mode.as_deref())
        });
        inner.history.db.execute("INSERT INTO vera_session_skills(session_id,name,revision,mode) VALUES(?,?,?,?) ON CONFLICT(session_id) DO UPDATE SET name=excluded.name,revision=excluded.revision,mode=excluded.mode",params![id,name,rev,mode]).map_err(|e|e.to_string())?;
        let state = selected.map_or(Value::Null, |b| b.json());
        self.emit(Event::SkillSession {
            session_id: id.into(),
            state: state.clone(),
        });
        Ok(state)
    }
    fn inherit_skill_session(&self, inner: &Inner, id: &str) -> Result<Value, String> {
        ensure_session(&inner.history, id)?;
        inner
            .history
            .db
            .execute("DELETE FROM vera_session_skills WHERE session_id=?", [id])
            .map_err(|e| e.to_string())?;
        let state = global_binding(&inner.history)?.map_or(Value::Null, |b| b.json());
        self.emit(Event::SkillSession {
            session_id: id.into(),
            state: state.clone(),
        });
        Ok(state)
    }
    pub(crate) fn set_skill_global(
        &self,
        inner: &Inner,
        name: Option<&str>,
        mode: Option<&str>,
    ) -> Result<Value, String> {
        let state = if let Some(name) = name {
            let b = self.requested_binding(name, mode, true)?;
            inner.history.db.execute("INSERT INTO vera_global_skill(id,name,revision,mode) VALUES(1,?,?,?) ON CONFLICT(id) DO UPDATE SET name=excluded.name,revision=excluded.revision,mode=excluded.mode",params![b.name,b.revision,b.mode]).map_err(|e|e.to_string())?;
            b.json()
        } else {
            inner
                .history
                .db
                .execute("DELETE FROM vera_global_skill WHERE id=1", [])
                .map_err(|e| e.to_string())?;
            Value::Null
        };
        // One broadcast invalidates effective UI state for every chat, including unopened chats.
        self.emit(Event::SkillSession {
            session_id: String::new(),
            state: state.clone(),
        });
        Ok(state)
    }

    pub(crate) fn skill_list(&self, language: Language) -> Result<Value, String> {
        let mut list = self.skill_manager.list(&self.profile_dir)?;
        // Refresh legacy opt-in matching after the user edits a manual skill and opens the library.
        *self.skill_index.lock().unwrap() = None;
        if let Some(rows) = list["skills"].as_array_mut() {
            if language.is_en() {
                for row in rows.iter_mut().filter(|r| r["source"] == "builtin") {
                    if let Ok(s) = serde_json::from_value::<skills::Skill>(row.clone()) {
                        let s = s.display(language);
                        row["title"] = s.title.into();
                        row["description"] = s.description.into()
                    }
                }
            }
        }
        Ok(list)
    }
}

/// Preserve existing bounded, literal path batches for a behavior-only skill.
pub(crate) fn named_reads(
    plan: &crate::ToolPlan,
    skill: Option<&skills::Skill>,
    text: &str,
) -> Vec<crate::ToolCall> {
    if skill.is_none_or(|s| s.is_unrestricted()) {
        plan.named_read_calls(text)
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod native_batch_tests {
    use super::*;
    #[test]
    fn unrestricted_skill_preserves_named_batch_without_expanding_permissions() {
        let paths = (0..6)
            .map(|i| format!(r"C:\fixture\file{i}.txt"))
            .collect::<Vec<_>>();
        let request = format!("Read files {}", paths.join(" "));
        let plan = crate::ToolPlan::for_request(&request);
        let mut behavior = skills::Skill::default();
        behavior.unrestricted = true;
        let denied = skills::Skill::default();
        let calls = named_reads(&plan, Some(&behavior), &request);
        assert_eq!(calls.len(), plan.named_read_calls(&request).len());
        assert_eq!(calls.len(), 6);
        for (c, path) in calls.iter().zip(paths) {
            assert_eq!(c.function.name, "read_text_file");
            assert_eq!(
                serde_json::from_str::<Value>(&c.function.arguments).unwrap()["path"],
                path
            );
        }
        assert!(named_reads(&plan, Some(&denied), &request).is_empty());
        assert!(named_reads(&plan, Some(&behavior), "Read files except one").is_empty());
        let denied_plan = crate::ToolPlan::empty();
        assert!(named_reads(&denied_plan, Some(&behavior), &request).is_empty());
    }
}

mod commands;
pub(crate) mod resources;
