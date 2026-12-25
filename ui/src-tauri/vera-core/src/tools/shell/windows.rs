use super::*;
use std::{os::windows::process::CommandExt,process::{Command,Stdio}};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

pub(super) const NAME: &str = "Windows PowerShell";
pub(super) const SYNTAX:&str="PowerShell: Get-Location; Get-ChildItem [-LiteralPath path] [-Recurse]; Set-Location path[; Get-ChildItem]; Get-Content -LiteralPath file [-TotalCount n|-Tail n]; Select-String -LiteralPath file -Pattern text -SimpleMatch; Get-ChildItem -LiteralPath dir -Recurse -File | Select-String -Pattern text -SimpleMatch.";
pub(super) const NAVIGATION_HINT:&str="Set-Location src, Set-Location .. (внутри проекта), Set-Location @/.";
pub(super) fn workflow(en:bool)->&'static str{if en{"Windows: shell uses PowerShell; CMD is the separate user console."}else{"Windows: shell использует PowerShell; CMD — отдельная консоль пользователя."}}

pub(super) fn parse(command:&str)->Option<ReadCommand<'_>> {
    // This specific native PowerShell search pipeline is interpreted as one
    // bounded Rust search. No other pipeline is accepted for unapproved reads.
    if let Some((left,right))=command.split_once(" | ") {
        let l=super::tokens(left)?;
        let r=super::tokens(right)?;
        let eq=|a:&str,b:&str|a.eq_ignore_ascii_case(b);
        if let ([g,lp,path,rec,file],[search,pat,term,simple])=(l.as_slice(),r.as_slice()) {
            if eq(g,"Get-ChildItem")&&eq(lp,"-LiteralPath")&&eq(rec,"-Recurse")&&eq(file,"-File")
                &&eq(search,"Select-String")&&eq(pat,"-Pattern")&&eq(simple,"-SimpleMatch") {
                return Some(ReadCommand::Search(term,path));
            }
        }
        return None;
    }
    let tokens=super::tokens(command)?;
    let (first,rest)=tokens.split_first()?;
    let eq=|a:&str,b:&str|a.eq_ignore_ascii_case(b);
    if eq(first,"Get-Location") && rest.is_empty(){return Some(ReadCommand::Pwd)}
    if eq(first,"Get-ChildItem"){
        let(mut path,mut recursive,mut seen_name)=(".",false,false);
        let mut has_path=false;
        let mut i=0;
        while i<rest.len(){
            let t=rest[i];
            if eq(t,"-LiteralPath"){
                if has_path{return None}
                i+=1;path=*rest.get(i)?;has_path=true;
            }else if eq(t,"-Recurse"){
                if recursive{return None}recursive=true;
            }else if eq(t,"-Name"){
                if seen_name{return None}seen_name=true;
            }else if !has_path&&!t.starts_with('-'){
                path=t;has_path=true;
            }else{return None}
            i+=1
        }
        return Some(ReadCommand::List(path,recursive))
    }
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
        let(mut path,mut pattern,mut simple)=(None,None,false);
        let mut i=0;
        while i<rest.len(){
            let t=rest[i];
            if eq(t,"-LiteralPath"){
                if path.is_some(){return None}i+=1;path=Some(*rest.get(i)?);
            }else if eq(t,"-Pattern"){
                if pattern.is_some(){return None}i+=1;pattern=Some(*rest.get(i)?);
            }else if eq(t,"-SimpleMatch"){
                if simple{return None}simple=true;
            }else{return None}
            i+=1
        }
        if simple{return Some(ReadCommand::File(path?,FileMode::Find(pattern?)))}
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
        ReadCommand::File(_,FileMode::All)=>format!("Get-Content -LiteralPath \"{path}\""),
        ReadCommand::File(_,FileMode::Head(n))=>format!("Get-Content -LiteralPath \"{path}\" -TotalCount {n}"),
        ReadCommand::File(_,FileMode::Tail(n))=>format!("Get-Content -LiteralPath \"{path}\" -Tail {n}"),
        ReadCommand::File(_,FileMode::Find(term))=>format!("Select-String -LiteralPath \"{path}\" -Pattern \"{term}\" -SimpleMatch"),
        ReadCommand::Search(term,_)=>format!("Get-ChildItem -LiteralPath \"{path}\" -Recurse -File | Select-String -Pattern \"{term}\" -SimpleMatch"),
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
