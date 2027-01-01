use super::*;
use crate::skills::manager::{Manager, Package, Source};
use std::fs;

#[test]
fn pinned_resource_schema_actual_read_paging_and_declared_media() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("data");
    fs::create_dir(&profile).unwrap();
    // In-memory source fixture, not a network import. The real manager/dispatcher owns every byte.
    let mut pkg = Package {
        source: Source {
            kind: "local".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let path = "references/guide.md";
    let asset = "assets/test.png";
    let text = "Хранить слова точно. ".repeat(600);
    pkg.files.insert(
        "SKILL.md".into(),
        b"---\nname: qa-reader\ndescription: Inspect references\n---\nUse the selected resource."
            .to_vec(),
    );
    pkg.files.insert(path.into(), text.as_bytes().to_vec());
    pkg.files
        .insert(asset.into(), b"\x89PNG\r\n\x1a\n".to_vec());
    let manager = Manager::default();
    let preview = manager
        .preview(&profile, "install", None, Some(pkg))
        .unwrap();
    manager
        .commit(&profile, preview["previewToken"].as_str().unwrap())
        .unwrap();
    let skill = &skills::catalog(&profile)["qa-reader"];
    let defs = definition(skill).unwrap();
    assert_eq!(
        defs.pointer("/function/parameters/properties/path/enum"),
        Some(&json!([asset, path]))
    );
    let mut got = String::new();
    loop {
        let reply = read(
            &profile,
            skill,
            &json!({"path":path,"offset":got.len()}),
            64,
        );
        assert_eq!(reply.outcome, "ok");
        let body: Value = serde_json::from_str(&reply.message).unwrap();
        let chunk = body["content"].as_str().unwrap();
        assert!(!chunk.is_empty());
        got.push_str(chunk);
        if body["complete"] == true {
            break;
        }
        assert_eq!(body["next_offset"].as_u64(), Some(got.len() as u64));
    }
    assert_eq!(got, text);
    let figure = read(&profile, skill, &json!({"path":asset}), 1600);
    let media: Value = serde_json::from_str(&figure.message).unwrap();
    assert_eq!(media["media_type"], "image/png");
    assert_eq!(media["size"], 8);
    assert!(media.get("content").is_none());
    assert_eq!(
        read(&profile, skill, &json!({"path":"references/absent.md"}), 64).error_code,
        Some("skill_resource_denied")
    );
    let file = dir
        .path()
        .join("skills-state/packages/qa-reader")
        .join(&skill.revision)
        .join(path);
    fs::write(file, "changed after activation").unwrap();
    assert_eq!(
        read(&profile, skill, &json!({"path":path}), 64).error_code,
        Some("skill_resource_unavailable")
    );
}
