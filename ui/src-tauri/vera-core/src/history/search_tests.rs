use super::*;
use std::time::Instant;

fn seed(n: usize) -> (tempfile::TempDir, History) {
    let dir = tempfile::tempdir().unwrap();
    let mut h = History::open(Profile::open(&dir.path().join("data")).unwrap(), None).unwrap();
    let tx = h.db.transaction().unwrap();
    {
        let mut insert = tx.prepare("INSERT INTO sessions(id,title,preview,created_at,updated_at,archived,pinned) VALUES(?,?,?,0,?,?,?)").unwrap();
        for i in 1..=n {
            let title = match i {
                1 => "РЕДКОСТЬ 59023 %_ '🙂'".to_owned(),
                2 => "Vera Настройка".to_owned(),
                _ if i % 4 == 0 => "проект программирование".to_owned(),
                _ if i % 4 == 1 => "Settings".to_owned(),
                _ if i % 4 == 2 => "A".to_owned(),
                _ => format!("Настройки проекта {} {i}", "длинный заголовок ".repeat(6)),
            };
            insert
                .execute(params![
                    i.to_string(),
                    title,
                    if i == 3 {
                        "Only-preview"
                    } else {
                        "Обсуждение"
                    },
                    (i / 2) as i64,
                    i % 10 == 0,
                    i % 73 == 0
                ])
                .unwrap();
        }
    }
    tx.commit().unwrap();
    (dir, h)
}

fn list(h: &mut History, q: &str, archived: bool) -> Value {
    h.session_action(
        SessionAction::List {
            cursor: None,
            archived,
            query: q.into(),
        },
        |_| None,
    )
    .unwrap()
}

#[test]
fn session_search_contract() {
    let (_dir, mut h) = seed(1000);
    for archived in [false, true] {
        let data = list(&mut h, "  ", archived);
        let rows = data["sessions"].as_array().unwrap();
        assert_eq!(rows.len(), if archived { 100 } else { 200 });
        assert!(rows.iter().all(|r| r["archived"] == archived));
        assert_eq!(rows[0]["pinned"], true);
    }
    for (q, id) in [
        ("59023", "1"),
        ("%", "1"),
        ("_", "1"),
        ("'🙂'", "1"),
        ("ONLY-preview", "3"),
    ] {
        let data = list(&mut h, q, false);
        let rows = data["sessions"].as_array().unwrap();
        assert_eq!(rows.len(), 1, "{q}");
        assert_eq!(rows[0]["id"], id);
    }
}

#[test]
fn unicode_case_contract() {
    let (_dir, mut h) = seed(1000);
    for (q, id) in [
        ("редкость", "1"),
        ("РЕ", "1"),
        ("🙂", "1"),
        ("%_", "1"),
        ("Vera настройка", "2"),
    ] {
        assert_eq!(list(&mut h, q, false)["sessions"][0]["id"], id, "{q}");
    }
}

#[test]
#[ignore = "manual timing on isolated histories"]
fn search_latency() {
    let probe = Connection::open_in_memory().unwrap();
    println!(
        "TRIGRAM {:?}",
        probe.execute_batch("CREATE VIRTUAL TABLE probe USING fts5(title, tokenize='trigram')")
    );
    let mut datasets = Vec::new();
    for n in [1000, 10000] {
        let (_dir, mut h) = seed(n);
        h.db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
            .unwrap();
        let db_path = _dir.path().join("data/vera.db");
        let bytes = || std::fs::metadata(&db_path).unwrap().len();
        let before = bytes();
        // This probe runs alone in a separate test process. SQLite tracks its own allocator.
        let memory = unsafe {
            rusqlite::ffi::sqlite3_memory_highwater(1);
            rusqlite::ffi::sqlite3_memory_used()
        };
        let start = Instant::now();
        assert_eq!(list(&mut h, "редкость", false)["sessions"][0]["id"], "1");
        let elapsed = start.elapsed();
        let peak = unsafe { rusqlite::ffi::sqlite3_memory_highwater(0) };
        let wal = std::fs::metadata(db_path.with_extension("db-wal"))
            .unwrap()
            .len();
        h.db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
            .unwrap();
        println!("MIGRATE {n} {elapsed:?} db {before} -> {} wal {wal} sqlite {memory} peak {peak} retained {}",bytes(),unsafe {rusqlite::ffi::sqlite3_memory_used()});
        datasets.push((_dir, h, n));
    }
    let mut totals = [Vec::new(), Vec::new()];
    for q in [
        "",
        "проект",
        "редкость",
        "прог",
        "грамм",
        "settings",
        "Vera настройка",
        "НАСТРОЙКИ",
        "нет-совпадений",
        "я",
        "РЕ",
        "%",
        "_",
        "59023",
        "программирX",
        "п",
    ] {
        let samples: Vec<_> = datasets
            .iter_mut()
            .map(|(_, h, _)| list(h, q, false))
            .collect();
        let mut times = [Vec::new(), Vec::new()];
        const SAMPLES: usize = 600;
        for pass in 0..SAMPLES {
            for j in 0..2 {
                let i = (pass + j) % 2;
                let start = Instant::now();
                let result = list(&mut datasets[i].1, q, false);
                times[i].push(start.elapsed().as_micros());
                assert_eq!(samples[i], result);
            }
        }
        for i in 0..2 {
            times[i].sort_unstable();
            totals[i].extend_from_slice(&times[i]);
            println!(
                "BENCH {} {q:?} {} {} {} {}",
                datasets[i].2,
                samples[i]["sessions"].as_array().unwrap().len(),
                samples[i].to_string().len(),
                times[i][SAMPLES / 2 - 1],
                times[i][SAMPLES * 95 / 100 - 1]
            );
        }
    }
    for i in 0..2 {
        totals[i].sort_unstable();
        println!(
            "TOTAL {} {}",
            datasets[i].2,
            totals[i][totals[i].len() * 95 / 100 - 1]
        );
    }
}

