//! Model-facing shell grammar is selected at compile time. Read-only commands
//! never launch a process. Historical Bash-style reads are parsed as data.
use super::{local_path,ToolResult};
use serde::Deserialize;
use std::{path::{Path,PathBuf},sync::atomic::{AtomicBool,Ordering}};
#[cfg(windows)] mod windows;
#[cfg(windows)] use windows as platform;
#[cfg(unix)] mod unix;
#[cfg(unix)] use unix as platform;
pub(crate) const TOOL_NAME:&str="shell";
pub(crate) const OS_NAME:&str=platform::NAME;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Args{command:String}
#[derive(Clone,Copy,PartialEq,Eq)]
enum FileMode<'a>{All,Head(usize),Tail(usize),Lines,Range(usize,usize),Find(&'a str)}
enum ReadCommand<'a>{List(&'a str,bool),Pwd,Search(&'a str,&'a str),File(&'a str,FileMode<'a>)}
fn valid(command:&str)->bool{
    !command.is_empty()&&command.len()<=512&&!command.chars().any(|c|c.is_control()||matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
}
/// Tokenize literal arguments; no variable interpolation, escapes or nested program.
fn tokens(mut text:&str)->Option<Vec<&str>>{
    let mut out=Vec::new();
    while !text.trim_start().is_empty(){
        text=text.trim_start();let c=text.chars().next()?;
        if matches!(c,'\''|'"'){
            let (part,rest)=local_path::quoted_literal(text)?;
            if !rest.is_empty()&&!rest.starts_with(char::is_whitespace){return None}
            out.push(part);text=rest;
        }else{
            let n=text.find(char::is_whitespace).unwrap_or(text.len());
            let part=&text[..n];
            if part.contains(['\'','"',';','&','|','>','<','$','`','(',')','{','}']){return None}
            out.push(part);text=&text[n..];
        }
        if out.len()>12{return None}
    }
    Some(out)
}
fn parse_legacy(command:&str)->Option<ReadCommand<'_>>{
    use ReadCommand::*;
    let parts=tokens(command)?;
    Some(match parts.as_slice(){
        ["ls"]=>List(".",false),
        ["ls",p] if !p.starts_with('-')=>List(p,false),
        ["ls",flags,..] if parts.len()<=3&&flags.starts_with('-')&&flags[1..].chars().all(|c|"la1hFAR".contains(c))=>List(parts.get(2).copied().unwrap_or("."),flags.contains('R')),
        ["pwd"]=>Pwd,
        ["cat",p]=>File(p,FileMode::All),
        ["head",p]=>File(p,FileMode::Head(10)),
        ["tail",p]=>File(p,FileMode::Tail(10)),
        ["wc","-l",p]=>File(p,FileMode::Lines),
        ["grep","-r"|"-rn"|"-nr"|"-R"|"-Rn"|"-rF"|"-rnF",term,p]=>Search(term,p),
        ["grep",term,p]|["grep","-n",term,p]=>File(p,FileMode::Find(term)),
        ["sed","-n",range,p]=>{
            let expr=range.strip_suffix('p')?;
            let (a,b)=expr.split_once(',').unwrap_or((expr,expr));
            let (first,last)=(a.parse::<usize>().ok()?,b.parse::<usize>().ok()?);
            if !expr.bytes().all(|c|c.is_ascii_digit()||c==b',')||first==0||last<first||last-first>=200||last>262144{return None}
            File(p,FileMode::Range(first,last))
        }
        _=>return None,
    })
}
fn parse(command:&str)->Option<ReadCommand<'_>>{
    if !valid(command){return None}
    platform::parse(command).or_else(||parse_legacy(command))
}
pub(crate) fn read_only(command:&str)->bool{parse(command.trim()).is_some()}
pub(crate) fn file_read(command:&str)->Option<&str>{
    if let ReadCommand::File(p,_)=parse(command.trim())?{Some(p.strip_prefix("./").unwrap_or(p))}else{None}
}
fn legacy_navigation(command:&str)->Option<(&str,Option<&str>)>{
    let nav=command.strip_prefix("cd ").or_else(||(command=="cd").then_some(""))?;
    Some(nav.split_once("&&").map_or((nav.trim(),None),|(a,b)|(a.trim(),Some(b.trim()))))
}
pub(crate) fn navigation(command:&str)->Option<(&str,Option<&str>)>{
    if !valid(command){return None}
    platform::navigation(command).or_else(||legacy_navigation(command))
}
pub(crate) fn navigation_command(command:&str)->bool{navigation(command.trim()).is_some()}
pub(crate) fn is_read_tool(name:&str)->bool{matches!(name,TOOL_NAME|"bash")}
pub(crate) fn cwd_text()->&'static str{
    #[cfg(windows)] { "Get-Location" }
    #[cfg(not(windows))] { "pwd" }
}
pub(crate) fn list_command(path:&str)->String{platform::render(&ReadCommand::List(path,false),path)}
pub(crate) fn read_command(path:&str)->String{platform::render(&ReadCommand::File(path,FileMode::All),path)}
fn legacy_render(op:&ReadCommand<'_>,path:&str)->String{
    match op{
        ReadCommand::Pwd=>"pwd".into(),
        ReadCommand::List(_,r)=>format!("ls{} \"{path}\"",if *r{" -R"}else{""}),
        ReadCommand::Search(t,_)=>format!("grep -rn {t} \"{path}\""),
        ReadCommand::File(_,FileMode::All)=>format!("cat \"{path}\""),
        ReadCommand::File(_,FileMode::Head(_))=>format!("head \"{path}\""),
        ReadCommand::File(_,FileMode::Tail(_))=>format!("tail \"{path}\""),
        ReadCommand::File(_,FileMode::Lines)=>format!("wc -l \"{path}\""),
        ReadCommand::File(_,FileMode::Find(t))=>format!("grep -n {t} \"{path}\""),
        ReadCommand::File(_,FileMode::Range(a,b))=>format!("sed -n '{a},{b}p' \"{path}\""),
    }
}
pub(crate) fn relocate(command:&str,map:impl Fn(&str)->Option<String>)->Option<String>{
    let op=parse(command)?;
    let p=match &op{
        ReadCommand::Pwd=>return Some(cwd_text().into()),
        ReadCommand::List(p,_)|ReadCommand::Search(_,p)|ReadCommand::File(p,_)=>*p,
    };
    let path=map(p)?;
    // A model's old literal arguments remain compatible; newly generated
    // PowerShell/Bash commands are always rendered for their actual platform.
    if path==p{return Some(command.into())}
    #[cfg(windows)] if windows::parse(command).is_none(){return Some(legacy_render(&op,&path))}
    Some(platform::render(&op,&path))
}
pub(crate) fn description(exec:bool)->String{
    let read=platform::SYNTAX;
    format!("{read} Пути внутри проекта; @/ — корень. {}",if exec{"mode=run для запуска с отдельным подтверждением; без mode — безопасное чтение через Rust."}else{"Только чтение и навигация через Rust."})
}
pub(crate) fn workflow(en:bool)->&'static str{platform::workflow(en)}
pub(crate) fn navigation_hint()->&'static str{platform::NAVIGATION_HINT}
fn invalid()->ToolResult{ToolResult::error("invalid_command",format!("Допустима одна команда чтения внутри проекта. {} {}",description(false),navigation_hint()))}
fn resolve(root:&Path,rel:&str)->Option<PathBuf>{
    let normalized=rel.replace('\\',"/");
    let rel=normalized.strip_prefix("./").unwrap_or(&normalized);
    if rel=="."{return Some(root.into())}
    if rel.split('/').any(|s|s.is_empty()||s.starts_with(['.','-'])||!s.chars().all(|c|c.is_alphanumeric()||"._- ".contains(c))
        ||matches!(s.to_ascii_lowercase().as_str(),"id_rsa"|"id_ed25519"|"credentials"|"secrets.json")||s.to_ascii_lowercase().ends_with(".pem")){return None}
    local_path::local_path(root.join(rel).to_str()?).map(PathBuf::from)
}
fn bounded(mut text:String)->String{
    if text.len()>1600{let at=text.floor_char_boundary(1600);text.truncate(at);text.push_str("\n[вывод сокращён]")}
    text
}
// Recursive search uses the same pinned local handles as the bounded file reader.
#[cfg(windows)]
fn search(base: &Path, term: &str, stop: &AtomicBool) -> ToolResult {
    use std::io::Read;
    let mut stack = vec![(base.to_owned(), 0)];
    let mut bytes = 0;
    let mut count = 0;
    let mut output = String::new();
    let mut skipped = false;
    'walk: while let Some((dir, depth)) = stack.pop() {
        let Ok(_pins) = local_path::pin_directory_tree(&dir) else {
            skipped = true;
            continue;
        };
        let Ok(entries) = std::fs::read_dir(&dir) else {
            skipped = true;
            continue;
        };
        for entry in entries.flatten() {
            if stop.load(Ordering::Acquire) {
                return ToolResult::error("cancelled", "Отменено.");
            }
            count += 1;
            if count > 512 || bytes >= 4 * 1024 * 1024 {
                skipped = true;
                break 'walk;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if matches!(name.as_str(), "target" | "node_modules" | "build" | "dist") {
                continue;
            }
            let Some(path) = resolve(&dir, &name) else {
                continue;
            };
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                if depth < 5 {
                    stack.push((path, depth + 1))
                } else {
                    skipped = true
                }
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            let Ok(file) = local_path::pin_file(path.to_str().unwrap()) else {
                skipped = true;
                continue;
            };
            if !file.metadata().is_ok_and(|m| m.len() <= 262144) {
                skipped = true;
                continue;
            }
            let mut data = Vec::new();
            if file.take(262145).read_to_end(&mut data).is_err() {
                skipped = true;
                continue;
            }
            bytes += data.len();
            if data.contains(&0) {
                continue;
            }
            let Ok(text) = std::str::from_utf8(&data) else {
                continue;
            };
            for (i, line) in text.lines().enumerate().filter(|(_, l)| l.contains(term)) {
                let rel = path
                    .strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                let row = format!(
                    "{rel}:{}:{}\n",
                    i + 1,
                    line.chars().take(180).collect::<String>()
                );
                if output.len() + row.len() > 1450 {
                    skipped = true;
                    break 'walk;
                }
                output.push_str(&row);
            }
        }
    }
    if output.is_empty() {
        output.push_str("В проверенных файлах совпадений нет.")
    }
    if skipped {
        output.push_str("\n[проверена часть файлов]")
    }
    ToolResult::ok(output)
}


