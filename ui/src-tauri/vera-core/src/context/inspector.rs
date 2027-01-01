//! Inspect the packed application payload, not a reconstruction from the chat.
//! Raw text is bounded, process-local and available only by an exact session/epoch/step.
use super::{tokens, Layers, ModelMessage, Report};
use crate::TurnInput;
use serde::Serialize;
use serde_json::{json, Value};

const MAX_BYTES:usize=64*1024;
const MAX_PART_BYTES:usize=16*1024;
#[derive(Clone,Debug,Serialize)]
pub(crate) struct Fragment {
    id:String, group:&'static str, kind:&'static str, role:&'static str, source:String,
    tokens:usize, truncated:bool, available:bool,
}
#[derive(Default)]
pub(crate) struct Capture { texts:Vec<Option<(String,bool)>>, used:usize }
impl Capture {
    pub fn raw(&self,id:&str)->Option<Value>{
        let i=id.strip_prefix('f')?.parse::<usize>().ok()?;
        let (text,truncated)=self.texts.get(i)?.as_ref()?;
        Some(json!({"text":text,"truncated":truncated}))
    }
    fn add(&mut self, parts:&mut Vec<Fragment>, group:&'static str, kind:&'static str, role:&'static str, source:String, cost:usize, body:Option<&str>, cut:bool) {
        let i=self.texts.len();
        let limit=(MAX_BYTES-self.used).min(MAX_PART_BYTES);
        let mut truncated=cut;
        let retained=body.filter(|s| !s.is_empty() && limit>0).and_then(|s|{
            let mut end=limit.min(s.len());
            while !s.is_char_boundary(end){end-=1}
            let prefix=&s[..end];
            if masked(prefix) {return None}
            truncated|=end<s.len();
            self.used+=end;
            Some((prefix.to_owned(),truncated))
        });
        if body.is_some() && limit==0 {truncated=true}
        parts.push(Fragment{id:format!("f{i}"),group,kind,role,source,tokens:cost,truncated,available:retained.is_some()});
        self.texts.push(retained);
    }
}
/// Tool call arguments and observations may contain arbitrary credentials and are
/// never retained. Also withhold common secrets accidentally present in ordinary text.
fn masked(s:&str)->bool{
    static KEYS:std::sync::LazyLock<regex::Regex>=std::sync::LazyLock::new(||regex::Regex::new(
      r#"(?i)<(?:think|reasoning)>|-----BEGIN [^\n]{0,40}PRIVATE KEY|(?:\b(?:authorization|x-api-key|api[_-]?key|password|access[_-]?token|client[_-]?secret)["']?\s*[:=]\s*["']?[^\s"']{4,}|bearer\s+[a-z0-9._~+/\-=]{8,}|\b(?:sk-[a-z0-9_-]{12,}|gh[pousr]_[a-z0-9_]{12,}|github_pat_[a-z0-9_]{12,}|AKIA[A-Z0-9]{16}))"#
    ).unwrap());
    KEYS.is_match(s)
}
/// Rebuilt estimates contain only current on-disk/request-independent sources.
/// These ids have a separate namespace and never retrieve previous wire snapshots.
pub(super) fn preview(messages:&[ModelMessage<'_>],doc:Option<&crate::tools::project_rules::Document>,parts:&super::Parts,truncated:bool,chosen:Option<&str>)->(Vec<Fragment>,Option<Value>){
    let mut list=Vec::new();
    let mut selected=None;
    let mut add=|id:&str,group:&'static str,kind:&'static str,role:&'static str,source:&str,cost:usize,text:&str,mut cut:bool|{
        if text.is_empty()&&cost==0{return}
        cut|=text.is_empty();
        let mut end=text.len().min(MAX_PART_BYTES);
        while !text.is_char_boundary(end){end-=1}
        cut|=end<text.len();
        let body=&text[..end];
        let available=!body.is_empty()&&!masked(body);
        list.push(Fragment{id:id.into(),group,kind,role,source:source.into(),tokens:cost,truncated:cut,available});
        if available&&chosen==Some(id){selected=Some(json!({"text":body,"truncated":cut}))}
    };
    if let Some(base)=messages.first().and_then(ModelMessage::visible_text){
        // The known base is present even if the minimal estimate exceeded the window.
        add("p-system","system","system","system","Base prompt",tokens(base),base,false);
    }
    if let Some(d)=doc{
        add("p-rules","system","project_rules","user","AGENTS.md",tokens(&d.quoted()),&d.text,d.truncated);
    }
    // Render the rebuilt tail, rather than pretending old calls or images are
    // known. Preserve order and role; stop at the byte cap with a valid boundary.
    for (id,kind,role,cost,group) in [
        ("p-history","history","history",parts.history,"messages"),
        ("p-summary","summary","reference",parts.summary,"messages"),
        ("p-current","current","user",parts.current,"messages"),
    ]{
        let mut body=String::new();
        let mut clipped=kind=="history"&&truncated;
        let mut actual=0;
        for m in messages.iter().filter(|m|match kind {
            "history"=>m.historical,
            "summary"=>m.origin==Some("summary"),
            _=>m.role=="user"&&!m.historical&&m.origin.is_none()
        }){
            let Some(text)=m.visible_text()else{continue};
            let text=text.get(m.rules_bytes..).unwrap_or(text);
            if text.is_empty(){continue}
            // Include only real saved user/assistant content, not synthesized
            // protocol exchanges except the current verified checkpoint reference.
            if kind=="summary"&&m.role!="user"{continue}
            actual+=tokens(text);
            if masked(text){clipped=true;continue}
            let heading=format!("[{}]\n",m.role);
            let room=MAX_PART_BYTES.saturating_sub(body.len());
            if room<=heading.len()+2{clipped=true;continue}
            let mut end=(room-heading.len()-2).min(text.len());
            while !text.is_char_boundary(end){end-=1}
            body.push_str(&heading);body.push_str(&text[..end]);body.push_str("\n\n");
            clipped|=end<text.len();
        }
        let count=match kind {"current"=>actual,_=>cost};
        add(id,group,kind,role,match kind{"history"=>"Saved messages","summary"=>"Saved checkpoint / constraints",_=>"Pending user message"},count,&body,clipped);
    }
    (list,selected)
}

