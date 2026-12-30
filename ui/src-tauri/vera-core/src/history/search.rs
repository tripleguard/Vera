use super::*;

// Only derived tables are replaced. Older Vera builds can still write sessions:
// the persistent triggers use standard SQLite statements, no connection-local functions.
const BUILD: &str = "
DROP TRIGGER IF EXISTS vera_search_add;
DROP TRIGGER IF EXISTS vera_search_edit;
DROP TRIGGER IF EXISTS vera_search_remove;
DROP TABLE IF EXISTS vera_session_fts;
DROP TABLE IF EXISTS vera_search_docs;
CREATE VIRTUAL TABLE vera_session_fts USING fts5(title, preview, short_title, short_preview,
    tokenize='trigram case_sensitive 1', content='', contentless_delete=1);
CREATE TABLE vera_search_docs(doc INTEGER PRIMARY KEY, sid TEXT UNIQUE NOT NULL, dirty INTEGER NOT NULL DEFAULT 1);
CREATE INDEX vera_search_pending ON vera_search_docs(dirty) WHERE dirty=1;
CREATE TRIGGER vera_search_add AFTER INSERT ON sessions BEGIN
    INSERT INTO vera_search_docs(sid) VALUES(new.id) ON CONFLICT(sid) DO UPDATE SET dirty=1;
END;
CREATE TRIGGER vera_search_edit AFTER UPDATE OF title,preview,id ON sessions
WHEN old.title IS NOT new.title OR old.preview IS NOT new.preview OR old.id IS NOT new.id BEGIN
    UPDATE vera_search_docs SET dirty=1 WHERE sid=old.id;
    INSERT INTO vera_search_docs(sid) VALUES(new.id) ON CONFLICT(sid) DO UPDATE SET dirty=1;
END;
CREATE TRIGGER vera_search_remove AFTER DELETE ON sessions BEGIN
    UPDATE vera_search_docs SET dirty=1 WHERE sid=old.id;
END;
INSERT INTO vera_search_docs(sid) SELECT id FROM sessions;";

// Delimiters turn one character into |x| and two into x|y. Verify the
// original strings below, including literal delimiters and longer queries.
fn pad(text: &str) -> String {
    let mut result = String::with_capacity(2 * text.len() + 1);
    result.push('|');
    for c in text.chars() {
        result.push(c);
        result.push('|');
    }
    result
}