#[cfg(windows)]
fn list(base:&Path,recursive:bool,stop:&AtomicBool)->ToolResult{
    fn entries(dir:&Path,stop:&AtomicBool)->Result<(Vec<(String,bool)>,bool),ToolResult>{
        let Ok(_pins)=local_path::pin_directory_tree(dir)else{return Err(invalid())};
        let Ok(entries)=std::fs::read_dir(dir)else{return Err(invalid())};
        let mut out=Vec::new();let mut partial=false;
        for (i,entry) in entries.enumerate(){
            if stop.load(Ordering::Acquire){return Err(ToolResult::error("cancelled","Отменено."))}
            if i>=512{partial=true;break}
            let Ok(e)=entry else{partial=true;continue};
            let Some(name)=e.file_name().to_str().map(str::to_owned)else{continue};
            if resolve(dir,&name).is_none(){continue}
            let Ok(t)=e.file_type()else{partial=true;continue};
            if t.is_symlink(){continue}
            out.push((name,t.is_dir()))
        }
        out.sort_unstable_by(|a,b|a.0.cmp(&b.0));Ok((out,partial))
    }
    let (names,mut partial)=match entries(base,stop){Ok(v)=>v,Err(e)=>return e};
    let mut out=String::from("exit=0\n");
    for (n,is_dir) in &names{
        out.push_str(n);if *is_dir{out.push('/')}out.push('\n');
        if out.len()>=1600{partial=true;break}
    }
    if recursive&&!partial{
        for (n,is_dir) in names.into_iter().take(64){
            if !is_dir||matches!(n.as_str(),"target"|"node_modules"|"build"|"dist"){continue}
            let Some(path)=resolve(base,&n)else{continue};
            if let Ok((children,p))=entries(&path,stop){
                out.push_str(&format!("\n{n}:\n"));
                for (child,d) in children{out.push_str(&child);if d{out.push('/')}out.push('\n');if out.len()>=1600{break}}
                partial|=p;
            }else{if stop.load(Ordering::Acquire){return ToolResult::error("cancelled","Отменено.")}partial=true}
            if out.len()>=1600{partial=true;break}
        }
        out.push_str("\n[глубина до двух уровней, список ограничен]\n");
    }
    if partial{out.push_str("\n[проверена часть файлов]")}
    ToolResult::ok(bounded(out))
}
#[cfg(windows)]
fn file(base:&Path,rel:&str,mode:FileMode<'_>,stop:&AtomicBool)->ToolResult{
    use std::io::Read;
    let Some(path)=resolve(base,rel)else{return invalid()};
    let Ok(file)=local_path::pin_file(path.to_str().unwrap())else{return ToolResult::error("file_missing",format!("Файл недоступен. Проверь имя: {}.",list_command(".")))};
    if stop.load(Ordering::Acquire){return ToolResult::error("cancelled","Отменено.")}
    let mut bytes=Vec::new();
    if file.take(262145).read_to_end(&mut bytes).is_err()||bytes.len()>262144||bytes.contains(&0){return ToolResult::error("file_limit","Нужен текстовый файл до 256 КиБ.")}
    // Prefer actual UTF-8/Windows-1251 text, preserve line endings and no trailing line.
    let Some(text)=local_path::decode(&bytes,false)else{return ToolResult::error("file_limit","Не удалось прочитать текстовый файл.")};
    let payload=match mode{
        FileMode::All=>text,
        FileMode::Head(n)=>text.split_inclusive('\n').take(n).collect(),
        FileMode::Tail(n)=>{let lines=text.split_inclusive('\n').collect::<Vec<_>>();lines[lines.len().saturating_sub(n)..].concat()}
        FileMode::Lines=>format!("{}\n",text.bytes().filter(|b|*b==b'\n').count()),
        FileMode::Range(a,b)=>text.split_inclusive('\n').skip(a-1).take(b-a+1).collect(),
        FileMode::Find(term)=>{
            let mut out=String::new();
            for (i,l) in text.lines().enumerate(){if stop.load(Ordering::Acquire){return ToolResult::error("cancelled","Отменено.")}if l.contains(term){out.push_str(&format!("{}:{}\n",i+1,l));if out.len()>1600{break}}}
            if out.is_empty(){return ToolResult::ok("Совпадений нет.".into())}out
        }
    };
    ToolResult::ok(bounded(format!("exit=0\n{payload}")))
}
#[cfg(windows)]
pub(crate) fn approve(root:&Path,command:&str)->bool{windows::approve(root,command)}
#[cfg(windows)]
pub(crate) fn execute(args:serde_json::Value,root:&Path,extended:bool,stop:&AtomicBool)->ToolResult{
    execute_with(args,root,extended,stop,approve)
}
#[cfg(windows)]
fn execute_with(args:serde_json::Value,root:&Path,_extended:bool,stop:&AtomicBool,_confirm:impl FnOnce(&Path,&str)->bool)->ToolResult{
    let Ok(args)=serde_json::from_value::<Args>(args)else{return invalid()};
    let raw=args.command.trim();if !valid(raw){return invalid()}
    if stop.load(Ordering::Acquire){return ToolResult::error("cancelled","Отменено.")}
    let Some(root)=root.to_str().and_then(local_path::local_path).map(PathBuf::from).filter(|p|p.parent().is_some())else{return invalid()};
    let Ok(_pins)=local_path::pin_directory_tree(&root)else{return invalid()};
    match parse(raw){
        Some(ReadCommand::Pwd)=>ToolResult::ok(format!("exit=0\n{}\n",root.display())),
        Some(ReadCommand::List(rel,r))=>resolve(&root,rel).map_or_else(invalid,|p|list(&p,r,stop)),
        Some(ReadCommand::File(rel,m))=>file(&root,rel,m,stop),
        Some(ReadCommand::Search(t,rel))=>resolve(&root,rel).map_or_else(invalid,|p|search(&p,t,stop)),
        // Never turn an invalid read or navigation into a raw shell command.
        None=>invalid(),
    }
}
#[cfg(windows)]
pub(crate) fn run_explicit(args:serde_json::Value,root:&Path,stop:&AtomicBool)->ToolResult{
    run_explicit_with(args,root,stop,approve)
}
#[cfg(windows)]
fn run_explicit_with(args:serde_json::Value,root:&Path,stop:&AtomicBool,confirm:impl FnOnce(&Path,&str)->bool)->ToolResult{
    let Ok(args)=serde_json::from_value::<Args>(args)else{return invalid()};
    let raw=args.command.trim();if !valid(raw){return invalid()}
    let Some(root)=root.to_str().and_then(local_path::local_path).map(PathBuf::from).filter(|p|p.parent().is_some())else{return invalid()};
    let Ok(_pins)=local_path::pin_directory_tree(&root)else{return invalid()};
    windows::run_approved(raw,&root,stop,confirm)
}
#[cfg(not(windows))]
pub(crate) fn run_explicit(_:serde_json::Value,_:&Path,_:&AtomicBool)->ToolResult{
    ToolResult::error("unsupported","Unix process launch requires a native approval and secure process adapter.")
}
#[cfg(not(windows))]
pub(crate) fn execute(_:serde_json::Value,_:&Path,_:bool,_:&AtomicBool)->ToolResult{
    ToolResult::error("unsupported","Unix shell execution is unavailable until the scoped filesystem adapter and native command approval are ported.")
}