pub(super) fn capture(messages:&[ModelMessage<'_>],tools:&[Value],input:&TurnInput,report:&mut Report)->Capture{
    let mut snap=Capture::default();
    let mut parts=Vec::new();
    for (i,m) in messages.iter().enumerate(){
        let src=format!("messages[{i}]");
        let mut body=m.visible_text().unwrap_or("");
        if m.role=="system"{
            let spans=if body.starts_with(&*input.system) {
                m.layers.unwrap_or(&input.layers).spans
            } else {
                // Specialized generation (for instance an artifact draft) may replace the
                // base system prompt. Label the skill only if the exact selected fragment
                // is actually present in this wire message.
                let mut spans=Layers::default().spans;
                let (a,b)=input.layers.spans[1];
                if let Some(fragment)=input.system.get(a..b).filter(|s|!s.is_empty()){
                    if let Some(at)=body.find(fragment){spans[1]=(at,at+fragment.len());}
                }
                spans
            };
            let names=["core","skills","runtime","profile","skills"];
            let mut spans:Vec<_>=spans.into_iter().zip(names).filter(|((a,b),_)|a<b&&body.get(*a..*b).is_some()).collect();
            spans.sort_by_key(|s|s.0.0);
            let mut at=0;
            for ((a,b),kind) in spans {
                if a<at{continue}
                if a>at {let s=&body[at..a];snap.add(&mut parts,"system","system","system",src.clone(),tokens(s),Some(s),false);}
                let s=&body[a..b];
                let source=if kind=="skills" {
                    s.trim_start().lines().next().filter(|line|line.starts_with("Vera skill: @"))
                        .map_or_else(||src.clone(),|line|format!("{src} · {line}"))
                }else{src.clone()};
                snap.add(&mut parts,"system",kind,"system",source,tokens(s),Some(s),false);
                at=b;
            }
            if at<body.len(){let s=&body[at..];snap.add(&mut parts,"system","system","system",src,tokens(s),Some(s),false);}
            continue
        }
        if m.role=="tool" || m.tool_calls.is_some() || m.origin==Some("evidence"){
            snap.add(&mut parts,"messages","evidence",m.role,src,m.cost().0,None,false);
            continue
        }
        let kind=m.origin.unwrap_or(if m.historical {"history"}else{"current"});
        if let Some(rule)=body.get(..m.rules_bytes).filter(|r|!r.is_empty()) {
            snap.add(&mut parts,"system","project_rules",m.role,"AGENTS.md".into(),tokens(rule),Some(rule),input.project_rules.as_ref().is_some_and(|d|d.truncated));
            body=&body[m.rules_bytes..];
        }
        if let Some((before,excerpt,after))=m.excerpt.filter(|x|!x.is_empty()).and_then(|x|body.rsplit_once(x).map(|(a,b)|(a,x,b))) {
            for (s,k) in [(before,kind),(excerpt,"attachment"),(after,kind)] {if !s.is_empty(){snap.add(&mut parts,"messages",k,m.role,src.clone(),tokens(s),Some(s),false)}}
        }else if let Some(prefix)=m.project_prefix.filter(|&n|n>0).and_then(|n|body.get(..n)) {
            snap.add(&mut parts,"messages","project_memory",m.role,src.clone(),tokens(prefix),Some(prefix),false);
            let s=&body[prefix.len()..];
            if !s.is_empty(){snap.add(&mut parts,"messages",kind,m.role,src,tokens(s),Some(s),false)}
        }else if !body.is_empty(){
            snap.add(&mut parts,"messages",kind,m.role,src,tokens(body),Some(body),false);
        }
        if m.has_image(){snap.add(&mut parts,"messages","attachment",m.role,format!("messages[{i}].image_url"),1536,None,false);}
    }
    if !tools.is_empty(){
        if let Ok(s)=serde_json::to_string(tools){snap.add(&mut parts,"tools","tools","tools","tools[]".into(),tokens(&s),Some(&s),false);}
    }
    report.fragments=parts;
    snap
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn raw_is_bounded_unicode_and_sensitive_text_is_unavailable(){
        let mut c=Capture::default();let mut parts=Vec::new();
        let secret="authorization: Bearer synthetic-secret-not-for-display";
        c.add(&mut parts,"messages","current","user","messages[0]".into(),10,Some(secret),false);
        assert!(!parts[0].available && c.raw("f0").is_none());
        let huge="🚀".repeat(9000);for _ in 0..10{c.add(&mut parts,"messages","history","user","messages[1]".into(),10,Some(&huge),false);}
        assert!(c.used<=MAX_BYTES);
        let first=c.raw("f1").unwrap();
        assert!(first["truncated"].as_bool().unwrap());
        assert!(huge.starts_with(first["text"].as_str().unwrap()));
        assert!(c.raw("f10").is_none() && c.raw("../0").is_none());
    }
}
