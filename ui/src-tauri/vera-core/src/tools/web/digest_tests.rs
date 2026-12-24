use super::*;
use serde_json::json;
/// Opt-in network check; deterministic CI uses the fixture tests below. No owner profile/schedule/LLM.
#[test]
#[ignore = "opt-in public publisher RSS connectivity; not deterministic"]
fn live_public_digest_smoke() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("config.json"), b"{}").unwrap();
    rt.block_on(async {
        let http = Http::default();
        let now = Utc::now().timestamp();
        let mut seen = vec![];
        for (topic, en) in [("general", false), ("tech", false), ("tech", true)] {
            let (result, keys) = run(&http, dir.path(), topic, en, now, &seen).await;
            assert_eq!(result.outcome, "ok", "{topic} {en}: {}", result.message);
            assert!(!keys.is_empty(), "{topic} {en}: no dated new articles");
            for k in &keys {
                assert!(k.fresh(now));
                assert!(result.message.contains(&k.link));
                assert!(!seen.iter().any(|a| k.matches(a)))
            }
            let age = (now - keys[0].published) / 60;
            let source = Url::parse(&keys[0].link).unwrap();
            println!(
                "live: {topic} en={en}: {} items, latest {age} minutes old, publisher {}",
                keys.len(),
                source.host_str().unwrap()
            );
            if topic == "tech" {
                println!("IT sample article URL: {}", source);
            }
            if topic == "tech"
                && !en
                && std::env::var("VERA_EXPORT_AUTOMATION_QA").as_deref() == Ok("1")
            {
                let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../../build/automation-qa");
                std::fs::create_dir_all(&root).unwrap();
                std::fs::write(root.join("it-digest-ru.txt"), &result.message).unwrap();
                std::fs::write(
                    root.join("it-digest-preview.json"),
                    serde_json::to_vec_pretty(
                        &json!({"utc":now,"text":result.message,"links":keys}),
                    )
                    .unwrap(),
                )
                .unwrap();
            }
            seen.extend(keys);
        }
    });
}
#[test]
fn dated_articles_only_at_the_strict_inclusive_72_hour_boundary() {
    let now = DateTime::parse_from_rfc3339("2026-03-10T12:00:00Z")
        .unwrap()
        .timestamp();
    let mut body = String::from("<feed xmlns=\"http://www.w3.org/2005/Atom\">");
    for (slug, title, published, updated) in [
        (
            "ok",
            "Linux hardware update",
            Some("2026-03-07T12:00:00Z"),
            "2026-03-10T11:00:00Z",
        ),
        (
            "stale",
            "Linux old release",
            Some("2026-03-07T11:59:59Z"),
            "2026-03-10T11:00:00Z",
        ),
        (
            "updated",
            "Linux undated release",
            None,
            "2026-03-10T11:00:00Z",
        ),
        (
            "future",
            "Linux release tomorrow",
            Some("2026-03-10T12:00:01Z"),
            "2026-03-10T11:00:00Z",
        ),
        (
            "sport",
            "Football final",
            Some("2026-03-10T11:59:59Z"),
            "2026-03-10T11:00:00Z",
        ),
    ] {
        body.push_str(&format!("<entry><title>{title}</title><link rel=\"alternate\" href=\"https://www.theverge.com/{slug}?utm_source=test#top\"/>{}<updated>{updated}</updated></entry>",published.map(|s|format!("<published>{s}</published>")).unwrap_or_default()));
    }
    body.push_str("</feed>");
    let domains = Domains::from_config(&json!({}));
    let a = parse(body.as_bytes(), VERGE, "tech", now, &domains).unwrap();
    assert_eq!(a.len(), 1);
    assert_eq!(a[0].key.link, "https://www.theverge.com/ok");
    let only_bbc = Domains::from_config(&json!({"allowed_domains":["bbc.com"]}));
    assert!(parse(body.as_bytes(), VERGE, "tech", now, &only_bbc)
        .unwrap()
        .is_empty());
}
#[test]
fn source_and_topic_must_match_even_if_the_date_is_fresh() {
    let domains = Domains::from_config(&json!({}));
    for url in [
        "https://theverge.com.tracker.test/story",
        "javascript:alert(1)",
        "https://127.0.0.1/story",
        "https://www.theverge.com/",
        "https://user:pass@theverge.com/story",
    ] {
        assert!(public_article(url, VERGE, &domains).is_none(), "{url}")
    }
    assert!(public_article("https://www.bbc.com/news/articles/abc", BBC_TECH, &domains).is_some());
    assert!(relevant("tech", "Intel представила новый процессор", ""));
    assert!(!relevant("tech", "Музей открывает выставку", "Культура"));
    assert!(relevant(
        "defence",
        "Military families get new housing support",
        ""
    ));
    assert!(!relevant("defence", "Software update for laptops", ""));
    assert!(relevant("космос", "Космос стал темой выставки", ""));
    assert!(!relevant("космос", "Презентация компьютеров", ""));
}
#[test]
fn cross_publisher_dedup_needs_strong_headline_similarity_or_same_normalized_url() {
    let make = |url: &str, title: &str| Key {
        link: url.into(),
        title: norm(title),
        published: 200,
    };
    let a = make(
        "https://source.example/a",
        "Компания выпустила новую открытую платформу для серверов",
    );
    let b = make(
        "https://other.example/b",
        "Компания выпустила новую открытую платформу для серверов — обзор",
    );
    let c = make(
        "https://other.example/c",
        "Компания повысила цены на серверы",
    );
    assert!(a.matches(&b));
    assert!(!a.matches(&c));
    assert!(a.matches(&make(&a.link, "Совсем другой заголовок")));
}
