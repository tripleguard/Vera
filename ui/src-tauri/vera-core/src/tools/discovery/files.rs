use super::{
    checked_roots, configured_roots, ignored_name, in_root, normalize, open_path, rank,
    transliterate, visit, Budget, ToolResult, MAX_HITS, MAX_ROOTS,
};
use rusqlite::{params, Connection, OpenFlags};
use serde_json::Value;
use std::{
    env,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const SCAN_ENTRIES: usize = 24_000;

struct Hit {
    path: PathBuf,
    rank: u8,
}

pub(super) fn search(
    profile: &Path,
    config: &Value,
    workspace: Option<&Path>,
    query: &str,
    folder: bool,
    budget: &Budget,
) -> ToolResult {
    let roots = match workspace {
        Some(path) => vec![path.to_path_buf()],
        None => configured_roots(config, "file_roots").unwrap_or_else(default_roots),
    };
    let roots = checked_roots(roots);
    if roots.is_empty() {
        return ToolResult::needs_input(
            "no_search_root",
            "Выберите доступную локальную папку для поиска.".into(),
        );
    }

    let wanted = normalize(query);
    let latin = transliterate(&wanted);
    let mut hits = Vec::new();
    for path in indexed_paths(
        &profile.join("file_index.db"),
        &wanted,
        &latin,
        folder,
        budget,
    ) {
        if budget.elapsed() {
            break;
        }
        if !allowed_path(&path, &roots) {
            continue;
        }
        if open_path(&path)
            .and_then(|file| file.metadata().ok())
            .is_some_and(|meta| {
                if folder {
                    meta.is_dir()
                } else {
                    meta.is_file()
                }
            })
        {
            add(&mut hits, &path, &wanted, &latin, folder);
        }
    }
    let complete = visit(&roots, budget, SCAN_ENTRIES, |path, metadata| {
        if (folder && metadata.is_dir()) || (!folder && metadata.is_file()) {
            add(&mut hits, path, &wanted, &latin, folder);
        }
    });
    hits.retain(|hit| {
        // Inspect the opened object again. Index rows and directory walk entries can go stale.
        open_path(&hit.path)
            .and_then(|file| file.metadata().ok())
            .is_some_and(|meta| {
                if folder {
                    meta.is_dir()
                } else {
                    meta.is_file()
                }
            })
    });
    let kind = if folder { "Папка" } else { "Файл" };
    match hits.as_slice() {
        [] if complete => ToolResult::error(
            "not_found",
            format!("{kind} «{query}» не найден в выбранных папках."),
        ),
        [] => ToolResult::partial(
            "search_limit",
            format!(
                "В просмотренной части папок совпадений для «{query}» нет. Уточните папку или имя."
            ),
        ),
        [best, next, ..] if best.rank == next.rank => {
            let candidates = hits
                .iter()
                .take_while(|hit| hit.rank == best.rank)
                .map(|hit| hit.path.display().to_string())
                .collect::<Vec<_>>()
                .join("\n");
            ToolResult::needs_input(
                "ambiguous_resource",
                format!("Для «{query}» есть несколько совпадений. Уточните путь.\n{candidates}"),
            )
        }
        [best, ..] if !complete => ToolResult::partial(
            "search_limit",
            format!(
                "Найдено в просмотренной части папок: {}",
                best.path.display()
            ),
        ),
        [best, ..] => ToolResult::resource(
            format!("Найдено по имени «{query}»: {}", best.path.display()),
            best.path.display().to_string(),
        ),
    }
}

fn add(hits: &mut Vec<Hit>, path: &Path, query: &str, variants: &str, folder: bool) {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return;
    };
    let stem = if folder {
        name
    } else {
        path.file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or(name)
    };
    let score = rank(query, variants, &normalize(name), &normalize(stem));
    if score == 0
        || path.as_os_str().len() > 1024
        || hits
            .last()
            .is_some_and(|hit| hits.len() == MAX_HITS && score < hit.rank)
        || hits.iter().any(|hit| {
            hit.path
                .to_str()
                .zip(path.to_str())
                .is_some_and(|(left, right)| super::local_path::same_path(left, right))
        })
    {
        return;
    }
    hits.push(Hit {
        path: path.into(),
        rank: score,
    });
    hits.sort_unstable_by(|a, b| b.rank.cmp(&a.rank).then_with(|| a.path.cmp(&b.path)));
    hits.truncate(MAX_HITS);
}

fn allowed_path(path: &Path, roots: &[PathBuf]) -> bool {
    roots.iter().any(|root| {
        in_root(path, root)
            && path
                .components()
                .skip(root.components().count())
                .all(|part| {
                    part.as_os_str()
                        .to_str()
                        .is_some_and(|part| !ignored_name(part))
                })
    })
}

