use super::*;
const C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
pub(super) fn add(
    pkg: &mut Package,
    bin: &mut Vec<(String, Vec<u8>)>,
    c: &Chart,
    n: usize,
    style: &Style,
) -> Option<()> {
    let name = format!("ppt/charts/chart{n}.xml");
    let book = format!("ppt/embeddings/data{n}.xlsx");
    override_type(
        pkg,
        &name,
        "application/vnd.openxmlformats-officedocument.drawingml.chart+xml",
    );
    override_type(
        pkg,
        &book,
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    );
    let unit = if c.unit.is_empty() { "Value" } else { &c.unit };
    let wb = Workbook {
        sheet_name: "Data".into(),
        headers: vec!["Category".into(), unit.into()],
        data: c
            .labels
            .iter()
            .zip(&c.values)
            .map(|(l, v)| {
                Some(vec![
                    Cell::Text(l.clone()),
                    Cell::Number(serde_json::Number::from_f64(*v)?),
                ])
            })
            .collect::<Option<_>>()?,
    };
    bin.push((book, pack(workbook(wb)?, vec![])?));
    let count = c.labels.len();
    let end = count + 1;
    let cats = c
        .labels
        .iter()
        .enumerate()
        .map(|(i, l)| format!(r#"<c:pt idx="{i}"><c:v>{}</c:v></c:pt>"#, escape(l)))
        .collect::<String>();
    let vals = c
        .values
        .iter()
        .enumerate()
        .map(|(i, v)| format!(r#"<c:pt idx="{i}"><c:v>{v}</c:v></c:pt>"#))
        .collect::<String>();
    let accent = &style.accent;
    let fg = style.ink;
    let grid = style.panel;
    let bg = style.bg;
    let tx = |size| {
        format!(
            r#"<c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz="{size}"><a:solidFill><a:srgbClr val="{fg}"/></a:solidFill><a:latin typeface="Segoe UI"/></a:defRPr></a:pPr><a:endParaRPr lang="en-US"/></a:p></c:txPr>"#
        )
    };
    let text = tx(1400);
    let datalabel = tx(1500);
    let series = escape(unit);
    // Native bars start at zero for positive values. Mixed negative/positive data use
    // Office's automatic bounds and the zero crossing. Axis units are not normalized.
    let low = if c.values.iter().all(|v| *v >= 0.) {
        r#"<c:min val="0"/>"#
    } else {
        ""
    };
    let chart = format!(
        r#"<c:chartSpace xmlns:c="{C}" xmlns:a="{DRAW}" xmlns:r="{REL}"><c:lang val="en-US"/><c:chart><c:autoTitleDeleted val="1"/><c:plotArea><c:layout/><c:barChart><c:barDir val="col"/><c:grouping val="clustered"/><c:varyColors val="0"/><c:ser><c:idx val="0"/><c:order val="0"/><c:tx><c:strRef><c:f>Data!$B$1</c:f><c:strCache><c:ptCount val="1"/><c:pt idx="0"><c:v>{series}</c:v></c:pt></c:strCache></c:strRef></c:tx><c:spPr><a:solidFill><a:srgbClr val="{accent}"/></a:solidFill><a:ln><a:noFill/></a:ln></c:spPr><c:cat><c:strRef><c:f>Data!$A$2:$A${end}</c:f><c:strCache><c:ptCount val="{count}"/>{cats}</c:strCache></c:strRef></c:cat><c:val><c:numRef><c:f>Data!$B$2:$B${end}</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val="{count}"/>{vals}</c:numCache></c:numRef></c:val></c:ser><c:dLbls>{datalabel}<c:dLblPos val="outEnd"/><c:showLegendKey val="0"/><c:showVal val="1"/><c:showCatName val="0"/><c:showSerName val="0"/></c:dLbls><c:gapWidth val="80"/><c:axId val="1"/><c:axId val="2"/></c:barChart><c:catAx><c:axId val="1"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="b"/><c:majorTickMark val="none"/><c:minorTickMark val="none"/><c:tickLblPos val="low"/>{text}<c:crossAx val="2"/><c:crosses val="autoZero"/><c:auto val="1"/><c:lblAlgn val="ctr"/><c:lblOffset val="100"/></c:catAx><c:valAx><c:axId val="2"/><c:scaling><c:orientation val="minMax"/>{low}</c:scaling><c:delete val="0"/><c:axPos val="l"/><c:majorGridlines><c:spPr><a:ln w="9525"><a:solidFill><a:srgbClr val="{grid}"/></a:solidFill></a:ln></c:spPr></c:majorGridlines><c:numFmt formatCode="General" sourceLinked="0"/><c:majorTickMark val="none"/><c:minorTickMark val="none"/><c:tickLblPos val="nextTo"/>{text}<c:crossAx val="1"/><c:crosses val="autoZero"/><c:crossBetween val="between"/></c:valAx></c:plotArea><c:plotVisOnly val="1"/></c:chart><c:spPr><a:solidFill><a:srgbClr val="{bg}"/></a:solidFill><a:ln><a:noFill/></a:ln></c:spPr><c:externalData r:id="rId1"><c:autoUpdate val="0"/></c:externalData></c:chartSpace>"#
    );
    pkg.push((name, chart));
    pkg.push((
        format!("ppt/charts/_rels/chart{n}.xml.rels"),
        relationships([(1, "package", format!("../embeddings/data{n}.xlsx").as_str())]),
    ));
    Some(())
}
