use super::*;
use crate::tools::artifact::{self, Body, Request};
use std::io::Read;
use std::path::Path;
use std::sync::atomic::AtomicBool;

fn part(data: &[u8], name: &str) -> Vec<u8> {
    let mut file = zip::ZipArchive::new(Cursor::new(data)).unwrap();
    let mut result = Vec::new();
    file.by_name(name)
        .unwrap()
        .read_to_end(&mut result)
        .unwrap();
    result
}
fn xml(data: &[u8], name: &str) -> String {
    String::from_utf8(part(data, name)).unwrap()
}
fn submit(root: &Path, request: &str) -> Vec<u8> {
    let req = Request::parse(request).unwrap();
    let target = req
        .target(Some(root))
        .unwrap_or_else(|e| panic!("{}", e.message));
    let (body, structured) = match req.body {
        Body::Literal(v) => (v, false),
        Body::OfficeData(v) => (v, true),
        _ => panic!("expected literal content"),
    };
    let result = artifact::write(&target, body, structured, &AtomicBool::new(false), request);
    assert_eq!(result.outcome, "ok", "{}", result.message);
    std::fs::read(target).unwrap()
}

#[test]
fn chart_requires_exact_label_value_and_unit_and_no_invented_image() {
    assert!(grounded_chart(
        "мс | Кэш=24 | База=76",
        "База: 76 мс; Кэш: 24 мс."
    ));
    assert!(!grounded_chart(
        "мс | Кэш=24 | База=76",
        "База: 24 мс; Кэш: 76 мс."
    ));
    assert!(!grounded_chart(
        "мс | Кэш=24 | База=76",
        "Кэш: 24 мс; База: 760 мс."
    ));
    assert!(!grounded_chart(
        "ms | Cache=4 | Base=9",
        "Cache: 4 s; Base: 9 ms."
    ));
    assert!(read_chart("% | A=-2.5 | B=0").is_some());
    for invalid in [
        "s | A=3",
        "s | A=3 | A=7",
        "s | A=NaN | B=1",
        "s | A=1e40 | B=3",
    ] {
        assert!(read_chart(invalid).is_none())
    }
    let guess = parse(
        "# Results\n@chart: % | A=40 | B=60\n![art](secret.jpg)\nOverview",
        "a generic subject",
        false,
    )
    .unwrap();
    assert!(guess.slides[0].chart.is_none() && guess.slides[0].image.is_none());
    assert!(named_image(
        "Use the file art/palette.png.",
        "art/palette.png"
    ));
    assert!(!named_image("Use other-palette.png", "palette.png"));
}
#[test]
fn misplaced_or_mistyped_image_and_invalid_json_fail_without_publication() {
    let dir = tempfile::tempdir().unwrap();
    for file in [
        "../outside.png",
        "C:\\private.jpg",
        "https://example.test/x.png",
        ".hidden/a.png",
        "bad.gif",
        "no-file.jpg",
    ] {
        assert!(media::load(dir.path(), file).is_none())
    }
    std::fs::write(dir.path().join("not-photo.png"), b"not an image").unwrap();
    assert!(media::load(dir.path(), "not-photo.png").is_none());
    assert!(write(
        r#"{"slides":[{"title":"Test","chart":{"labels":["A"],"values":[1]}}]}"#,
        true,
        dir.path(),
        "",
        false
    )
    .is_none());
}