fn indexed_paths(
    database: &Path,
    query: &str,
    latin: &str,
    folder: bool,
    budget: &Budget,
) -> Vec<PathBuf> {
    if query.is_empty() || !database.is_file() {
        return Vec::new();
    }
    let Ok(mut db) = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY) else {
        return Vec::new();
    };
    let _ = db.busy_timeout(Duration::from_millis(100));
    let deadline = budget.end.min(Instant::now() + Duration::from_millis(180));
    let stop = budget.stop.clone();
    if db
        .progress_handler(
            2000,
            Some(move || {
                Instant::now() >= deadline || stop.load(std::sync::atomic::Ordering::Relaxed)
            }),
        )
        .is_err()
    {
        return Vec::new();
    }
    let mut found = Vec::new();
    for term in [query, latin] {
        if term.is_empty() || Instant::now() >= deadline {
            break;
        }
        let upper = format!("{term}\u{ffff}");
        let Ok(mut statement) = db.prepare_cached(
            "SELECT path FROM paths WHERE is_dir=?1 AND name_norm>=?2 AND name_norm<?3
             UNION SELECT path FROM paths WHERE is_dir=?1 AND stem_norm>=?2 AND stem_norm<?3 LIMIT 80"
        ) else { break };
        let Ok(rows) =
            statement.query_map(params![folder, term, upper], |row| row.get::<_, String>(0))
        else {
            break;
        };
        for path in rows.map_while(Result::ok) {
            if path.len() <= 1024 {
                found.push(path.into());
            }
        }
        if term == latin {
            break;
        }
    }
    found
}

fn default_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = env::var_os("USERPROFILE").map(PathBuf::from) {
        roots.extend(["Desktop", "Documents", "Downloads", "OneDrive"].map(|name| home.join(name)));
        roots.push(home);
    }
    if let Ok(cwd) = env::current_dir() {
        roots.insert(0, cwd);
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::{
            Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives},
            System::WindowsProgramming::DRIVE_FIXED,
        };
        let system = env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        let mask = unsafe { GetLogicalDrives() };
        for index in 0..26 {
            let letter = b'A' + index;
            if mask & (1 << index) == 0
                || system
                    .as_bytes()
                    .first()
                    .is_some_and(|system| system.eq_ignore_ascii_case(&letter))
            {
                continue;
            }
            let root = [letter as u16, b':' as u16, b'\\' as u16, 0];
            if unsafe { GetDriveTypeW(root.as_ptr()) } == DRIVE_FIXED {
                roots.push(PathBuf::from(format!("{}:\\", char::from(letter))));
            }
        }
    }
    roots.truncate(MAX_ROOTS);
    roots
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::{
        fs,
        sync::{atomic::AtomicBool, Arc},
    };

    #[test]
    fn ambiguous_scopes_and_stale_index_rows_are_resolved_without_guessing() {
        let profile = tempfile::tempdir().unwrap();
        let root = profile.path().join("workspace");
        let first = root.join("первый");
        let second = root.join("второй");
        fs::create_dir_all(&first).unwrap();
        fs::create_dir_all(&second).unwrap();
        let missing = root.join("deleted").join("Отчёт.txt");
        let db_path = profile.path().join("file_index.db");
        let db = Connection::open(db_path).unwrap();
        db.execute_batch(
            "CREATE TABLE paths(path TEXT, name_norm TEXT, stem_norm TEXT, is_dir INTEGER)",
        )
        .unwrap();
        db.execute(
            "INSERT INTO paths VALUES (?, 'отчет.txt', 'отчет', 0)",
            [missing.to_str().unwrap()],
        )
        .unwrap();
        let budget = || Budget::new(Arc::new(AtomicBool::new(false)));
        let search = |query| {
            search(
                profile.path(),
                &Value::Null,
                Some(&root),
                query,
                false,
                &budget(),
            )
        };
        assert_eq!(search("отчёт.txt").error_code, Some("not_found"));
        let file = first.join("Отчёт.txt");
        fs::write(&file, "fixture").unwrap();
        fs::write(profile.path().join("Отчёт.txt"), "outside workspace").unwrap();
        assert!(search("otchet").message.contains(file.to_str().unwrap()));
        fs::write(second.join("Отчёт.txt"), "duplicate").unwrap();
        let ambiguous = search("отчет.txt");
        assert_eq!(ambiguous.outcome, "needs_input");
        assert_eq!(ambiguous.message.matches("Отчёт.txt").count(), 2);
    }
}
