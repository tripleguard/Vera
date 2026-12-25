use super::*;
use std::{os::windows::process::CommandExt,process::{Command,Stdio}};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

pub(super) const NAME: &str = "Windows PowerShell";
pub(super) const SYNTAX:&str="PowerShell: Get-Location; Get-ChildItem [-LiteralPath path] [-Recurse] or -Filter *.txt [-File] [| Select-Object Name, LastWriteTime]; Set-Location path[; Get-ChildItem]; Get-Content -LiteralPath file [-TotalCount n|-Tail n]; Select-String -LiteralPath file -Pattern text -SimpleMatch; Get-ChildItem [-LiteralPath dir] -Recurse -File | Select-String -Pattern text -SimpleMatch [-CaseSensitive].";
pub(super) const NAVIGATION_HINT:&str="Set-Location src, Set-Location .. (внутри проекта), Set-Location @/.";
pub(super) fn workflow(en:bool)->&'static str{if en{"Windows: shell uses PowerShell; CMD is the separate user console."}else{"Windows: shell использует PowerShell; CMD — отдельная консоль пользователя."}}

// A literal non-recursive filter and two named metadata fields, not a
// generic Select-Object interpreter or a PowerShell process.
fn parse_list<'a>(tokens:&[&'a str],projection:Option<bool>)->Option<ReadCommand<'a>>{
    let (first,rest)=tokens.split_first()?;
    let eq=|a:&str,b:&str|a.eq_ignore_ascii_case(b);
    if !eq(first,"Get-ChildItem"){return None}
    let(mut path,mut recursive,mut seen_name,mut files)=(".",false,false,false);
    let mut filter=None;let mut has_path=false;let mut i=0;
    while i<rest.len(){
        let t=rest[i];
        if eq(t,"-LiteralPath"){
            if has_path{return None}
            i+=1;path=*rest.get(i)?;has_path=true;
        }else if eq(t,"-Recurse"){
            if recursive{return None}recursive=true;
        }else if eq(t,"-Name"){
            if seen_name{return None}seen_name=true;
        }else if eq(t,"-File"){
            if files{return None}files=true;
        }else if eq(t,"-Filter"){
            if filter.is_some(){return None}
            i+=1;let pattern=*rest.get(i)?;
            if !super::valid_filter(pattern){return None}filter=Some(pattern);
        }else if !has_path&&!t.starts_with('-'){
            path=t;has_path=true;
        }else{return None}
        i+=1
    }
    if filter.is_some()||files||projection.is_some(){
        if recursive||seen_name&&projection==Some(true){return None}
        return Some(ReadCommand::FilteredList{path,pattern:filter.unwrap_or("*"),files_only:files,modified:projection.unwrap_or(false)});
    }
    Some(ReadCommand::List(path,recursive))
}
fn projection(tokens:&[&str])->Option<bool>{
    let (head,rest)=tokens.split_first()?;
    let eq=|a:&str,b:&str|a.eq_ignore_ascii_case(b);
    if !eq(head,"Select-Object"){return None}
    let rest=if rest.first().is_some_and(|arg|eq(arg,"-Property")){&rest[1..]}else{rest};
    match rest{
        [name] if eq(name,"Name")=>Some(false),
        [both] if eq(both,"Name,LastWriteTime")=>Some(true),
        [name,time] if eq(name,"Name,")&&eq(time,"LastWriteTime")=>Some(true),
        _=>None,
    }
}

