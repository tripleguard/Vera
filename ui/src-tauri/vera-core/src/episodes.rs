use regex::Regex;
use rusqlite::{params, Connection, OpenFlags};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, LazyLock,
    },
};

pub(crate) fn requested(text: &str) -> bool {
    static ASK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)^(?:вера[, ]+)?(?:пожалуйста[, ]+)?(?:вспомни|найди|поищи|посмотри|напомни|помнишь|что |когда |как |како|мы |о ч[её]м ).{0,180}(?:в (?:(?:прошл|предыдущ|стар|друг|наш)\w* (?:чат|диалог|разговор|сесси|переписк)|истории (?:чат|переписк)|переписк|чатах)|(?:мы |я |ты )(?:обсуждал|говорил|договорил|решили)|(?:обсуждали|договорились) (?:вчера|ранее|раньше))").unwrap()
    });
    !text.contains(['«', '"', char::from(96)]) && ASK.is_match(text)
}

// External content stores only the inverted index. Create it on first explicit
// recall and keep it consistent with session deletion, including FK cascades.
pub(crate) fn search(
    profile: &Path,
    session: &str,
    query: &str,
    stop: Arc<AtomicBool>,
) -> rusqlite::Result<String> {
    let query = terms(query);
    if query.is_empty() {
        return Ok(String::new());
    }
    let mut db =
        Connection::open_with_flags(profile.join("vera.db"), OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    db.busy_timeout(std::time::Duration::from_millis(500))?;
    db.progress_handler(2000, Some(move || stop.load(Ordering::Relaxed)))?;
    let exists: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='episode_fts')",
        [],
        |row| row.get(0),
    )?;
    if !exists {
        let tx = db.transaction()?;
        tx.execute_batch("
        CREATE VIRTUAL TABLE episode_fts USING fts5(content,content='messages',content_rowid='id',detail=column);
        CREATE TRIGGER episode_insert AFTER INSERT ON messages BEGIN
          INSERT INTO episode_fts(rowid,content) VALUES(new.id,new.content);
        END;
        CREATE TRIGGER episode_delete AFTER DELETE ON messages BEGIN
          INSERT INTO episode_fts(episode_fts,rowid,content) VALUES('delete',old.id,old.content);
        END;
        CREATE TRIGGER episode_edit AFTER UPDATE OF content ON messages BEGIN
          INSERT INTO episode_fts(episode_fts,rowid,content) VALUES('delete',old.id,old.content);
          INSERT INTO episode_fts(rowid,content) VALUES(new.id,new.content);
        END;
        INSERT INTO episode_fts(episode_fts) VALUES('rebuild');")?;
        tx.commit()?;
    }
    let mut stmt = db.prepare(
        "SELECT substr(m.content,1,320) FROM episode_fts
        JOIN messages m ON m.id=episode_fts.rowid JOIN sessions s ON s.id=m.session_id
        WHERE episode_fts MATCH ?1 AND m.session_id<>?2 AND s.archived=0
        AND m.role IN ('user','assistant') AND m.kind='text'
        ORDER BY rank,m.id DESC LIMIT 3",
    )?;
    let rows = stmt.query_map(params![query, session], |r| r.get::<_, String>(0))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_honors_scope_edits_archiving_and_deletion() {
        assert!(requested("Найди в прошлых чатах наш проект"));
        assert!(terms("Найди в прошлых чатах про проект").contains("проек"));
        assert!(!requested("Что случилось вчера в Москве?"));
        assert!(!requested("Покажи пример поиска в прошлых чатах"));
        let dir = tempfile::tempdir().unwrap();
        let db = Connection::open(dir.path().join("vera.db")).unwrap();
        db.execute_batch("PRAGMA foreign_keys=ON;
          CREATE TABLE sessions(id TEXT PRIMARY KEY,archived INTEGER DEFAULT 0);
          CREATE TABLE messages(id INTEGER PRIMARY KEY,session_id TEXT REFERENCES sessions(id) ON DELETE CASCADE,content TEXT,role TEXT DEFAULT 'user',kind TEXT DEFAULT 'text');
          INSERT INTO sessions VALUES('here',0),('old',0),('archived',1);
          INSERT INTO messages(session_id,content) VALUES ('here','маяк тут'),('old','маяк один'),('archived','маяк архив');").unwrap();
        let find = || {
            search(
                dir.path(),
                "here",
                "напомни что обсуждали про маяк",
                Arc::new(AtomicBool::new(false)),
            )
            .unwrap()
        };
        assert_eq!(find(), "маяк один");
        db.execute_batch("UPDATE messages SET content='фара' WHERE session_id='old'")
            .unwrap();
        assert_eq!(find(), "");
        db.execute_batch("INSERT INTO messages(session_id,content) VALUES ('old','маяк два')")
            .unwrap();
        assert_eq!(find(), "маяк два");
        db.execute_batch("DELETE FROM sessions WHERE id='old'")
            .unwrap();
        assert_eq!(find(), "");
    }
}

fn terms(text: &str) -> String {
    let lower = text.to_lowercase();
    lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| {
            *w != "про"
                && w.chars().count() >= 3
                && ![
                    "вспомни",
                    "напомни",
                    "найди",
                    "поищи",
                    "раньше",
                    "прошл",
                    "чат",
                    "предыдущ",
                    "наш",
                    "стар",
                    "како",
                    "вчера",
                    "решили",
                    "истори",
                    "помнишь",
                    "обсужда",
                    "переписк",
                    "что",
                    "для",
                    "как",
                    "было",
                    "говорил",
                    "договорил",
                    "этот",
                ]
                .iter()
                .any(|s| w.starts_with(s))
        })
        .take(6)
        .map(|w| {
            let n = w.chars().count();
            let stem: String = w.chars().take(if n >= 6 { n - 1 } else { n }).collect();
            format!("\"{stem}\"*")
        })
        .collect::<Vec<_>>()
        .join(" OR ")
}