#[test]
fn native_decks_via_chat_request_have_distinct_designs_and_editable_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // A wholly synthetic local color study, not stock art, network media or a personal photo.
    let img = image::RgbImage::from_fn(700, 400, |x, y| {
        let mut c = [242u8, 221, 179];
        let u = x as i32;
        let v = y as i32;
        if x > 74 && x < 326 && y > 61 {
            c = [51, 76, 80]
        }
        if (u - 406).pow(2) + (v - 202).pow(2) < 134 * 134 {
            c = [191, 82, 52]
        }
        if x > 471 && x < 624 && y > 87 && y < 331 {
            c = [222, 172, 78]
        }
        if x > 123 && x < 268 && y > 126 && y < 260 {
            c = [221, 182, 132]
        }
        image::Rgb(c)
    });
    img.save(root.join("study.png")).unwrap();
    let a = serde_json::json!({"title":"Latency in a local service","subtitle":"A small experiment with repeat requests","slides":[
        {"title":"Replay the same request","visual":"process","bullets":["Start with a cold cache.","Send the same query again.","Repeat once more."]},
        {"title":"The second request was faster","chart":{"unit":"ms","labels":["Cold cache","Warm cache","Repeat"],"values":[76,24,22]},"content":"One synthetic trace, not a production benchmark."},
        {"title":"Keep the comparison fair","visual":"comparison","bullets":["Hold the query and payload constant.","Change only the cache state."]}]});
    let deck = submit(
        root,
        &format!("Create presentation «latency.pptx» with data «{a}»"),
    );
    let chart = xml(&deck, "ppt/charts/chart3.xml");
    assert!(
        chart.contains("<c:barChart>")
            && chart.contains("Data!$B$2:$B$4")
            && chart.contains("<c:v>24</c:v>")
    );
    let sheet = xml(
        &part(&deck, "ppt/embeddings/data3.xlsx"),
        "xl/worksheets/sheet1.xml",
    );
    assert!(sheet.contains("Warm cache") && sheet.contains("<v>24"));
    assert!(xml(&deck, "ppt/slides/_rels/slide3.xml.rels").contains("../charts/chart3.xml"));
    let b = serde_json::json!({"title":"Искусство тёплого цвета","subtitle":"Три наблюдения у одной работы","slides":[
        {"title":"Сначала посмотри на целое","image":"study.png","caption":"Цветовой этюд: охра, терракота и холодный синий.","content":"Холодный прямоугольник удерживает композицию, пока тёплый круг тянет взгляд вправо."},
        {"title":"Что меняет восприятие?","visual":"cards","bullets":["Соседство: охра светлеет рядом с синим.","Масштаб: большой круг становится центром.","Пауза: вокруг форм остаётся воздух."]},
        {"title":"Вернись к этюду","visual":"focus","content":"Какой цвет ты заметил первым?"}]});
    let art = submit(
        root,
        &format!("Создай презентацию «color-study.pptx» с данными «{b}»"),
    );
    let photo = part(&art, "ppt/media/image2.png");
    assert_eq!(
        image::load_from_memory(&photo).unwrap().dimensions(),
        (700, 400)
    );
    for (name, k) in [
        ("ppt/slides/slide2.xml", "<p:pic>"),
        ("ppt/slides/_rels/slide2.xml.rels", "../media/image2.png"),
    ] {
        assert!(xml(&art, name).contains(k))
    }
    let style1 = xml(&deck, "ppt/slides/slide1.xml");
    let style2 = xml(&art, "ppt/slides/slide1.xml");
    assert!(style1.contains("Segoe UI Semibold") && style2.contains("Georgia"));
    // The test normally writes only a temporary isolated workspace. Opt in to exporting
    // fresh, synthetic decks for manual review in PowerPoint.
    if let Some(output) = std::env::var_os("VERA_PRESENTATION_EXAMPLES") {
        let output = Path::new(&output);
        std::fs::create_dir_all(output).unwrap();
        for (name, bytes) in [("latency.pptx", deck), ("color-study.pptx", art)] {
            let mut file = std::fs::File::create_new(output.join(name)).unwrap();
            file.write_all(&bytes).unwrap();
        }
    }
}

#[test]
fn weak_model_can_supply_plain_text_and_grounded_chart_without_json() {
    let root = tempfile::tempdir().unwrap();
    let user = "Create presentation «test.pptx» about response times. Cold: 16 ms; Warm: 5 ms.";
    let body="# Response times\n@cover\nA simulated trace\n# Repeat is faster\n@chart: ms | Cold=16 | Warm=5\nOne observation.";
    let bytes = write(body, false, root.path(), user, false).unwrap();
    assert!(xml(&bytes, "ppt/charts/chart2.xml").contains("<c:v>16</c:v>"));
}
use image::GenericImageView;
