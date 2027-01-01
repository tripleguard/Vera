use super::*;
use std::collections::BTreeMap;

fn pkg(name: &str, body: &str, extra: &str) -> Package {
    Package{source:Source{kind:"local".into(),..Default::default()},files:BTreeMap::from([("SKILL.md".into(),format!("---\r\nname: {name}\r\ndescription: >\r\n  Build clear\r\n  reports.\r\n{extra}---\r\n\r\n# Pilot\r\n{body}\r\n").into_bytes())]),..Default::default()}
}
fn profile() -> (tempfile::TempDir, PathBuf) {
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("data");
    fs::create_dir(&p).unwrap();
    (t, p)
}
fn commit(m: &Manager, p: &Path, op: &str, id: Option<&str>, pkg: Option<Package>) -> Value {
    let v = m.preview(p, op, id, pkg).unwrap();
    m.commit(p, v["previewToken"].as_str().unwrap()).unwrap()
}
#[test]
fn yaml_metadata_and_permission_policy() {
    let p = pkg(
        "pilot",
        "raw",
        r#"license: MIT
argument-hint: "[lite|full|ultra|off]"
compatibility: |-
  Local tools only
  Native
metadata:
  vera.activation: auto
  vera.scope: task
"#,
    );
    let skill = validate_package(&p).unwrap().0.skill;
    assert_eq!(skill.description, "Build clear reports.");
    assert_eq!(skill.compatibility, "Local tools only\nNative");
    assert_eq!(skill.license, "MIT");
    assert_eq!(skill.scope, "task");
    assert_eq!(skill.activation, "manual");
    assert!(skill.is_unrestricted());
    assert!(skill.mode_supported("ultra"));
    assert!(!skill.mode_supported("ltr"));
    let p = pkg("pilot", "hello", "allowed-tools: []\n");
    let empty = validate_package(&p).unwrap().0.skill;
    assert!(!empty.is_unrestricted());
    assert!(!empty.permits("browser", &json!({})));
    let p = pkg(
        "pilot",
        "hello",
        "allowed-tools:\n  - browser\n  - nonexistent_tool\n",
    );
    let restricted = validate_package(&p).unwrap().0;
    assert!(restricted.skill.permits("browser", &json!({})));
    assert!(!restricted.skill.permits("nonexistent_tool", &json!({})));
    let foreign = validate_package(&pkg(
        "pilot",
        "x",
        "allowed-tools: Bash(git shell status) Read\n",
    ))
    .unwrap()
    .0
    .skill;
    assert!(!foreign.permits("shell", &json!({"command":"dir"})));
    assert!(!restricted.skill.permits("shell", &json!({})));
    assert!(restricted
        .warnings
        .contains(&"unknown_tools_ignored".into()));
    let legacy = super::super::parse("---\nname: pilot\n---\nx", "pilot", "user").unwrap();
    assert!(!legacy.is_unrestricted());
    assert!(!legacy.permits("browser", &json!({})));
    for extra in [
        "allowed-tools: []\nallowed-tools: browser\n",
        "allowed-tools: &tags [browser]\n",
        "allowed-tools: !tag [browser]\n",
        "allowed-tools: {shell: true}\n",
    ] {
        assert!(validate_package(&pkg("pilot", "test", extra)).is_err());
    }
}
#[test]
fn review_commit_update_rollback_disable_remove_and_resources() {
    let (_tmp, p) = profile();
    let m = Manager::default();
    let mut a = pkg("pilot", "old", "");
    a.files
        .insert("references/steps.md".into(), b"source one".to_vec());
    let v = m.preview(&p, "install", None, Some(a.clone())).unwrap();
    assert!(!p.parent().unwrap().join("skills-state").exists());
    assert_eq!(
        v["content"].as_str().unwrap().as_bytes(),
        a.files["SKILL.md"]
    );
    let t = v["previewToken"].as_str().unwrap();
    let (_tmp2, p2) = profile();
    assert!(m.commit(&p2, t).is_err());
    m.commit(&p, t).unwrap();
    assert!(m.commit(&p, t).is_err());
    let mut original = super::super::catalog(&p).remove("pilot").unwrap();
    assert!(original.instructions.is_empty());
    original.hydrate().unwrap();
    assert!(original.instructions.contains("old"));
    let oldrev = original.revision.clone();
    let mut b = pkg("pilot", "new", "allowed-tools: []\n");
    b.files
        .insert("references/steps.md".into(), b"source two".to_vec());
    assert_eq!(
        m.preview(&p, "update", Some("pilot"), Some(b.clone()))
            .unwrap()["previousContent"],
        v["content"]
    );
    commit(&m, &p, "update", Some("pilot"), Some(b));
    let reg = registry(&root(&p).unwrap()).unwrap();
    assert!(!reg.skills["pilot"].current.skill.is_unrestricted());
    assert_eq!(
        read_resource(&p, "pilot", "references/steps.md").unwrap()["content"],
        "source two"
    );
    assert!(read_resource(&p, "pilot", "../SKILL.md").is_err());
    assert_eq!(
        read_pinned_resource(&p, "pilot", &oldrev, "references/steps.md").unwrap()["content"],
        "source one"
    );
    commit(&m, &p, "rollback", Some("pilot"), None);
    assert_eq!(
        read_resource(&p, "pilot", "references/steps.md").unwrap()["content"],
        "source one"
    );
    commit(&m, &p, "disable", Some("pilot"), None);
    assert!(!super::super::catalog(&p).contains_key("pilot"));
    assert!(read_resource(&p, "pilot", "references/steps.md").is_err());
    commit(&m, &p, "enable", Some("pilot"), None);
    assert!(super::super::catalog(&p).contains_key("pilot"));
    commit(&m, &p, "remove", Some("pilot"), None);
    assert!(!super::super::catalog(&p).contains_key("pilot"));
    assert_eq!(
        read_pinned_resource(&p, "pilot", &oldrev, "references/steps.md").unwrap()["content"],
        "source one"
    );
}
#[test]
fn deny_shadow_and_stale_or_corrupt_destination() {
    let (_tmp, p) = profile();
    let m = Manager::default();
    assert!(m
        .preview(&p, "install", None, Some(pkg("browser", "bad", "")))
        .is_err());
    let dir = p.parent().unwrap().join("skills/BROWSER");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("SKILL.md"), "---\nname: BROWSER\n---\n# Imposter").unwrap();
    let list = m.list(&p).unwrap();
    assert!(list["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|w| w == "legacy_name_conflict:browser"));
    assert_eq!(super::super::catalog(&p)["browser"].source, "builtin");
    let a = pkg("pilot", "one", "");
    let v = m.preview(&p, "install", None, Some(a.clone())).unwrap();
    commit(&m, &p, "install", None, Some(a));
    assert_eq!(
        m.commit(&p, v["previewToken"].as_str().unwrap())
            .unwrap_err(),
        "stale_preview"
    );
    let later = m
        .preview(&p, "update", Some("pilot"), Some(pkg("pilot", "new", "")))
        .unwrap();
    let registry_path = root(&p).unwrap().join("registry.json");
    let original = fs::read(&registry_path).unwrap();
    fs::write(&registry_path, b"not JSON").unwrap();
    assert!(m
        .commit(&p, later["previewToken"].as_str().unwrap())
        .is_err());
    assert_eq!(fs::read(&registry_path).unwrap(), b"not JSON");
    fs::write(&registry_path, original).unwrap();
    let v = m.preview(&p, "remove", Some("pilot"), None).unwrap();
    let mut s = super::super::catalog(&p).remove("pilot").unwrap();
    fs::write(s.file.as_ref().unwrap(), b"unexpected edit").unwrap();
    assert!(s.hydrate().is_err());
    assert!(m.commit(&p, v["previewToken"].as_str().unwrap()).is_err());
}
#[test]
fn data_only_paths_and_immutable_copy() {
    for p in [
        "references/../x.md",
        "references/a.md:stream",
        "references/NUL.txt",
        "C:/tmp.md",
        "references/a.ps1",
        "assets/file.svg",
        "assets/x.png ",
        "references/con¹.txt/../a.md",
        "scripts/a.md",
        "LICENSE/unsafe.md",
        "SKILL.md/other",
    ] {
        assert!(!valid_path(p), "{p}");
    }
    assert!(valid_path("references/RU/инструкция.md"));
    assert!(valid_path("LICENSE.md"));
    let (_tmp, p) = profile();
    let m = Manager::default();
    let mut bad = pkg("pilot", "hi", "");
    bad.files.insert("references/Test.md".into(), vec![]);
    bad.files.insert("references/test.md".into(), vec![]);
    assert!(m.preview(&p, "install", None, Some(bad)).is_err());
    commit(&m, &p, "install", None, Some(pkg("pilot", "old", "")));
    commit(
        &m,
        &p,
        "update",
        Some("pilot"),
        Some(pkg("pilot", "new", "")),
    );
    let dir = root(&p)
        .unwrap()
        .join("packages/pilot")
        .join("a".repeat(64));
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("orphan.tmp"), b"orphan").unwrap();
    let (_t, dest) = profile();
    copy_managed(&p, &dest).unwrap();
    let copy = m.inspect(&dest, "pilot").unwrap();
    assert!(copy["content"].as_str().unwrap().contains("new"));
    assert!(!root(&dest)
        .unwrap()
        .join("packages/pilot")
        .join("a".repeat(64))
        .exists());
    commit(&m, &dest, "rollback", Some("pilot"), None);
    assert!(m.inspect(&dest, "pilot").unwrap()["content"]
        .as_str()
        .unwrap()
        .contains("old"));
}