#[test]
fn migration_reopen_and_rebuild() {
    let (dir, mut h) = seed(1000);
    let all = |h: &History| {
        h.db.prepare("SELECT id,title,preview,updated_at,archived,pinned FROM sessions ORDER BY id")
            .unwrap()
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, f64>(3)?,
                    r.get::<_, bool>(4)?,
                    r.get::<_, bool>(5)?,
                ))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    };
    let before = all(&h);
    assert_eq!(list(&mut h, "РЕДКОСТЬ", false)["sessions"][0]["id"], "1");
    assert_eq!(before, all(&h));
    drop(h);
    let mut h = History::open(Profile::open(&dir.path().join("data")).unwrap(), None).unwrap();
    assert_eq!(list(&mut h, "редкость", false)["sessions"][0]["id"], "1");
    h.db.execute(
        "UPDATE sessions SET title=?1, preview='ЁЖ',archived=1 WHERE id='1'",
        ["A|B \"x\""],
    )
    .unwrap();
    for q in ["|", "A|", "|B", "\"x\"", "ёж", "Ё"] {
        assert_eq!(list(&mut h, q, true)["sessions"][0]["id"], "1", "{q}");
    }
    assert!(list(&mut h, "редкость", true)["sessions"]
        .as_array()
        .unwrap()
        .is_empty());
    h.db.execute_batch("DROP TABLE vera_session_fts").unwrap();
    assert_eq!(list(&mut h, "ёж", true)["sessions"][0]["id"], "1");
    h.db.execute("DELETE FROM sessions WHERE id='1'", [])
        .unwrap();
    assert!(list(&mut h, "ёж", true)["sessions"]
        .as_array()
        .unwrap()
        .is_empty());
    h.db.execute(
        "INSERT INTO sessions(id,title,created_at,updated_at) VALUES('1','Возврат',0,0)",
        [],
    )
    .unwrap();
    assert_eq!(list(&mut h, "ВОЗВРАТ", false)["sessions"][0]["id"], "1");
}

#[test]
fn failed_index_build_rolls_back_without_replacing_history() {
    let (_dir, mut h) = seed(1000);
    h.db.execute("UPDATE sessions SET title=x'ff' WHERE id='999'", [])
        .unwrap();
    let result = h.session_action(
        SessionAction::List {
            cursor: None,
            archived: false,
            query: "редкость".into(),
        },
        |_| None,
    );
    assert!(result.is_err());
    let counts:(i64,i64,i64)=h.db.query_row("SELECT (SELECT count(*) FROM sessions),
        (SELECT count(*) FROM sqlite_schema WHERE name LIKE 'vera_search_%' OR name LIKE 'vera_session_fts%'),
        (SELECT count(*) FROM sessions WHERE title=x'ff')",[],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).unwrap();
    assert_eq!(counts, (1000, 0, 1));
    h.db.execute("UPDATE sessions SET title='Исправлено' WHERE id='999'", [])
        .unwrap();
    assert_eq!(list(&mut h, "редкость", false)["sessions"][0]["id"], "1");
    assert_eq!(
        list(&mut h, "исправлено", false)["sessions"][0]["id"],
        "999"
    );
}

#[test]
fn cursor_covers_ties_pins_and_archive() {
    let (_dir, mut h) = seed(1000);
    h.db.execute_batch(
        "UPDATE sessions SET title='Общая тема', updated_at=100.123456789123 WHERE id!='1'",
    )
    .unwrap();
    for archived in [true, false] {
        for query in ["", "общая"] {
            let mut cursor = None;
            let mut ids = std::collections::HashSet::new();
            let mut regular = false;
            loop {
                let page = h
                    .session_action(
                        SessionAction::List {
                            archived,
                            query: query.into(),
                            cursor,
                        },
                        |_| None,
                    )
                    .unwrap();
                let rows = page["sessions"].as_array().unwrap();
                assert!(rows.len() <= 200);
                for row in rows {
                    assert_eq!(row["archived"], archived);
                    assert!(ids.insert(row["id"].as_str().unwrap().to_owned()));
                    if row["pinned"] == true {
                        assert!(!regular);
                    } else {
                        regular = true;
                    }
                }
                cursor = serde_json::from_value(page["next_cursor"].clone()).unwrap();
                if cursor.is_none() {
                    break;
                }
            }
            assert_eq!(
                ids.len(),
                if archived {
                    100
                } else if query.is_empty() {
                    900
                } else {
                    899
                }
            );
        }
    }
}
