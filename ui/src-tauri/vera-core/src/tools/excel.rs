//! Workspace-only spreadsheet transactions. Never evaluate cell content or use Office automation.
use super::{local_path, ToolResult};
use crate::language::Language;
use regex::Regex;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::{BTreeMap,HashSet},fs::File,io::{Read,Seek,Write},path::Path,sync::{LazyLock,atomic::{AtomicBool,Ordering}}};
use zip::{write::SimpleFileOptions,CompressionMethod,ZipArchive,ZipWriter};
#[path="excel_xml.rs"] mod xml;
#[path="excel_book.rs"] mod book;
type Res<T>=Result<T,&'static str>;
const INVALID:&str="invalid";
const LIMIT:&str="limit";
const COMPLEX:&str="complex";
const RANGE:&str="range";
const CONFLICT:&str="conflict";
const IO:&str="io";
const ARG:&str="args";
const SHEET:&str="http://schemas.openxmlformats.org/spreadsheetml/2006/main";
pub(crate) const NAME:&str="excel_workbook";
mod target;
pub(crate) use target::CellTarget;
pub(crate) fn definition()->Value {
    let val=json!({"anyOf":[{"type":"number"},{"type":"string"},{"type":"boolean"},{"type":"null"},{"type":"object","properties":{"formula":{"type":"string"}},"required":["formula"],"additionalProperties":false}]});
    json!({"type":"function","function":{"name":NAME,"description":"Create or edit a local XLSX in one transaction. Each change writes a rectangular grid from an A1 address. All sheet names in create become new sheets; in edit add_sheet:true explicitly creates a sheet. start:append adds below the last row. Use JSON numbers for quantities; quoted numbers are TEXT. Use {formula:\"SUM(B2:B4)\"} for formulas, not for requested literal text.","parameters":{"type":"object","properties":{"mode":{"type":"string","enum":["create","edit","inspect"]},"path":{"type":"string","description":"Workbook filename in current workspace, including .xlsx"},"changes":{"type":"array","items":{"type":"object","properties":{"sheet":{"type":"string"},"start":{"type":"string","description":"A1 address or append"},"values":{"type":"array","description":"Rows of typed cells. Example: [[3, \"West\", \"007\", true, null]]. The first cell is numeric; the third is an identifier kept as text. Never quote a numeric value unless the user wants text.","items":{"type":"array","items":val}},"add_sheet":{"type":"boolean"}},"required":["sheet","start","values"],"additionalProperties":false}}},"required":["mode","path"],"additionalProperties":false}}})
}
#[derive(Clone,Debug)]
pub(crate) struct Intent{pub mode:&'static str,pub named:Option<String>}
pub(crate) fn intent(text:&str)->Option<Intent>{
    static FILE:LazyLock<Regex>=LazyLock::new(||Regex::new(r#"(?i)(?:["«“\x27\x60]([^"»”\x27\x60\r\n]+\.xlsx)["»”\x27\x60]|([^\s,;:"«“»”\x27\x60()]+\.xlsx)\b)"#).unwrap());
    let mut names=FILE.captures_iter(text).map(|c|c.get(1).or(c.get(2)).unwrap().as_str().to_owned());
    let named=names.next();
    if names.next().is_some(){return None}
    let words=super::words_outside_quotes(text);
    let has=|list:&[&str]|words.iter().any(|w|list.contains(&w.as_str()));
    // “Product code” is spreadsheet data; “write code to edit a workbook” is not an edit request.
    let programming_code=words.iter().enumerate().any(|(i,w)|{
        if !matches!(w.as_str(),"код"|"code"){return false}
        let before=i.checked_sub(1).and_then(|j|words.get(j)).map(String::as_str);
        let after=words.get(i+1).map(String::as_str);
        !(matches!(before,Some("текстовый"|"товарный"|"почтовый"|"product"|"text"|"postal"|"item"|"customer"|"sku"))
          || (words[..i].iter().any(|s|matches!(s.as_str(),"найди"|"узнай"|"поищи"|"find"|"lookup"))
              && !words.iter().any(|s|matches!(s.as_str(),"напиши"|"сгенерируй"|"реализуй"|"write"|"generate"|"implement"|"programming"|"программный")))
          || matches!(after,Some("товара"|"клиента"|"продукта")))
    });
    if programming_code || (named.is_none()&&!has(&["xlsx","excel","эксель","spreadsheet","workbook","таблицу","таблицы","таблице","электронную"]))||
      has(&["script","macro","python","скрипт","макрос","пример","example","function","функцию","don't","not","не","never","расскажи","explain","объясни","можно"]) {return None}
    if words.iter().take(3).any(|s|matches!(s.as_str(),"как"|"how"))||has(&["markdown","html","sql","csv","postgres","бд","чате","чат","chat","программа","программу"]) {return None}
    let first=|list:&[&str]| words.iter().position(|s|list.contains(&s.as_str()));
    let edit=first(&["измени","изменить","исправь","отредактируй","обнови","поменяй","замени","добавь","дополни","вставь","заполни","установи","edit","update","set","append","change","replace","fill","add","insert","modify","put","измени́","запиши"]);
    let create=first(&["создай","создать","создайте","сделай","составь","подготовь","сформируй","сгенерируй","create","make","generate","build","prepare"]);
    let read=has(&["show","list","inspect","покажи","перечисли","проверь"]);
    let new_tab=words.windows(2).any(|w|matches!(w[0].as_str(),"создай"|"create"|"сделай"|"make") && matches!(w[1].as_str(),"лист"|"sheet"|"worksheet"|"tab"));
    let mode=if !new_tab && create.is_some_and(|c|edit.is_none_or(|e|c<e)){"create"}else if edit.is_some()||new_tab{"edit"}else if read&&has(&["листы","листов","sheets","worksheets"]){"inspect"}else{return None};
    if text.contains(".xlsm")||text.contains(".xls ")||text.ends_with(".xls"){return None}
    Some(Intent{mode,named})
}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]struct Args{path:String,mode:String,#[serde(default)] changes:Vec<Change>}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]struct Change{sheet:String,start:String,values:Vec<Vec<Value>>,#[serde(default)]add_sheet:bool}
#[derive(Clone,Debug,PartialEq,Eq)]pub(crate) struct Version(Vec<(String,u32,u64)>);
pub(crate) struct Snapshot{pub hint:String,pub version:Option<Version>}
fn error(code:&'static str,lang:Language)->ToolResult{
 let (ru,en)=match code{
 "name"=>("Укажите имя одного файла .xlsx в выбранной рабочей папке.","Name one .xlsx file in the selected workspace."),
 "missing"=>("Книга не найдена в выбранной папке.","Workbook not found in the selected workspace."),
 "file_locked"=>("Книга занята другим приложением.","The workbook is locked by another application."),
 "access_denied"=>("Доступ к книге запрещён.","Workbook access is denied."),
 "exists"=>("Файл с таким именем уже существует. Выберите другое имя.","A file with that name already exists. Choose another filename."),
 CONFLICT=>("Книга изменилась или занята. Не стала перезаписывать файл.","Workbook changed or is in use. No changes were saved."),
 COMPLEX=>("Для этой структуры книги безопасная правка не поддерживается. Оригинал не изменён.","This workbook structure cannot be edited safely. The original is unchanged."),
 LIMIT=>("Превышен лимит размера книги или пакета изменений.","Workbook or change set exceeds the supported size limit."),
 "missing_sheet"=>("Лист не найден. Проверьте changes[].sheet; add_sheet:true только если запрошен новый лист. Ничего не записано.","Worksheet not found. Check changes[].sheet; use add_sheet:true only if a new sheet was requested. No changes were saved."),
 "existing_sheet"=>("Лист уже существует. Для правки существующего листа не указывайте add_sheet:true. Ничего не записано.","Worksheet already exists. Omit add_sheet:true to edit an existing sheet. No changes were saved."),
 "shape"=>("Размер указанного диапазона не совпал с прямоугольной таблицей значений. Ничего не записано.","The range must match the rectangular grid of values. No changes were saved."),
 "overlap"=>("Пересекающиеся правки задают одну ячейку дважды. Ничего не записано.","Overlapping edits assign the same cell twice. No changes were saved."),
 RANGE=>("Проверьте changes[].sheet, адрес start и формулы в values. Ничего не записано.","Check changes[].sheet, the start address, and formulas in values. No changes were saved."),
 INVALID=>("Некорректная или неподдерживаемая книга XLSX.","Invalid or unsupported XLSX workbook."),
 IO=>("Не удалось безопасно прочитать или сохранить книгу.","Could not safely read or save the workbook."),
 "cancelled"=>("Операция отменена.","Operation cancelled."),
 _=>("Параметры инструмента не соответствуют запросу.","The workbook operation does not match the request.")
 };ToolResult::error(code,lang.pick(ru,en))
}
fn name(s:&str)->Res<&str>{if crate::windows_name::valid_component(s)&&s.len()<200&&s.to_ascii_lowercase().ends_with(".xlsx"){Ok(s)}else{Err("name")}}
fn open(root:&Path,n:&str)->Res<ZipArchive<File>>{
 let path=root.join(name(n)?);let raw=local_path::local_path(path.to_str().ok_or("name")?).ok_or("name")?;
 let file=local_path::open_local(&raw,true).map_err(|e|match local_path::open_error_code(&e,"missing") {
    code @ ("missing" | "file_locked" | "access_denied")=>code, _=>IO
 })?;
 book::open(file)
}
// Retry only validation failures that provably preceded persistence, and only
// for the explicitly named workbook/mode. Never retry IO, conflicts, cancellation,
// forbidden paths/formulas, an existing-sheet creation, or any successful write.
pub(crate) fn retryable(req: &Intent, args: &Value, text: &str, result: &ToolResult) -> bool {
    if result.outcome != "error"
        || !matches!(req.mode, "create" | "edit")
        || args["mode"].as_str() != Some(req.mode)
        || !req.named.as_ref().is_some_and(|p| args["path"].as_str().and_then(|n| name(n).ok()).is_some_and(|n| local_path::same_path(p, n)))
    {
        return false;
    }
    match result.error_code {
        Some("args" | "shape" | "overlap") => true,
        Some("missing_sheet") => {
            // Do not turn an unknown sheet name into permission to create it.
            // A correction may add it only when the user explicitly asked for new sheets.
            let w = super::words_outside_quotes(text);
            w.windows(2).any(|p| matches!(p[0].as_str(), "создай" | "добавь" | "новый" | "новую" | "create" | "add" | "new")
                && matches!(p[1].as_str(), "лист" | "листы" | "листа" | "sheet" | "sheets" | "worksheet" | "worksheets"))
        }
        _ => false,
    }
}

pub(crate) fn snapshot(root:&Path,intent:&Intent,lang:Language)->Result<Snapshot,ToolResult>{
 (||{if intent.mode=="create"{if let Some(n)=&intent.named{name(n)?;}return Ok(Snapshot{hint:String::new(),version:None})}
 let n=intent.named.as_deref().ok_or("name")?;let mut zip=open(root,n)?;let b=book::Book::load(&mut zip)?;
 Ok(Snapshot{hint:b.names().join(", "),version:if intent.mode=="inspect"{None}else{Some(book::version(&mut zip)?)}})
 })().map_err(|e|error(e,lang))
}
pub(crate) fn execute(root:&Path,request:&Intent,version:Option<&Version>,args:Value,lang:Language,stop:&AtomicBool)->ToolResult{
 static WRITER:std::sync::Mutex<()>=std::sync::Mutex::new(());
 let result=(||{if stop.load(Ordering::Acquire){return Err("cancelled")} let _worker=if request.mode=="inspect"{None}else{Some(WRITER.try_lock().map_err(|_|CONFLICT)?)};let a:Args=serde_json::from_value(args).map_err(|_|ARG)?;
 #[cfg(feature="web-fixtures")]
 if std::env::var_os("VERA_EXCEL_QA_LAYOUT").is_some(){
   let layout=a.changes.iter().take(12).map(|c| {
      let start=if c.start.len()<=16&&c.start.bytes().all(|b|b.is_ascii_alphanumeric()||b==b':'||b==b'$'){c.start.as_str()}else{"invalid"};
      (start,c.add_sheet,c.values.len(),c.values.iter().take(6).map(Vec::len).collect::<Vec<_>>())
   }).collect::<Vec<_>>();
   eprintln!("excel_layout {:?}: {:?}",a.mode,layout); // No cell content, formulas, filenames or sheet names.
 }
 let n=name(&a.path)?;if a.mode!=request.mode||request.named.as_ref().is_some_and(|v|!local_path::same_path(v,n)) {return Err(ARG)}
 let dir=local_path::pin_directory_tree(root).map_err(|_|IO)?;let path=root.join(n);if local_path::local_path(path.to_str().ok_or("name")?).is_none(){return Err("name")}
 if a.mode=="inspect"{
    if !a.changes.is_empty(){return Err(ARG)}
    let mut zip=open(root,n)?;
    let names=book::Book::load(&mut zip)?.names().join(", ");
    return Ok(ToolResult::ok(format!("{}: {}",lang.pick("Листы","Worksheets"),names)))
 }
 if a.changes.is_empty()||a.changes.len()>64{return Err(ARG)}
 let mut cell_count=0;for c in &a.changes{xml::sheet_name(&c.sheet)?;if c.values.len()>2048{return Err(LIMIT)} let w=c.values.first().map_or(0,Vec::len);if (w==0 && !(c.values.is_empty()&&(a.mode=="create"||c.add_sheet)))||w>256||c.values.iter().any(|r|r.len()!=w){return Err("shape")}cell_count+=w*c.values.len();if cell_count>4096{return Err(LIMIT)}for v in c.values.iter().flatten(){xml::cell_body(v)?;} }
 let create=a.mode=="create";if create&&path.try_exists().map_err(|_|IO)?{return Err("exists")}
 let mut source=if create{None}else{Some(open(root,n)?)};
 if let Some(z)=source.as_mut(){if version!=Some(&book::version(z)?){return Err(CONFLICT)}}
 let mut b=if let Some(z)=source.as_mut(){book::Book::load(z)?}else{book::Book::fresh()?};
 let mut pending:BTreeMap<String,Vec<&Change>>=BTreeMap::new();let mut added=HashSet::new();
 for c in &a.changes{let part=match b.lookup(&c.sheet){ Some(p)=>{if !create&&c.add_sheet&&!added.contains(&c.sheet){return Err("existing_sheet")}p.to_owned()},None if create||c.add_sheet=>{let part=b.add(&c.sheet,source.as_ref())?;added.insert(c.sheet.clone());part},_=>return Err("missing_sheet")};pending.entry(part).or_default().push(c);}
 let mut temp=tempfile::NamedTempFile::new_in(root).map_err(|_|IO)?;
 {let mut out=ZipWriter::new(temp.as_file_mut());let opts=SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
 let mut parts=b.output(create)?; let original=source.as_mut();
 if let Some(z)=original{for i in 0..z.len(){if stop.load(Ordering::Acquire){return Err("cancelled")}let mut f=z.by_index(i).map_err(|_|INVALID)?;let part=f.name().map_err(|_|INVALID)?.into_owned();
 if let Some(cs)=pending.remove(&part){let data=book::read(&mut f,8<<20)?;out.start_file(&part,opts).map_err(|_|IO)?;xml::patch_sheet(&data,&cs,&mut out)?;}
 else if !parts.contains_key(&part){out.raw_copy_file(f).map_err(|_|IO)?;}
 }}
 for (part,cs) in pending{out.start_file(part,opts).map_err(|_|IO)?;xml::patch_sheet(&format!(r#"<worksheet xmlns="{SHEET}"><sheetData/></worksheet>"#),&cs,&mut out)?;}
 for (part,data) in std::mem::take(&mut parts){out.start_file(part,opts).map_err(|_|IO)?;out.write_all(data.as_bytes()).map_err(|_|IO)?;}
 out.finish().map_err(|_|IO)?;}
 temp.as_file().sync_all().map_err(|_|IO)?;
 let mut checked=book::open(temp.reopen().map_err(|_|IO)?)?;let checked_book=book::Book::load(&mut checked)?;
 if checked_book.names()!=b.names(){return Err(INVALID)} drop(checked);
 if stop.load(Ordering::Acquire){return Err("cancelled")}
 if create{temp.persist_noclobber(&path).map_err(|e|if e.error.kind()==std::io::ErrorKind::AlreadyExists{"exists"}else{IO})?;}else{
 let mut latest=open(root,n)?;if version!=Some(&book::version(&mut latest)?){return Err(CONFLICT)}
 drop(latest);drop(source);
 temp.persist(&path).map_err(|_|CONFLICT)?;}
 drop(dir);Ok(ToolResult::resource(format!("{}: {n} • {}",if create{lang.pick("Создала книгу","Created workbook")}else{lang.pick("Обновила книгу","Updated workbook")},b.names().join(", ")),path.to_string_lossy().into_owned()))
 })();result.unwrap_or_else(|e|error(e,lang))
}
#[cfg(test)]#[path="excel_tests.rs"] mod tests;