// Only this literal recursive-file pipeline, with the current directory
// as the default. No arbitrary expressions, filters, scripts or commands.
fn search_pipeline_path<'a>(tokens:&[&'a str])->Option<&'a str>{
    let (head,rest)=tokens.split_first()?;
    if !head.eq_ignore_ascii_case("Get-ChildItem"){return None}
    let(mut path,mut recurse,mut files)=(None,false,false);
    let mut i=0;
    while i<rest.len(){
        let t=rest[i];
        if t.eq_ignore_ascii_case("-LiteralPath"){
            if path.is_some(){return None}i+=1;path=Some(*rest.get(i)?);
        }else if t.eq_ignore_ascii_case("-Recurse"){
            if recurse{return None}recurse=true;
        }else if t.eq_ignore_ascii_case("-File"){
            if files{return None}files=true;
        }else if path.is_none()&&!t.starts_with('-'){
            path=Some(t);
        }else{return None}
        i+=1;
    }
    if recurse&&files{Some(path.unwrap_or("."))}else{None}
}
fn search_pattern<'a>(tokens:&[&'a str])->Option<(&'a str,bool)>{
    let (head,rest)=tokens.split_first()?;
    if !head.eq_ignore_ascii_case("Select-String"){return None}
    let(mut pattern,mut simple,mut case_sensitive)=(None,false,false);
    let mut i=0;
    while i<rest.len(){
        let t=rest[i];
        if t.eq_ignore_ascii_case("-Pattern"){
            if pattern.is_some(){return None}i+=1;pattern=Some(*rest.get(i)?);
        }else if t.eq_ignore_ascii_case("-SimpleMatch"){
            if simple{return None}simple=true;
        }else if t.eq_ignore_ascii_case("-CaseSensitive"){
            if case_sensitive{return None}case_sensitive=true;
        }else{return None}
        i+=1;
    }
    if simple{Some((pattern?,case_sensitive))}else{None}
}
pub(super) fn parse(command:&str)->Option<ReadCommand<'_>> {
    // This specific native PowerShell search pipeline is interpreted as one
    // bounded Rust search. No other pipeline is accepted for unapproved reads.
    if let Some((left,right))=command.split_once(" | ") {
        let l=super::tokens(left)?;
        let r=super::tokens(right)?;
        if let Some(path)=search_pipeline_path(&l) {
            if let Some((term,case_sensitive))=search_pattern(&r) {
                return Some(ReadCommand::Search(term,path,case_sensitive));
            }
        }
        if let Some(fields)=projection(&r){return parse_list(&l,Some(fields))}
        return None;
    }
    let tokens=super::tokens(command)?;
    let (first,rest)=tokens.split_first()?;
    let eq=|a:&str,b:&str|a.eq_ignore_ascii_case(b);
    if eq(first,"Get-Location") && rest.is_empty(){return Some(ReadCommand::Pwd)}
    if eq(first,"Get-ChildItem"){return parse_list(&tokens,None)}
    if eq(first,"Get-Content"){
        let(mut path,mut mode)=(None,FileMode::All);
        let mut i=0;
        while i<rest.len(){
            let t=rest[i];
            if eq(t,"-LiteralPath"){
                if path.is_some(){return None}
                i+=1;path=Some(*rest.get(i)?);
            }else if eq(t,"-TotalCount")||eq(t,"-Tail"){
                if mode!=FileMode::All{return None}
                i+=1;let count=rest.get(i)?.parse::<usize>().ok()?;
                if !(1..=200).contains(&count){return None}
                mode=if eq(t,"-Tail"){FileMode::Tail(count)}else{FileMode::Head(count)}
            }else if path.is_none()&&!t.starts_with('-'){path=Some(t)}
            else{return None}
            i+=1
        }
        return Some(ReadCommand::File(path?,mode))
    }
    if eq(first,"Select-String"){
        let(mut path,mut pattern,mut simple,mut case_sensitive)=(None,None,false,false);
        let mut i=0;
        while i<rest.len(){
            let t=rest[i];
            if eq(t,"-LiteralPath"){
                if path.is_some(){return None}i+=1;path=Some(*rest.get(i)?);
            }else if eq(t,"-Pattern"){
                if pattern.is_some(){return None}i+=1;pattern=Some(*rest.get(i)?);
            }else if eq(t,"-SimpleMatch"){
                if simple{return None}simple=true;
            }else if eq(t,"-CaseSensitive"){
                if case_sensitive{return None}case_sensitive=true;
            }else{return None}
            i+=1
        }
        if simple{return Some(ReadCommand::File(path?,FileMode::Find(pattern?,case_sensitive)))}
    }
    // A single specified PowerShell command or a historical safe alias only.
    None
}

pub(super) fn navigation(command:&str)->Option<(&str,Option<&str>)>{
    let (first,tail)=command.split_once(' ').unwrap_or((command,""));
    if !first.eq_ignore_ascii_case("Set-Location"){return None}
    let (part,following)=tail.split_once(';').map_or((tail,None),|(a,b)|(a,Some(b.trim())));
    let part=part.trim();
    let part=part.split_once(' ').filter(|(flag,_)|flag.eq_ignore_ascii_case("-LiteralPath")).map_or(part,|(_,path)|path.trim());
    Some((part,following))
}

