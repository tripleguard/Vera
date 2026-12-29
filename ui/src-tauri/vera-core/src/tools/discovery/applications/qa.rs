//! Windows-only application resolver tests. All executable files are inert
//! synthetic bytes. The OS is never asked to launch them.
use super::*;
use serde_json::json;
use std::{os::windows::ffi::OsStrExt, sync::atomic::AtomicBool};
use windows::{
    core::{Interface, PCWSTR},
    Win32::{
        System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER},
        UI::Shell::{IShellLinkW, ShellLink},
    },
};

fn budget() -> Budget {
    Budget::new(Arc::new(AtomicBool::new(false)))
}
fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn make_link(path: &Path, exe: &Path, args: &str) {
    let _apartment = windows_sources::Apartment::enter().unwrap();
    let target = wide(exe);
    let workdir = wide(exe.parent().unwrap());
    let filename = wide(path);
    let args: Vec<_> = args.encode_utf16().chain([0]).collect();
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
        link.SetPath(PCWSTR(target.as_ptr())).unwrap();
        link.SetArguments(PCWSTR(args.as_ptr())).unwrap();
        link.SetWorkingDirectory(PCWSTR(workdir.as_ptr())).unwrap();
        let file: IPersistFile = link.cast().unwrap();
        file.Save(PCWSTR(filename.as_ptr()), true).unwrap();
    }
}

fn wait_changed(snapshot: &Catalog) {
    let start = Instant::now();
    while snapshot.fresh() && start.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!snapshot.fresh(), "native directory notification failed");
}

#[test]
fn scoped_catalog_reuses_snapshot_and_refreshes_new_changed_removed_shortcuts() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("menu");
    let a = root.join("first");
    let b = root.join("second");
    fs::create_dir_all(&a).unwrap();
    fs::create_dir_all(&b).unwrap();
    let exe = d.path().join("fixture.exe");
    fs::write(&exe, b"inert fixture, not a program").unwrap();
    let config = json!({"discovery":{"app_roots":[root]}});
    let scope = scope(d.path(), &config, false);
    let q = "Маяк Редактор";
    let p1 = a.join(format!("{q}.lnk"));
    let p2 = b.join(format!("{q}.lnk"));
    make_link(&p1, &exe, "--profile=A");
    fs::copy(&p1, &p2).unwrap();

    let snap1 = catalog(&scope, &budget(), true).unwrap();
    assert!(snap1.launch_complete && snap1.watches.complete());
    let target = unique_target(&snap1, &scope, q, &budget()).unwrap();
    assert_eq!(target.executable_path(), exe.to_str());
    assert!(matches!(target, LaunchTarget::Shortcut { .. }));
    // Copy of a .lnk with identical bytes and known absolute workdir is not a
    // reason to prompt. Reading the catalogue again reuses its RAM snapshot.
    assert!(Arc::ptr_eq(
        &snap1,
        &catalog(&scope, &budget(), true).unwrap()
    ));
    assert_eq!(
        search(d.path(), &config, q, &budget()).reference.as_deref(),
        exe.to_str()
    );
    assert_eq!(
        resolve_launch(d.path(), &config, "Маяк", &budget(), false)
            .unwrap_err()
            .error_code,
        Some("not_found")
    );

    // Different arguments to the same executable must never be collapsed.
    make_link(&p2, &exe, "--profile=B");
    wait_changed(&snap1);
    let snap2 = catalog(&scope, &budget(), true).unwrap();
    assert!(!Arc::ptr_eq(&snap1, &snap2));
    assert_eq!(
        unique_target(&snap2, &scope, q, &budget())
            .unwrap_err()
            .error_code,
        Some("ambiguous_resource")
    );
    fs::remove_file(&p2).unwrap();
    wait_changed(&snap2);
    let snap3 = catalog(&scope, &budget(), true).unwrap();
    assert!(unique_target(&snap3, &scope, q, &budget()).is_ok());

    // A cached shortcut to a removed executable is not a launch target.
    fs::remove_file(&exe).unwrap();
    assert_eq!(
        unique_target(&snap3, &scope, q, &budget())
            .unwrap_err()
            .error_code,
        Some("not_found")
    );
}

