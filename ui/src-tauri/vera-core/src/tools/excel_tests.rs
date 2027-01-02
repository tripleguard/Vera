use super::*;
use std::io::Read;
fn change(s:&str,start:&str,values:Value)->Change{serde_json::from_value(json!({"sheet":s,"start":start,"values":values})).unwrap()}
fn transformed(s:&str,cs:&[&Change])->Res<String>{let mut o=vec![];xml::patch_sheet(s,cs,&mut o)?;Ok(String::from_utf8(o).unwrap())}
#[test]fn sparse_patch_preserves_cells_and_styles(){
 let s=format!(r#"<worksheet xmlns="{SHEET}"><dimension ref="A1:E3"/><sheetData><row r="1" spans="1:5"><c r="A1" s="1"><v>5</v></c><c r="E1"><f>A1*2</f><v>10</v></c></row><row r="3"><c s="3"/></row></sheetData><pageMargins left="1"/></worksheet>"#);
 let c=change("Data","A1",json!([[7,false,"=1+2"]]));let b=change("Data","C2",json!([[{"formula":"=SUM(A1:C1)"}]]));let a=change("Data","append",json!([["one","two"]]));
 let x=transformed(&s,&[&c,&b,&a]).unwrap();assert!(x.contains(r#"<c r="A1" s="1"><v>7</v>"#));assert!(x.contains(r#"<c r="B1" t="b"><v>0</v>"#));assert!(x.contains(">=1+2</t>"));assert!(x.contains("E1\"><f>A1*2</f><v>10</v>"));assert!(x.contains("C2\"><f>SUM(A1:C1)</f>"));assert!(x.contains("<row r=\"4\"><c r=\"A4\""));assert!(x.contains(r#"<pageMargins left="1"/>"#));
}
#[test]fn merge_array_invalid_formula_overlaps_and_old_layout(){
 let mut s=format!(r#"<worksheet xmlns="{SHEET}"><sheetData><row><c><v>3</v></c><c><v>4</v></c></row></sheetData></worksheet>"#);
 let a=change("One","B1",json!([[9]]));assert!(transformed(&s,&[&a]).unwrap().contains("<v>3</v></c><c r=\"B1\"><v>9</v>"));assert!(transformed(&s,&[&a,&a]).is_err());
 let i=s.find("</worksheet>").unwrap();s.insert_str(i,r#"<mergeCells><mergeCell ref="B1:C1"/></mergeCells>"#);assert_eq!(transformed(&s,&[&a]),Err(COMPLEX));
 for formula in ["HYPERLINK(\"https://invalid\")","WEBSERVICE(A1)","[book]Sheet1!A2","cmd|'...'!A1","XFE1","=SUM(A1:Z1","A1048577"]{assert!(xml::cell_body(&json!({"formula":formula})).is_err(),"{formula}");}
}
#[test]fn explicit_rectangles_must_match_values(){
    let sheet=format!(r#"<worksheet xmlns="{SHEET}"><sheetData/></worksheet>"#);
    let valid=change("One","C4:C6",json!([[9],[11],[8]]));
    assert!(transformed(&sheet,&[&valid]).unwrap().contains("C6"));
    let invalid=change("One","C4:C6",json!([[9,11,8]]));
    assert_eq!(transformed(&sheet,&[&invalid]),Err("shape"));
}
#[test]fn product_codes_are_cell_data_not_programming(){
    assert_eq!(intent("Найди в интернете код валюты и создай таблицу Rates.xlsx, запиши результат в B2").unwrap().mode,"create");
    assert!(intent("Найди документацию и напиши код для изменения Rates.xlsx").is_none());
    for text in ["В Budget.xlsx запиши в B2 текстовый код 007","Update the product code in Budget.xlsx cell A1"]{assert_eq!(intent(text).unwrap().mode,"edit");}
    for text in ["Напиши код, чтобы обновить Budget.xlsx","Write code to edit Budget.xlsx"]{assert!(intent(text).is_none());}
}
#[test]fn explicit_intent_only(){for t in ["Не меняй мой файл Data.xlsx","Write a script to edit Data.xlsx","Объясни, как создать таблицу Excel","Explain Excel formulas","Say \"update Workbook.xlsx\""]{assert!(intent(t).is_none(),"{t}")}assert_eq!(intent("Update B2 in «Quarterly plan.xlsx»").unwrap().named.as_deref(),Some("Quarterly plan.xlsx"));assert_eq!(intent("Создай Excel-книгу QA.xlsx с двумя листами").unwrap().mode,"create");}
#[cfg(windows)]#[test]fn transactions_preserve_other_parts_and_atomic_failures(){
 let d=tempfile::tempdir().unwrap();let root=d.path();let stop=AtomicBool::new(false);let lang=Language::En;let p=root.join("Book.xlsx");
 let req=Intent{mode:"create",named:Some("Book.xlsx".into())};let new=json!({"mode":"create","path":"Book.xlsx","changes":[{"sheet":"A","start":"A1","values":[[1,"=1+1"],[2,{"formula":"SUM(A1:A2)"}]]},{"sheet":"B","start":"A1","values":[[true,"Other"]] }]});
 assert_eq!(execute(root,&req,None,new.clone(),lang,&stop).outcome,"ok");let data=std::fs::read(&p).unwrap();assert_ne!(execute(root,&req,None,new,lang,&stop).outcome,"ok");assert_eq!(std::fs::read(&p).unwrap(),data);
 let edit=Intent{mode:"edit",named:req.named.clone()};let snap=snapshot(root,&edit,lang).ok().unwrap();assert_eq!(snap.hint,"A, B");
 let part=|p:&str|{let mut z=open(root,"Book.xlsx").unwrap();let mut b=vec![];z.by_name(p).unwrap().read_to_end(&mut b).unwrap();b};
 let other=part("xl/worksheets/sheet2.xml");
 for arg in [json!({"mode":"edit","path":"Book.xlsx","changes":[{"sheet":"A","start":"A1","values":[[8]]},{"sheet":"No","start":"B1","values":[[9]]}]}),
 json!({"mode":"edit","path":"../Book.xlsx","changes":[]}),json!({"mode":"edit","path":"Book.xlsx","changes":[{"sheet":"A","start":"XFD1048576","values":[[1,2]]}]})]{
 assert_ne!(execute(root,&edit,snap.version.as_ref(),arg,lang,&stop).outcome,"ok");assert_eq!(std::fs::read(&p).unwrap(),data);}
 let valid=json!({"mode":"edit","path":"Book.xlsx","changes":[{"sheet":"A","start":"A1","values":[[8]]},{"sheet":"A","start":"append","values":[[11]]},{"sheet":"Сводка","add_sheet":true,"start":"B2","values":[[{"formula":"PRODUCT(A1:A2)"}]]}]});
 let r=execute(root,&edit,snap.version.as_ref(),valid.clone(),lang,&stop);assert_eq!(r.outcome,"ok","{}",r.message);assert_eq!(other,part("xl/worksheets/sheet2.xml"));assert!(String::from_utf8(part("xl/worksheets/sheet1.xml")).unwrap().contains("SUM(A1:A2)"));assert_eq!(snapshot(root,&edit,lang).ok().unwrap().hint,"A, B, Сводка");let updated=std::fs::read(&p).unwrap();assert_ne!(updated,data);assert_eq!(execute(root,&edit,snap.version.as_ref(),valid,lang,&stop).error_code,Some(CONFLICT));assert_eq!(std::fs::read(&p).unwrap(),updated);
}

#[cfg(windows)]
#[test]
fn inspect_reports_missing_and_busy_without_mislabeling_workbook_as_corrupt() {
    use std::os::windows::fs::OpenOptionsExt;
    let d=tempfile::tempdir().unwrap();
    let req=Intent{mode:"inspect",named:Some("Book.xlsx".into())};
    let args=json!({"mode":"inspect","path":"Book.xlsx"});
    let inspect=||execute(d.path(),&req,None,args.clone(),Language::En,&AtomicBool::new(false));
    assert_eq!(inspect().error_code,Some("missing"));
    let p=d.path().join("Book.xlsx");
    let lock=std::fs::OpenOptions::new().create_new(true).write(true).share_mode(0).open(&p).unwrap();
    assert_eq!(inspect().error_code,Some("file_locked"));
    drop(lock);
    assert_eq!(inspect().error_code,Some(INVALID));
}

#[test]
fn retry_is_limited_to_precommit_validation_and_explicit_identity() {
    let req = Intent{mode:"edit",named:Some("Book.xlsx".into())};
    let args = json!({"mode":"edit","path":"Book.xlsx","changes":[{"sheet":"Results","start":"A1","values":[[7]]}]});
    let missing = ToolResult::error("missing_sheet","fixture");
    assert!(retryable(&req,&args,"Создай лист Results",&missing));
    assert!(retryable(&req,&args,"Add a new sheet Results",&missing));
    assert!(!retryable(&req,&args,"Change A1 on Results",&missing));
    for code in ["args","shape","overlap"] {
        assert!(retryable(&req,&args,"Edit Book.xlsx",&ToolResult::error(code,"fixture")));
    }
    for code in ["name","conflict","io","cancelled","range","existing_sheet","complex","missing","limit","exists"] {
        assert!(!retryable(&req,&args,"Create sheet Results",&ToolResult::error(code,"fixture")));
    }
    assert!(!retryable(&req,&args,"Create sheet Results",&ToolResult::ok("fixture".into())));
    let mut outside=args.clone(); outside["path"]=json!("../Book.xlsx");
    assert!(!retryable(&req,&outside,"Create sheet Results",&missing));
    let mut other=args.clone(); other["path"]=json!("Other.xlsx");
    assert!(!retryable(&req,&other,"Create sheet Results",&missing));
    let mut mode=args.clone(); mode["mode"]=json!("create");
    assert!(!retryable(&req,&mode,"Create sheet Results",&missing));
}