pub(super) fn render(op:&ReadCommand<'_>,path:&str)->String{
    match op{
        ReadCommand::Pwd=>"Get-Location".into(),
        ReadCommand::List(_,recursive)=>format!("Get-ChildItem -LiteralPath \"{path}\"{}",if *recursive{" -Recurse"}else{""}),
        ReadCommand::FilteredList{pattern,files_only,modified,..}=>format!("Get-ChildItem -LiteralPath \"{path}\" -Filter \"{pattern}\"{}{}",if *files_only{" -File"}else{""},if *modified{" | Select-Object Name, LastWriteTime"}else{""}),
        ReadCommand::File(_,FileMode::All)=>format!("Get-Content -LiteralPath \"{path}\""),
        ReadCommand::File(_,FileMode::Head(n))=>format!("Get-Content -LiteralPath \"{path}\" -TotalCount {n}"),
        ReadCommand::File(_,FileMode::Tail(n))=>format!("Get-Content -LiteralPath \"{path}\" -Tail {n}"),
        ReadCommand::File(_,FileMode::Find(term,case_sensitive))=>format!("Select-String -LiteralPath \"{path}\" -Pattern \"{term}\" -SimpleMatch{}",if *case_sensitive{" -CaseSensitive"}else{""}),
        ReadCommand::Search(term,_,case_sensitive)=>format!("Get-ChildItem -LiteralPath \"{path}\" -Recurse -File | Select-String -Pattern \"{term}\" -SimpleMatch{}",if *case_sensitive{" -CaseSensitive"}else{""}),
        // Compatibility-only operations are still parsed by the Rust allowlist.
        _=>super::legacy_render(op,path),
    }
}
#[cfg(windows)]
pub(super) fn approve(root: &Path, command: &str) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    // No unattended approvals in the test build.
    if cfg!(any(test, feature = "web-fixtures")) {
        return false;
    }
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
    let question=wide(&format!("Разрешить один запуск команды с вашими правами? Команда может изменить файлы за пределами проекта и обращаться к сети.\n\nПапка: {}\n\nКоманда:\n{}\n\nВыполняйте только понятные вам команды.",root.display(),command));
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            question.as_ptr(),
            wide("Vera — подтверждение команды").as_ptr(),
            MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING | MB_SETFOREGROUND,
        ) == IDYES
    }
}


pub(super) fn run_approved(raw:&str,root:&Path,stop:&AtomicBool,confirm:impl FnOnce(&Path,&str)->bool)->ToolResult {
    let Some(exe)=std::env::var_os("SystemRoot").map(|s|PathBuf::from(s).join(r"System32\WindowsPowerShell\v1.0\powershell.exe")).filter(|p|p.is_file()) else {
        return ToolResult::error("shell_missing","Windows PowerShell недоступен.");
    };
    if stop.load(Ordering::Acquire){return ToolResult::error("cancelled","Отменено.")}
    if !confirm(root,&format!("{NAME}\n{raw}")){return ToolResult::error("denied","Команда отклонена.")}
    if stop.load(Ordering::Acquire){return ToolResult::error("cancelled","Отменено.")}
    use base64::Engine;
    // EncodedCommand causes CLIXML warnings on Windows PowerShell 5.1.
    // Keep a fixed bootstrap; only the already-confirmed command is decoded
    // after the Job gate releases. Base64 cannot alter the bootstrap syntax.
    let encoded=base64::engine::general_purpose::STANDARD.encode(raw.as_bytes());
    let script=format!("if ([Console]::OpenStandardInput().ReadByte() -ne 49) {{exit 125}}; [Console]::OutputEncoding=[Text.Encoding]::UTF8; $ErrorActionPreference='Stop'; $source=[Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{encoded}')); & ([ScriptBlock]::Create($source)); if ($LASTEXITCODE) {{exit $LASTEXITCODE}}");
    let mut cmd=Command::new(exe);
    cmd.current_dir(root).args(["-NoLogo","-NonInteractive","-NoProfile","-OutputFormat","Text","-Command",&script])
        .creation_flags(CREATE_NO_WINDOW).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    super::super::code::platform::gated(cmd,stop,24,true,|status,out,err|{
        let message=super::bounded(format!("exit={}\n{}{}",status.code().unwrap_or(-1),String::from_utf8_lossy(out),String::from_utf8_lossy(err)));
        if status.success(){ToolResult::ok(message)}
        else{let mut result=ToolResult::error("shell_failed",message);result.started=true;result}
    }).unwrap_or_else(|_|ToolResult::error("shell_start","Не удалось подтвердить выполнение команды."))
}