#[test]
fn legacy_cache_and_nonlaunchable_metadata_are_not_trusted() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("menu");
    fs::create_dir(&root).unwrap();
    let exe = d.path().join("fixture.exe");
    fs::write(&exe, b"inert").unwrap();
    let old = d.path().join("app_index.json");
    let legacy = json!([{"display_name":"False app","exe_path":exe,"source":"app_paths"}]);
    let bytes = legacy.to_string();
    fs::write(&old, &bytes).unwrap();
    let config = json!({"discovery":{"app_roots":[root]},
        "commands":{"alias":{"open":[exe]},"arg alias":{"open":[exe,"--different"]}}});
    assert_eq!(
        resolve_launch(d.path(), &config, "False app", &budget(), false)
            .unwrap_err()
            .error_code,
        Some("not_found")
    );
    assert_eq!(fs::read_to_string(&old).unwrap(), bytes);
    assert!(matches!(
        resolve_launch(d.path(), &config, "alias", &budget(), false).unwrap(),
        LaunchTarget::Executable(_)
    ));
    assert_eq!(
        resolve_launch(d.path(), &config, "arg alias", &budget(), false)
            .unwrap_err()
            .error_code,
        Some("app_launch_requires_exact")
    );
    let installed = AppEntry::new("False app", Locator::Installed);
    assert!(!installed.launchable() && installed.resolve().is_empty());
}

#[test]
fn steam_shortcuts_allow_only_numeric_game_ids_and_revalidate() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("menu");
    fs::create_dir(&root).unwrap();
    let p = root.join("Dota 2.url");
    fs::write(&p, b"[InternetShortcut]\r\nURL=steam://rungameid/570\r\n").unwrap();
    fs::write(
        root.join("Unsafe.url"),
        b"[InternetShortcut]\r\nURL=https://example.test/",
    )
    .unwrap();
    let config = json!({"discovery":{"app_roots":[root]}});
    let target = resolve_launch(d.path(), &config, "Dota 2", &budget(), false).unwrap();
    assert!(matches!(target,LaunchTarget::Steam{ref url,..} if url=="steam://rungameid/570"));
    assert_eq!(
        resolve_launch(d.path(), &config, "Unsafe", &budget(), false)
            .unwrap_err()
            .error_code,
        Some("not_found")
    );
    fs::write(
        &p,
        b"[InternetShortcut]\r\nURL=steam://rungameid/570?args\r\n",
    )
    .unwrap();
    // Revalidate the changed target without ever calling ShellExecute.
    assert!(steam_shortcut(&p).is_none());
}

#[test]
fn cancelled_or_incomplete_index_cannot_launch_any_candidate() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("menu");
    fs::create_dir(&root).unwrap();
    let exe = d.path().join("fixture.exe");
    fs::write(&exe, b"inert").unwrap();
    make_link(&root.join("Candidate.lnk"), &exe, "");
    let config = json!({"discovery":{"app_roots":[root,d.path().join("missing")]}});
    assert_eq!(
        resolve_launch(d.path(), &config, "Candidate", &budget(), false)
            .unwrap_err()
            .error_code,
        Some("app_launch_requires_exact")
    );
    let cancelled = Budget::new(Arc::new(AtomicBool::new(true)));
    assert!(resolve_launch(d.path(), &config, "Candidate", &cancelled, false).is_err());
}