#[cfg(all(test,windows))]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(root:&Path,command:&str)->ToolResult {
        execute_with(json!({"command":command}),root,true,&AtomicBool::new(false),|_,_|panic!("Safe reads must not ask for permission or run processes"))
    }

    #[test]
    fn native_reads_do_not_depend_on_path() {
        const MARKER:&str="VERA_SHELL_PATHLESS_TEST";
        if std::env::var_os(MARKER).is_none() {
            let status=std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact","tools::shell::tests::native_reads_do_not_depend_on_path","--nocapture"])
                .env(MARKER,"1").env_remove("PATH").env_remove("ProgramFiles")
                .env_remove("ProgramW6432").env_remove("LOCALAPPDATA").status().unwrap();
            assert!(status.success());
            return;
        }
        assert!(std::env::var_os("PATH").is_none());
        let root=tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("src")).unwrap();
        std::fs::write(root.path().join("src/text file.txt"),"first\nПривет\nlast\n").unwrap();
        assert!(read(root.path(),"Get-ChildItem").message.contains("src/"));
        assert!(read(root.path(),"Get-Location").message.contains(root.path().to_str().unwrap()));
        for (cmd,expected) in [
            ("Get-Content -LiteralPath 'src/text file.txt'","Привет"),
            ("Get-Content -LiteralPath 'src/text file.txt' -TotalCount 1","first"),
            ("Get-Content -LiteralPath 'src/text file.txt' -Tail 1","last"),
            ("Select-String -LiteralPath 'src/text file.txt' -Pattern 'Привет' -SimpleMatch","Привет"),
            ("cat 'src/text file.txt'","Привет"),
            ("grep -rn Привет src","Привет"),
            ("Get-ChildItem -LiteralPath src -Recurse -File | Select-String -Pattern Привет -SimpleMatch","Привет"),
            ("sed -n '2,2p' 'src/text file.txt'","Привет"),
        ] {
            let r=read(root.path(),cmd);assert_eq!(r.outcome,"ok","{cmd}: {}",r.message);assert!(r.message.contains(expected),"{cmd}: {}",r.message)
        }
        assert!(!read(root.path(),"Get-Content -LiteralPath 'src/text file.txt' -Tail 1").message.contains("first"));
    }

    #[test]
    fn read_grammar_cannot_launch_programs_or_escape_scope() {
        let root=tempfile::tempdir().unwrap();
        let outside=tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("safe.txt"),"ok").unwrap();
        std::fs::write(outside.path().join("secret.txt"),"EXTERNAL_SENTINEL").unwrap();
        for c in [
            "Get-Content ../secret.txt",
            "Get-Content C:/Windows/win.ini",
            "Get-Content '\\\\server\\share\\x'",
            "Get-Content safe.txt; Remove-Item safe.txt",
            "Get-Content safe.txt | Invoke-Expression",
            "Get-Content $(Get-Location)",
            "Get-ChildItem -LiteralPath . -Force",
            "Get-Content safe.txt:secret",
            "Get-Content safe.txt -Tail 99999",
            "echo hello > marker.txt",
            "rm safe.txt",
            "bash.exe -c 'echo hello'",
        ]{
            let r=read(root.path(),c);assert_eq!(r.outcome,"error","{c}: {}",r.message);
            assert!(!r.started);assert!(!r.message.contains("EXTERNAL_SENTINEL"));
        }
        if std::os::windows::fs::symlink_dir(outside.path(),root.path().join("link")).is_ok(){
            assert_eq!(read(root.path(),"Get-Content link/secret.txt").outcome,"error");
            assert!(!read(root.path(),"Get-ChildItem -Recurse").message.contains("secret.txt"));
        }
        assert_eq!(std::fs::read_to_string(root.path().join("safe.txt")).unwrap(),"ok");
        assert!(!root.path().join("marker.txt").exists());
        let cancelled=execute(json!({"command":"Get-ChildItem"}),root.path(),false,&AtomicBool::new(true));
        assert_eq!(cancelled.error_code,Some("cancelled"));
    }

    #[test]
    fn native_execution_requires_separate_permission_and_uses_job() {
        let root=tempfile::tempdir().unwrap();
        let stop=AtomicBool::new(false);
        let command=json!({"command":"Write-Warning 'native-warning'; Write-Output 'native-shell-sentinel'"});
        let denied=run_explicit_with(command.clone(),root.path(),&stop,|path,shown|{
            assert_eq!(path,root.path()); assert!(shown.starts_with(OS_NAME)); false
        });
        assert_eq!(denied.error_code,Some("denied"));assert!(!denied.started);
        let approved=run_explicit_with(command,root.path(),&stop,|_,_|true);
        assert_eq!(approved.outcome,"ok","{}",approved.message);
        assert!(approved.message.contains("native-shell-sentinel") && approved.message.contains("native-warning") && !approved.message.contains("#< CLIXML"),"{}",approved.message);
        let err=run_explicit_with(json!({"command":"throw 'native-error'"}),root.path(),&stop,|_,_|true);
        assert_eq!(err.error_code,Some("shell_failed"));
        assert!(err.message.contains("native-error") && !err.message.contains("#< CLIXML"),"{}",err.message);
        let pre_cancel=run_explicit_with(json!({"command":"Write-Output cancelled"}),root.path(),&AtomicBool::new(true),|_,_|panic!("Cancelled command must not ask"));
        assert_eq!(pre_cancel.error_code,Some("cancelled"));
    }

    #[test]
    fn one_schema_and_legacy_read_authority_do_not_grant_execution(){
        use crate::{FunctionCall,ToolCall};
        use crate::tools::{Tool,ToolPlan};
        let make=|name:&str,args:serde_json::Value|ToolCall{id:"x".into(),kind:"function".into(),function:FunctionCall{name:name.into(),arguments:args.to_string()}};
        let read=ToolPlan::workspace();let exec=ToolPlan::executing();
        for p in [&read,&exec] {
            let d=p.definitions();assert_eq!(d.len(),1);assert_eq!(d[0]["function"]["name"],"shell");
            let desc=d[0]["function"]["description"].as_str().unwrap();
            assert!(desc.contains("Get-ChildItem"));assert!(!desc.contains("Bash"));
            assert_eq!(p.requested_tool(&make("bash",json!({"command":"cat x","mode":"run"}))),Some(Tool::Shell));
        }
        assert_eq!(read.requested_tool(&make("shell",json!({"command":"Write-Output x","mode":"run"}))),None);
        assert_eq!(read.requested_tool(&make("powershell",json!({"command":"Write-Output x"}))),None);
        assert_eq!(exec.requested_tool(&make("powershell",json!({"command":"Write-Output x"}))),None);
        assert_eq!(exec.requested_tool(&make("shell",json!({"command":"Write-Output x","mode":"run"}))),Some(Tool::ExecShell));
        let mut restricted=exec.clone();restricted.restrict(["bash"].into_iter());
        assert_eq!(restricted.requested_tool(&make("shell",json!({"command":"Write-Output x","mode":"run"}))),None);
        let mut restricted=exec;restricted.restrict(["shell"].into_iter());
        assert_eq!(restricted.requested_tool(&make("shell",json!({"command":"Write-Output x","mode":"run"}))),Some(Tool::ExecShell));
    }
}