fn sync(db: &Connection) -> rusqlite::Result<()> {
    let ready:bool = db.prepare_cached("SELECT count(*)=6 FROM sqlite_schema WHERE name IN
        ('vera_session_fts','vera_search_docs','vera_search_pending','vera_search_add','vera_search_edit','vera_search_remove')")?.query_row([],|r|r.get(0))?;
    if !ready {
        db.execute_batch(BUILD)?;
    }
    let mut pending = db.prepare_cached("SELECT doc,s.title,s.preview FROM vera_search_docs d LEFT JOIN sessions s ON s.id=d.sid WHERE dirty=1 AND doc>? ORDER BY doc LIMIT 64")?;
    let mut cursor = 0;
    loop {
        let batch = pending
            .query_map([cursor], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        if batch.is_empty() {
            break;
        }
        let mut remove = db.prepare_cached("DELETE FROM vera_session_fts WHERE rowid=?")?;
        let mut add =
            db.prepare_cached("INSERT INTO vera_session_fts(rowid,title,preview,short_title,short_preview) VALUES(?,?,?,?,?)")?;
        let mut done = db.prepare_cached("UPDATE vera_search_docs SET dirty=0 WHERE doc=?")?;
        for (doc, title, preview) in batch {
            cursor = doc;
            if ready {
                remove.execute([doc])?;
            }
            if let (Some(t), Some(p)) = (title, preview) {
                let t = t.to_lowercase();
                let p = p.to_lowercase();
                add.execute(params![doc, t, p, pad(&t), pad(&p)])?;
                done.execute([doc])?;
            } else {
                db.execute("DELETE FROM vera_search_docs WHERE doc=?", [doc])?;
            }
        }
    }
    if !ready {
        db.execute_batch("INSERT INTO vera_session_fts(vera_session_fts) VALUES('optimize')")?;
    }
    Ok(())
}

impl History {
    pub(super) fn list_sessions(
        connection: &mut Connection,
        archived: bool,
        query: &str,
        cursor: Option<(bool, f64, String)>,
        active: &impl Fn(&str) -> Option<String>,
    ) -> rusqlite::Result<Value> {
        let db = connection.transaction()?;
        let text = query.to_lowercase();
        let mut items = Vec::new();
        // Use the exact decimal round trip from Rust, independent of JSON number parsing.
        let (pin, stamp, id) = cursor.unwrap_or((true, f64::INFINITY, String::new()));
        if text.is_empty() {
            let mut list=db.prepare_cached("SELECT * FROM sessions WHERE archived=? AND (pinned,updated_at,id)<(?,?,?) ORDER BY pinned DESC,updated_at DESC,id DESC LIMIT 201")?;
            for row in list.query_map(params![archived, pin, stamp, id], |r| session(r, active))? {
                items.push(row?);
            }
        } else {
            sync(&db)?;
            // Probe at most one page plus one match before choosing the ordering plan.
            let mut chars = text.chars();
            let a = chars.next().unwrap();
            let (columns, term) = match (chars.next(), chars.next()) {
                (None, _) => ("short_title short_preview", format!("|{a}|")),
                (Some(b), None) => ("short_title short_preview", format!("{a}|{b}")),
                (Some(_), Some(_)) => ("title preview", text.chars().take(3).collect()),
            };
            let probe = |fields: &str, value: &str| -> rusqlite::Result<(String, bool)> {
                let phrase = format!(r#"{{{fields}}} : "{}""#, value.replace('"', r#""""#));
                let common = db
                    .prepare_cached(
                        "SELECT EXISTS(SELECT 1 FROM vera_session_fts(?) LIMIT 1 OFFSET 200)",
                    )?
                    .query_row([&phrase], |r| r.get(0))?;
                Ok((phrase, common))
            };
            let (mut phrase, mut common) = probe(columns, &term)?;
            // A common prefix alone does not justify scanning the whole category.
            if common && text.chars().nth(3).is_some() {
                let prefix: String = text.chars().take(128).collect();
                (phrase, common) = probe("title preview", &prefix)?;
            }
            let (sql, args): (&str, &[&dyn rusqlite::ToSql]) = if common {
                ("SELECT * FROM sessions WHERE archived=? AND (pinned,updated_at,id)<(?,?,?) ORDER BY pinned DESC, updated_at DESC, id DESC",params![archived,pin,stamp,id])
            } else {
                (
                    "SELECT s.* FROM vera_session_fts(?1) f
                CROSS JOIN vera_search_docs d ON d.doc=f.rowid
                CROSS JOIN sessions s ON s.id=d.sid WHERE s.archived=?2 AND (s.pinned,s.updated_at,s.id)<(?3,?4,?5)
                ORDER BY s.pinned DESC,s.updated_at DESC,s.id DESC",
                    params![phrase, archived,pin,stamp,id],
                )
            };
            let mut list = db.prepare_cached(sql)?;
            let mut rows = list.query(args)?;
            while let Some(row) = rows.next()? {
                if row
                    .get_ref("title")?
                    .as_str()?
                    .to_lowercase()
                    .contains(&text)
                    || row
                        .get_ref("preview")?
                        .as_str()?
                        .to_lowercase()
                        .contains(&text)
                {
                    items.push(session(row, active)?);
                    if items.len() == 201 {
                        break;
                    }
                }
            }
        }
        db.commit()?;
        let mut response = serde_json::Map::new();
        if items.len() > 200 {
            items.pop();
            let last = &items[199];
            response.insert(
                "next_cursor".into(),
                json!([
                    last["pinned"],
                    last["updated_at"].as_f64().unwrap().to_string(),
                    last["id"]
                ]),
            );
        }
        response.insert("sessions".into(), Value::Array(items));
        Ok(Value::Object(response))
    }
}