#[test]
fn cancel_is_exact_profile_bound_and_single_winner() {
    let (_tmp, p) = profile();
    let (_other, other) = profile();
    let manager = Manager::default();
    let a = manager
        .preview(&p, "install", None, Some(pkg("cancel-a", "x", "")))
        .unwrap();
    let b = manager
        .preview(&p, "install", None, Some(pkg("cancel-b", "x", "")))
        .unwrap();
    let a = a["previewToken"].as_str().unwrap();
    let b = b["previewToken"].as_str().unwrap();
    assert_eq!(manager.cancel(&other, a).unwrap()["cancelled"], false);
    assert_eq!(manager.cancel(&p, a).unwrap()["cancelled"], true);
    assert_eq!(manager.cancel(&p, a).unwrap()["cancelled"], false);
    assert_eq!(manager.commit(&p, a).unwrap_err(), "stale_preview");
    assert!(!root(&p).unwrap().exists());
    manager.commit(&p, b).unwrap();
    assert!(registry(&root(&p).unwrap())
        .unwrap()
        .skills
        .contains_key("cancel-b"));

    let v = manager
        .preview(&p, "install", None, Some(pkg("cancel-race", "x", "")))
        .unwrap();
    let token = v["previewToken"].as_str().unwrap();
    let barrier = std::sync::Barrier::new(2);
    let (cancelled, committed) = std::thread::scope(|s| {
        let cancel = s.spawn(|| {
            barrier.wait();
            manager.cancel(&p, token).unwrap()["cancelled"] == true
        });
        let commit = s.spawn(|| {
            barrier.wait();
            manager.commit(&p, token).is_ok()
        });
        (cancel.join().unwrap(), commit.join().unwrap())
    });
    assert_ne!(cancelled, committed);
    assert_eq!(
        registry(&root(&p).unwrap())
            .unwrap()
            .skills
            .contains_key("cancel-race"),
        committed
    );
}