#[test]
#[ignore = "opt-in synthetic benchmark; no installed application is enumerated or launched"]
fn benchmark_app_index_before_after() {
    const N: usize = 256;
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("menu");
    fs::create_dir(&root).unwrap();
    let exe = d.path().join("fixture.exe");
    fs::write(&exe, b"inert").unwrap();
    for i in 0..N {
        make_link(
            &root.join(format!("Fixture-{i:03}.lnk")),
            &exe,
            &format!("--profile={i}"),
        )
    }
    let scope = Scope {
        roots: vec![Root {
            path: root.clone(),
            recursive: true,
        }],
        scoped: true,
    };
    let q = "Fixture-128";
    let baseline = || {
        let apartment = windows_sources::Apartment::enter().unwrap();
        let mut count = 0;
        let mut selected = false;
        visit(
            std::slice::from_ref(&root),
            &budget(),
            12_000,
            |path, meta| {
                if meta.is_file() && regular_file(path) && apartment.shortcut_target(path).is_some()
                {
                    count += 1;
                    if path.file_stem().and_then(|n| n.to_str()) == Some(q) {
                        selected = true
                    }
                }
            },
        );
        assert!(selected);
        assert_eq!(count, N);
    };
    let cold = || {
        let b = budget();
        let snapshot = collect(&scope, &b);
        assert!(snapshot.launch_complete);
        assert_eq!(snapshot.entries.len(), N);
        assert!(matches!(
            unique_target(&snapshot, &scope, q, &b).unwrap(),
            LaunchTarget::Shortcut { .. }
        ));
    };
    let warm = || {
        let b = budget();
        let snapshot = catalog(&scope, &b, true).unwrap();
        assert!(matches!(
            unique_target(&snapshot, &scope, q, &b).unwrap(),
            LaunchTarget::Shortcut { .. }
        ));
    };
    baseline();
    cold();
    warm();
    let mut before = Vec::new();
    let mut after = Vec::new();
    let mut cached = Vec::new();
    for i in 0..10 {
        let t = Instant::now();
        if i % 2 == 0 {
            baseline();
            before.push(t.elapsed())
        } else {
            cold();
            after.push(t.elapsed())
        }
        let t = Instant::now();
        if i % 2 == 0 {
            cold();
            after.push(t.elapsed())
        } else {
            baseline();
            before.push(t.elapsed())
        }
        for _ in 0..3 {
            let t = Instant::now();
            warm();
            cached.push(t.elapsed())
        }
    }
    fn stats(label: &str, data: &mut [Duration]) {
        data.sort_unstable();
        let ms = |p: usize| data[p].as_secs_f64() * 1000.0;
        println!(
            "{label}: n={} p50={:.3} ms p95={:.3} ms",
            data.len(),
            ms(data.len() / 2),
            ms((data.len() * 95).div_ceil(100) - 1)
        );
    }
    stats("old full COM scan (synthetic)", &mut before);
    stats("new cold filename index + verified winner", &mut after);
    stats("new warm RAM index + verified winner", &mut cached);
}

#[test]
fn launch_pin_prevents_rewrite_until_dispatch_finishes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("target.lnk");
    fs::write(&path, b"inert fixture").unwrap();
    let pin = super::super::local_path::pin_launch_file(path.to_str().unwrap()).unwrap();
    assert!(fs::OpenOptions::new().write(true).open(&path).is_err());
    assert!(fs::remove_file(&path).is_err());
    drop(pin);
    fs::write(&path, b"changed after pin").unwrap();
}

#[test]
fn no_directory_watch_never_reuses_a_launch_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let menu = dir.path().join("menu");
    fs::create_dir(&menu).unwrap();
    let scope = Scope {
        roots: vec![
            Root {
                path: menu,
                recursive: true,
            },
            Root {
                path: dir.path().join("missing"),
                recursive: true,
            },
        ],
        scoped: true,
    };
    let initial = catalog(&scope, &budget(), false).unwrap();
    assert!(!initial.watches.covers_launch());
    assert!(Arc::ptr_eq(
        &initial,
        &catalog(&scope, &budget(), false).unwrap()
    ));
    let rechecked = catalog(&scope, &budget(), true).unwrap();
    assert!(!Arc::ptr_eq(&initial, &rechecked));
    assert!(!rechecked.launch_complete);
}

#[test]
fn scheduled_steam_fixture_and_configured_roots_allow_mixed_slashes() {
    let dir = tempfile::tempdir().unwrap();
    // Exactly the mixed-separator Vera/data path created by RustChat::open.
    let profile = dir.path().join("Vera/data");
    let root = profile.join("fixture-apps");
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("Dota 2.url"),
        b"[InternetShortcut]\r\nURL=steam://rungameid/570\r\n",
    )
    .unwrap();
    for config in [
        json!({}),
        json!({"discovery":{"app_roots":[root.to_str().unwrap().replace('\\',"/")]}}),
    ] {
        let target = resolve_launch(&profile, &config, "Dota 2", &budget(), true).unwrap();
        assert!(matches!(target,LaunchTarget::Steam{ref url,..} if url=="steam://rungameid/570"));
    }
}
