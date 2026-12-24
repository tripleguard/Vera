use super::*;

pub(super) fn base(slides: &[Slide], style: &Style) -> Package {
    let main = "ppt/presentation.xml";
    let master = "ppt/slideMasters/slideMaster1.xml";
    let layout = "ppt/slideLayouts/slideLayout1.xml";
    let theme = "ppt/theme/theme1.xml";
    let names: Vec<_> = (1..=slides.len())
        .map(|index| format!("ppt/slides/slide{index}.xml"))
        .collect();
    let mut entries = vec![
        (master, "presentationml.slideMaster"),
        (layout, "presentationml.slideLayout"),
        (theme, "theme"),
    ];
    entries.extend(
        names
            .iter()
            .map(|name| (name.as_str(), "presentationml.slide")),
    );
    let mut files = package(main, "presentationml.presentation.main", &entries);
    core_properties(&mut files, &slides[0].title, "");
    let mut ids = String::new();
    for index in 1..=slides.len() {
        ids.push_str(&format!(
            r#"<p:sldId id="{}" r:id="rId{}"/>"#,
            255 + index,
            index + 1
        ));
    }
    files.push((main.into(), format!(r#"<p:presentation xmlns:p="{PPT}" xmlns:r="{REL}"><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst><p:sldIdLst>{ids}</p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/><p:notesSz cx="6858000" cy="9144000"/></p:presentation>"#)));
    let targets: Vec<_> = names
        .iter()
        .map(|name| name.trim_start_matches("ppt/"))
        .collect();
    files.push((
        "ppt/_rels/presentation.xml.rels".into(),
        relationships(
            std::iter::once((1, "slideMaster", "slideMasters/slideMaster1.xml")).chain(
                targets
                    .iter()
                    .enumerate()
                    .map(|(index, path)| (index + 2, "slide", *path)),
            ),
        ),
    ));
    let tree = r#"<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>"#;
    let color_map = r#"<p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/>"#;
    files.push((master.into(), format!(r#"<p:sldMaster xmlns:p="{PPT}" xmlns:r="{REL}"><p:cSld><p:spTree>{tree}</p:spTree></p:cSld>{color_map}<p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/></p:sldLayoutIdLst></p:sldMaster>"#)));
    files.push((
        "ppt/slideMasters/_rels/slideMaster1.xml.rels".into(),
        relationships([
            (1, "slideLayout", "../slideLayouts/slideLayout1.xml"),
            (2, "theme", "../theme/theme1.xml"),
        ]),
    ));
    files.push((layout.into(), format!(r#"<p:sldLayout xmlns:p="{PPT}" type="blank"><p:cSld><p:spTree>{tree}</p:spTree></p:cSld></p:sldLayout>"#)));
    files.push((
        "ppt/slideLayouts/_rels/slideLayout1.xml.rels".into(),
        relationships([(1, "slideMaster", "../slideMasters/slideMaster1.xml")]),
    ));
    files.push((theme.into(), slide_theme(style)));
    files
}

fn slide_theme(palette: &Style) -> String {
    let mut colors = String::new();
    for (role, color) in [
        ("dk1", "111111"),
        ("lt1", "FFFFFF"),
        ("dk2", "263348"),
        ("lt2", "F2F4F7"),
        ("accent1", palette.accent.as_str()),
        ("accent2", "8A5E44"),
        ("accent3", "457963"),
        ("accent4", "73578A"),
        ("accent5", "B77924"),
        ("accent6", "5B6A81"),
        ("hlink", "1450A0"),
        ("folHlink", "634685"),
    ] {
        colors.push_str(&format!(
            r#"<a:{role}><a:srgbClr val="{color}"/></a:{role}>"#
        ));
    }
    let fonts = r#"<a:latin typeface="Arial"/><a:ea typeface=""/><a:cs typeface=""/>"#;
    let fill = r#"<a:solidFill><a:schemeClr val="phClr"/></a:solidFill>"#;
    let line = format!("<a:ln>{fill}</a:ln>");
    let effect = "<a:effectStyle><a:effectLst/></a:effectStyle>";
    format!(
        r#"<a:theme xmlns:a="{DRAW}" name="Vera"><a:themeElements><a:clrScheme name="Vera">{colors}</a:clrScheme><a:fontScheme name="Arial"><a:majorFont>{fonts}</a:majorFont><a:minorFont>{fonts}</a:minorFont></a:fontScheme><a:fmtScheme name="Vera"><a:fillStyleLst>{fill}{fill}{fill}</a:fillStyleLst><a:lnStyleLst>{line}{line}{line}</a:lnStyleLst><a:effectStyleLst>{effect}{effect}{effect}</a:effectStyleLst><a:bgFillStyleLst>{fill}{fill}{fill}</a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>"#
    )
}
