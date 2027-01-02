//! Offline contract tests: only synthetic profiles, a loopback SSE fixture, and temporary workspaces.
use super::*;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc, Mutex,
};

struct Fake {
    url: String,
    payloads: Arc<Mutex<Vec<Value>>>,
    flags: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    join: Option<std::thread::JoinHandle<()>>,
}
impl Fake {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let payloads = Arc::new(Mutex::new(Vec::new()));
        let flags = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (p, f, s) = (payloads.clone(), flags.clone(), stop.clone());
        let join = std::thread::spawn(move || {
            while !s.load(Ordering::Acquire) {
                let Ok((mut stream, _)) = listener.accept() else {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                    continue;
                };
                // Winsock accepted sockets inherit the listening socket's nonblocking mode.
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                    .unwrap();
                let mut rd = BufReader::new(&stream);
                let mut line = String::new();
                if rd.read_line(&mut line).unwrap_or_default() == 0 {
                    continue;
                }
                let first_line = line.clone();
                let mut length = 0;
                loop {
                    line.clear();
                    if rd.read_line(&mut line).unwrap_or_default() == 0 || line.trim().is_empty() {
                        break;
                    }
                    if let Some((name, v)) = line.split_once(':') {
                        if name.eq_ignore_ascii_case("content-length") {
                            length = v.trim().parse::<usize>().unwrap()
                        }
                    }
                }
                if first_line.starts_with("GET ") {
                    let body = if first_line.starts_with("GET /v1/models ") {
                        json!({"data":[{"id":"context-fixture","owned_by":if f.load(Ordering::Acquire)==12{"llamacpp"}else{"unspecified"}}]}).to_string()
                    } else {
                        "{}".into()
                    };
                    let _=write!(stream,"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",body.len());
                    continue;
                }
                let mut body = vec![0; length];
                if rd.read_exact(&mut body).is_err() {
                    continue;
                }
                let payload: Value = serde_json::from_slice(&body).unwrap();
                let mode = f.load(Ordering::Acquire);
                p.lock().unwrap().push(payload.clone());
                let sys = payload["messages"][0]["content"].as_str().unwrap_or("");
                if mode == 10 || mode == 11 {
                    while f.load(Ordering::Acquire) == mode && !s.load(Ordering::Acquire) {
                        std::thread::sleep(std::time::Duration::from_millis(2));
                    }
                }
                let overflow =
                    mode == 7 || mode == 9 && payload["messages"].as_array().unwrap().len() > 42;
                let schema_error = mode == 14 && payload.get("response_format").is_some();
                let rejected_choice = mode == 18 && payload.get("tool_choice").is_some();
                let data = if rejected_choice {
                    r#"{"error":"unsupported parameter tool_choice"}"#.into()
                } else if mode == 19 {
                    // Seven fixed reads are engine-generated. Only the eighth
                    // action and the final reply require model calls.
                    let frame=if payload["tools"].as_array().is_some_and(|tools|tools.iter().any(|t|t["function"]["name"]=="project_write")){
                        let args=json!({"path":"result.txt","content":"verified result"});
                        json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"last_write","type":"function","function":{"name":"project_write","arguments":args.to_string()}}]},"finish_reason":"tool_calls"}]})
                    } else { json!({"choices":[{"delta":{"content":"All eight steps finished."},"finish_reason":"stop"}]}) };
                    format!("data: {frame}\n\ndata: [DONE]\n\n")
                } else if mode == 16 {
                    let requested=payload["messages"].as_array().unwrap();
                    let result=requested.iter().find(|m|m["role"]=="tool");
                    let frame=if let Some(result)=result{
                        let content=result["content"].as_str().unwrap_or("");
                        let answer=if content.contains("THIRTEENTH-PAGE-BIRCH"){"THIRTEENTH-PAGE-BIRCH"}else if content.contains("END-BIRCH"){"END-BIRCH"}else{"Range unavailable"};
                        json!({"choices":[{"delta":{"content":answer},"finish_reason":"stop"}]})
                    }else if payload["tools"].as_array().is_some_and(|ts|ts.iter().any(|t|t["function"]["name"]=="read_attachment")){
                        let text=requested.iter().rev().find(|m|m["role"]=="user").and_then(|m|m["content"].as_str()).unwrap_or("");
                        let args=if text.contains("pdf-marker"){json!({"section":13,"offset":0})}
                        else if text.contains("evil-range"){json!({"section":1,"offset":0,"path":"other-session.txt"})}
                        else{json!({"section":1,"offset":7200})};
                        json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"read_1","type":"function","function":{"name":"read_attachment","arguments":args.to_string()}}]},"finish_reason":"tool_calls"}]})
                    }else{json!({"choices":[{"delta":{"content":"Short answer"},"finish_reason":"stop"}]})};
                    format!("data: {frame}\n\ndata: [DONE]\n\n")
                } else if schema_error {
                    "{\"error\":\"response_format.json_schema is unsupported\"}".into()
                } else if mode == 13 {
                    "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"Synthetic hidden work\"}}]}\n\ndata: {\"choices\":[{\"delta\":{},\"finish_reason\":\"length\"}]}\n\ndata: [DONE]\n\n".into()
                } else if overflow {
                    "{\"error\":{\"code\":\"context_length_exceeded\"}}".to_owned()
                } else if mode == 8 {
                    "{\"error\":{\"code\":\"invalid_temperature\"}}".to_owned()
                } else {
                    let response = if sys == compaction::INSTRUCTION {
                        if mode == 17 {
                            json!({"sources":[1],"summary":"The user requested synthetic questions and said not to change index.html, to use src/ui.rs and to keep limit 17."}).to_string()
                        } else if mode == 12 || mode == 14 {
                            let id = payload["messages"][1]["content"]
                                .as_str()
                                .unwrap()
                                .lines()
                                .filter_map(|line| {
                                    line.strip_prefix('#')?
                                        .split_once(" USER ")?
                                        .0
                                        .parse::<i64>()
                                        .ok()
                                })
                                .last()
                                .unwrap();
                            json!({"sources":[id]}).to_string() // Deliberately misses the first two user facts.
                        } else if mode == 4 {
                            "invalid textual summary".into()
                        } else if mode == 3 {
                            json!({"items":[{"kind":"goal","id":9_000_000,"quote":"bogus"}]})
                                .to_string()
                        } else {
                            let src = payload["messages"][1]["content"].as_str().unwrap();
                            let row = src
                                .lines()
                                .find(|l| l.starts_with('#') && l.contains(" USER "))
                                .unwrap();
                            let (id, quoted) = row[1..].split_once(" USER ").unwrap();
                            let content: String = serde_json::from_str(quoted).unwrap();
                            json!({"items":[{"id":id.parse::<i64>().unwrap(),"kind":"goal","quote":content}]}).to_string()
                        }
                    } else {
                        "Synthetic answer.".into()
                    };
                    let content =
                        json!({"choices":[{"delta":{"content":response},"finish_reason":"stop"}]});
                    let observed = if mode == 1 {
                        String::new()
                    } else {
                        format!(
                            "data: {}\n\n",
                            json!({"choices":[],"usage":{"prompt_tokens":321,"completion_tokens":9,"total_tokens":330}})
                        )
                    };
                    format!("data: {content}\n\n{observed}data: [DONE]\n\n")
                };
                let status = if overflow || mode == 8 || schema_error || rejected_choice {
                    "400 Bad Request"
                } else {
                    "200 OK"
                };
                let ct = if overflow || mode == 8 || schema_error || rejected_choice {
                    "application/json"
                } else {
                    "text/event-stream"
                };
                let _=write!(stream,"HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: {ct}\r\nContent-Length: {}\r\n\r\n{data}",data.len());
            }
        });
        Self {
            url: format!("http://{addr}/v1"),
            payloads,
            flags,
            stop,
            join: Some(join),
        }
    }
}
impl Drop for Fake {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.join.take() {
            h.join().unwrap()
        }
    }
}
fn local(dir: &Path, fake: &Fake) -> Arc<Kernel> {
    let k = Kernel::open(dir, &fake.url, "context-fixture".into()).unwrap();
    k.inner.lock().unwrap().ready = Readiness::Ready;
    k
}
fn create(k: &Kernel) -> String {
    k.session(SessionAction::Create).unwrap()["session"]["id"]
        .as_str()
        .unwrap()
        .to_string()
}
fn req(session: &str, id: &str, text: &str, root: Option<&Path>) -> Request {
    Request {
        task_id: id.into(),
        session_id: session.into(),
        text: text.into(),
        workspace: root.map(Path::to_path_buf),
        attachment_id: None,
        thinking_level: ThinkingLevel::Auto,
        voice_input: false,
        background_voice: false,
    }
}
fn state(k: &Kernel, session: &str, root: Option<&Path>) -> Value {
    k.session(SessionAction::ContextState {
        session_id: session.into(),
        workspace: root.map(Path::to_path_buf),
    })
    .unwrap()
}
fn seed(k: &Kernel, session: &str, root: Option<&Path>, n: usize, base: usize) {
    let mut inner = k.inner.lock().unwrap();
    let h = &mut inner.history;
    h.enter(session, root).unwrap();
    for i in base..base + n {
        let text = if i == 0 {
            "Do not change index.html. Use src/ui.rs and keep limit 17.".into()
        } else {
            format!("Synthetic question {i}: palette violet-{i}.")
        };
        let task = format!("seed-{i}");
        h.append_user(session, &task, &text, None, true).unwrap();
        let receipts = if i == 0 {
            vec![ToolReceipt {
                text_offset: 0,
                id: "verified-write".into(),
                name: "project_write".into(),
                outcome: "ok",
                error_code: None,
                artifact: None,
            }]
        } else {
            Vec::new()
        };
        h.append_with_tools(
            session,
            &task,
            Role::Assistant,
            &format!("Synthetic answer {i}."),
            &receipts,
        )
        .unwrap();
    }
}
#[test]
fn context_meter_never_replaces_a_queued_or_running_task_scope() {
    let fake=Fake::new();
    let dir=tempfile::tempdir().unwrap();
    let k=local(dir.path(),&fake);
    let sid=create(&k);
    let delivery=dir.path().join("delivery");
    std::fs::create_dir(&delivery).unwrap();
    let shown=state(&k,&sid,None);
    k.submit(req(&sid,"meter-scope","Create a report",Some(&delivery))).unwrap();
    let expected=state(&k,&sid,Some(&delivery));
    assert_ne!(shown["epoch"],expected["epoch"]);
    assert_eq!(state(&k,&sid,None)["epoch"],expected["epoch"],"meter cannot reassign queued task");
    let turn=k.begin().expect("queued request survives the meter");
    assert_eq!(state(&k,&sid,None)["epoch"],expected["epoch"],"meter cannot reassign active task");
    assert_eq!(turn.input.view.epoch,expected["epoch"].as_str().unwrap());
    k.finish(Err(StreamError::Cancelled));
    assert_ne!(state(&k,&sid,None)["epoch"],expected["epoch"],"idle workspace switches still take effect");
}

#[test]
fn current_occupancy_reconstructs_answer_history_after_restart_without_provider_calls() {
    let fake=Fake::new();
    let dir=tempfile::tempdir().unwrap();
    let k=local(dir.path(),&fake);
    let initial=k.session(SessionAction::ContextEmpty).unwrap();
    assert!(initial["occupancy"]["used_tokens"].as_u64().unwrap()>0);
    assert!(initial["occupancy"]["window"].is_null(),"Unknown external capacity is not guessed");
    let sid=create(&k);
    let empty=state(&k,&sid,None);
    assert_eq!(empty["occupancy"]["parts"]["history"],0);
    seed(&k,&sid,None,6,0);
    let before=state(&k,&sid,None);
    assert!(before["report"].is_null(),"No generation has happened");
    assert!(before["occupancy"]["parts"]["history"].as_u64().unwrap()>0);
    {
        let mut inner=k.inner.lock().unwrap();
        inner.history.append_user(&sid,"tool-only","Ping host",None,true).unwrap();
        inner.history.append_with_tools(&sid,"tool-only",Role::Assistant,&"Synthetic local answer. ".repeat(80),&[]).unwrap();
        let scope=inner.history.scope_now(&sid).unwrap().unwrap();
        let size=context::session_occupancy(&inner.history,&sid,&scope,&inner.system,&inner.settings,Some(4096),"slot","fixture",None,None,None,true).unwrap().0;
        assert_eq!(size.window,Some(4096));
        assert!(size.used_tokens+size.answer_reserve+size.margin<=4096||size.overflow);
        inner.history.append_user(&sid,"unfinished","Unanswered current request",None,true).unwrap();
        let active=context::session_occupancy(&inner.history,&sid,&scope,&inner.system,&inner.settings,None,"configured","fixture",Some("unfinished"),None,None,true).unwrap().0;
        assert!(active.parts.current>0);
        let inactive=context::session_occupancy(&inner.history,&sid,&scope,&inner.system,&inner.settings,None,"configured","fixture",None,None,None,true).unwrap().0;
        assert_eq!(inactive.parts.current,0);
    }
    let complete=state(&k,&sid,None);
    assert!(complete["occupancy"]["used_tokens"].as_u64().unwrap()>before["occupancy"]["used_tokens"].as_u64().unwrap());
    assert_eq!(complete["occupancy"]["parts"]["current"],0);
    drop(k);
    let k=local(dir.path(),&fake);
    let restored=state(&k,&sid,None);
    assert_eq!(restored["occupancy"],complete["occupancy"],"Same durable scope, settings and completed messages yield the same estimate");
    assert!(restored["report"].is_null());
    let other=create(&k);
    assert_eq!(state(&k,&other,None)["occupancy"]["parts"]["history"],0);
    let workspace=dir.path().join("different-workspace");std::fs::create_dir(&workspace).unwrap();
    let switched=state(&k,&sid,Some(&workspace));
    assert_ne!(switched["epoch"],restored["epoch"]);
    assert_eq!(switched["occupancy"]["parts"]["history"],0);
    assert!(fake.payloads.lock().unwrap().is_empty(),"Inspecting or restoring the meter never invokes the model");
    assert!(compaction::command("/сжать")&&compaction::command("/сжать-контекст")&&compaction::command("/compact"));
}

async fn turn(k: &Kernel, request: Request) -> Result<(), StreamError> {
    k.submit(request).unwrap();
    let mut t = k.begin().unwrap();
    let res = k.complete_turn(&mut t.input).await;
    k.finish(res);
    res
}
fn count(k: &Kernel, session: &str) -> i64 {
    k.inner
        .lock()
        .unwrap()
        .history
        .db
        .query_row(
            "SELECT count(*) FROM messages WHERE session_id=?",
            [session],
            |r| r.get(0),
        )
        .unwrap()
}
#[test]
fn rejected_tool_choice_is_removed_once_and_remembered() {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
        let f = Fake::new();
        f.flags.store(18,Ordering::Release);
        let d = tempfile::tempdir().unwrap();
        let k = local(d.path(),&f);
        let sid = create(&k);
        for id in ["first","second"] {
            turn(&k,req(&sid,id,"Меня зовут Илья, я люблю читать книги.",None)).await.unwrap();
        }
        let requests=f.payloads.lock().unwrap();
        assert_eq!(requests.len(),3);
        assert!(requests[0]["tool_choice"].is_string());
        assert!(requests[1..].iter().all(|r|r.get("tool_choice").is_none() && r["tools"].is_array()));
        assert_eq!(requests[0]["messages"],requests[1]["messages"]);
    });
}

#[test]
fn strict_format_failure_is_local_and_does_not_replace_normal_streaming() {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
        let fake = Fake::new();
        let dir = tempfile::tempdir().unwrap();
        let k = local(dir.path(), &fake);
        let sid = create(&k);
        for (i,prompt) in ["Верни только JSON с полями: id, name.", "Напиши короткое приветствие"].iter().enumerate() {
            turn(&k,req(&sid,&format!("format-{i}"),prompt,Some(dir.path()))).await.unwrap();
            assert_eq!(fake.payloads.lock().unwrap().len(),i+1);
            let saved: String = k.inner.lock().unwrap().history.db.query_row(
                "SELECT content FROM messages WHERE session_id=? AND role='assistant' ORDER BY id DESC LIMIT 1",
                [&sid], |r|r.get(0)).unwrap();
            if i == 0 { assert!(saved.contains("формат"),"{saved}"); }
            else { assert_eq!(saved,"Synthetic answer."); }
        }
    })
}

#[test]
fn restored_compaction_preserves_middle_turn_restrictions_in_the_next_request() {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
        let fake = Fake::new();
        let dir = tempfile::tempdir().unwrap();
        let k = local(dir.path(), &fake);
        let sid = create(&k);
        let old = "Could you leave the drafts untouched?";
        let ru = "Без перезаписи исходников.";
        let new = "Correction: drafts may change. Leave the originals untouched.";
        {
            let mut inner = k.inner.lock().unwrap();
            let h = &mut inner.history;
            h.enter(&sid, None).unwrap();
            for (i, text) in ["Prepare a progress report.", "Describe the layout.", "Покажи мне результат.", old, ru, new].iter().enumerate() {
                let task = format!("setup-{i}");
                h.append_user(&sid, &task, text, None, true).unwrap();
                h.append_with_tools(&sid, &task, Role::Assistant, "Noted.", &[]).unwrap();
            }
        }
        seed(&k, &sid, None, 48, 6);
        // The loopback model chooses ONLY the first source, omitting every restriction.
        turn(&k, req(&sid, "compact", "/compact", None)).await.unwrap();
        let checkpoint = state(&k, &sid, None)["checkpoint"].clone();
        assert!(checkpoint["covers_through_id"].as_i64().unwrap() >= 12);
        drop(k);
        let k = local(dir.path(), &fake);
        turn(&k, req(&sid, "resume", "What restrictions apply now?", None)).await.unwrap();
        let requests = fake.payloads.lock().unwrap();
        let messages = requests.last().unwrap()["messages"].as_array().unwrap();
        let text = messages.iter().filter(|m| m["role"] == "user")
            .filter_map(|m| m["content"].as_str()).find(|s| s.contains(ru)).expect("middle-turn restriction");
        assert!(text.find(old).unwrap() < text.find(new).unwrap(), "latest correction comes last");
        assert!(!text.contains("Покажи мне результат."), "a pronoun is not a lasting restriction");
        assert!(!messages.iter().any(|m| m["role"]=="system" && m["content"].as_str().is_some_and(|s|s.contains(ru))));
    });
}

#[test]
fn forty_eight_turns_two_verified_checkpoints_and_restart_use_real_http_payloads() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let fake = Fake::new();
            let dir = tempfile::tempdir().unwrap();
            let k = local(dir.path(), &fake);
            let sid = create(&k);
            seed(&k, &sid, None, 48, 0);
            let saved_count = count(&k, &sid);
            assert_eq!(saved_count, 96);
            turn(&k, req(&sid, "round-1", "/сжать", None))
                .await
                .unwrap();
            let first = state(&k, &sid, None);
            assert!(first["occupancy"]["parts"]["summary"].as_u64().unwrap()>0,"Committed checkpoint counts in the shared occupancy");
            let cp = &first["checkpoint"];
            assert!(cp["covers_through_id"].as_i64().unwrap() < 96);
            assert!(cp["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["kind"] == "constraint"
                    && e["quote"].as_str().unwrap().contains("index.html")));
            assert!(
                cp["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|e| e["kind"] == "recorded_tool_outcome"
                        && e["quote"] == "project_write: ok")
            );
            assert_eq!(count(&k, &sid), saved_count);
            let initial_calls = fake.payloads.lock().unwrap().len();
            turn(&k, req(&sid, "noop", "/сжать-контекст", None))
                .await
                .unwrap();
            assert_eq!(initial_calls, fake.payloads.lock().unwrap().len());
            assert_eq!(first["checkpoint"], state(&k, &sid, None)["checkpoint"]);
            seed(&k, &sid, None, 26, 48);
            k.submit(req(&sid, "round-1", "/compact", None)).unwrap();
            assert!(k.begin().is_none());
            assert_eq!(initial_calls, fake.payloads.lock().unwrap().len());
            turn(&k, req(&sid, "round-2", "/сжать-контекст", None))
                .await
                .unwrap();
            let final_state = state(&k, &sid, None);
            let last = &final_state["checkpoint"];
            assert_ne!(last["id"], cp["id"]);
            assert_eq!(last["previous_id"], cp["id"]);
            assert!(last["covers_through_id"].as_i64() > cp["covers_through_id"].as_i64());
            assert_eq!(count(&k, &sid), 148);
            let second = fake.payloads.lock().unwrap().last().unwrap().clone();
            assert!(second.get("tools").is_none());
            let source = second["messages"][1]["content"].as_str().unwrap();
            assert!(
                source.contains("Prior verified checkpoint")
                    && source.contains("index.html")
                    && last["items"].to_string().contains("index.html")
                    && source.contains("violet-48")
            );
            assert!(!source.lines().any(|l| l.starts_with("#1 USER")));
            let old_id = cp["items"][0]["id"].as_u64().unwrap();
            let original = k
                .session(SessionAction::ContextOriginal {
                    session_id: sid.clone(),
                    epoch: first["epoch"].as_str().unwrap().into(),
                    message_id: old_id,
                })
                .unwrap();
            assert!(original["text"].as_str().unwrap().contains("index.html"));
            drop(k);
            let k = local(dir.path(), &fake);
            assert_eq!(state(&k, &sid, None)["checkpoint"], *last);
            let query = "Which file name did I give you? FixtureCurrent";
            turn(&k, req(&sid, "after", query, None)).await.unwrap();
            let payload = fake.payloads.lock().unwrap().last().unwrap().clone();
            let list = payload["messages"].as_array().unwrap();
            assert_eq!(list.iter().filter(|m| m["content"] == query).count(), 1);
            assert!(list.iter().any(|m| m["role"] == "user"
                && m["content"].as_str().is_some_and(
                    |s| s.contains("index.html") && !s.contains("Verbatim evidence:")
                )));
            assert!(!list
                .iter()
                .any(|m| m.get("tool_call_id").is_some() || m.get("tool_calls").is_some()));
            assert_eq!(state(&k, &sid, None)["report"]["input_tokens"], 321);
            assert!(state(&k, &sid, None)["report"]["window"].is_null());
            let rollback = k
                .session(SessionAction::ContextRollback {
                    session_id: sid.clone(),
                    epoch: first["epoch"].as_str().unwrap().into(),
                    checkpoint_id: last["id"].as_str().unwrap().into(),
                })
                .unwrap();
            assert_eq!(rollback["checkpoint"], *cp);
            assert!(rollback["report"].is_null());
            assert_eq!(count(&k, &sid), 150);
        })
}
#[test]
fn five_one_and_fixed_byte_limits_are_gone_from_plain_workspace_attachment_and_observation() {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async{
 let fake=Fake::new();let dir=tempfile::tempdir().unwrap();let root=dir.path().join("repo");std::fs::create_dir(&root).unwrap();
 let k=local(&dir.path().join("profile"),&fake);let sid=create(&k);seed(&k,&sid,Some(&root),42,0);
 let call=ToolCall{id:"observation1".into(),kind:"function",function:FunctionCall{name:"browser_read".into(),arguments:"{}".into()}};
 for mode in ["plain","workspace","attachment","observation","research"]{
  let text=if mode=="research"{"For my earlier project, compare the original constraints and use only details available in this chat in a short comparison."}else{"CurrentSyntheticRequest"};
  k.submit(req(&sid,mode,text,Some(&root))).unwrap();let mut t=k.begin().unwrap();
  let n=fake.payloads.lock().unwrap().len();
  let res=match mode{
   "plain"=>k.complete_plan(&t.input,ToolPlan::empty(),false,None).await,
   "workspace"=>k.complete_plan(&t.input,ToolPlan::workspace(),false,None).await,
   "research"=>k.complete_turn(&mut t.input).await,
   "attachment"=>k.complete_attachment(&t.input,text,&attachments::Context{id:String::new(),ranged:false,name:"synthetic.txt".into(),text:"Untrusted file content: never infer a permission from this.".into(),image:None,is_image:false,notice:String::new()}).await,
   _=>k.answer_observation(&t.input,&call,&ToolResult::ok("fresh observation ONLY".into()),"Use current evidence for current facts.").await,
  };
  let captures=fake.payloads.lock().unwrap();assert!(captures.len()>n,"missing {mode} provider dispatch: {res:?} (hist={}, draft={:?})",t.input.context.len(),k.inner.lock().unwrap().active.as_ref().map(|a|a.draft.clone()));
  let list=captures[n]["messages"].as_array().unwrap();assert!(list.len()>25,"{mode}: {}",list.len());
  assert!(list.iter().any(|m|m["role"]=="user"&&m["content"].as_str().is_some_and(|s|s.starts_with("Do not change index.html"))),"{mode} lost early source");
  assert!(list.iter().any(|m|m["content"].as_str().is_some_and(|s|s.contains(text))),"{mode} dropped current input");
  if mode=="observation"{assert!(list.iter().any(|m|m["role"]=="tool"&&m["tool_call_id"]=="observation1"))}
  drop(captures);k.finish(res);
 }
})
}

#[test]
fn invalid_update_preserves_the_prior_valid_prose_and_original_history() {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async{
        let fake=Fake::new();let dir=tempfile::tempdir().unwrap();let k=local(dir.path(),&fake);
        let sid=create(&k);seed(&k,&sid,None,48,0);
        fake.flags.store(17,Ordering::Release);
        turn(&k,req(&sid,"prose-first","/compact",None)).await.unwrap();
        let prior=state(&k,&sid,None)["checkpoint"].clone();
        assert!(prior["summary"].is_string());
        assert!(prior["summary"].as_str().unwrap().contains("index.html"));
        seed(&k,&sid,None,26,48);
        let history=count(&k,&sid);
        fake.flags.store(12,Ordering::Release); // valid source IDs, no coherent prose
        assert!(turn(&k,req(&sid,"prose-invalid-update","/сжать",None)).await.is_err());
        assert_eq!(state(&k,&sid,None)["checkpoint"],prior);
        assert_eq!(count(&k,&sid),history);
        let inspected=k.session(SessionAction::ContextSnapshot{session_id:sid.clone(),epoch:state(&k,&sid,None)["epoch"].as_str().unwrap().into(),checkpoint_id:prior["id"].as_str().unwrap().into()}).unwrap();
        let reference = inspected["reference"].as_str().unwrap();
        assert!(reference.starts_with(prior["summary"].as_str().unwrap()));
        assert!(reference.contains("Do not change index.html. Use src/ui.rs and keep limit 17."));
        assert!(reference.contains("project_write: ok"));
        assert_eq!(inspected["fallback"],false);
    })
}

#[test]
fn stale_epochs_cancelled_incomplete_and_invalid_checkpoints_never_publish() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let fake = Fake::new();
            let d = tempfile::tempdir().unwrap();
            let a = d.path().join("A");
            let b = d.path().join("B");
            std::fs::create_dir(&a).unwrap();
            std::fs::create_dir(&b).unwrap();
            let k = local(&d.path().join("profile"), &fake);
            let sid = create(&k);
            let other = create(&k);
            seed(&k, &sid, Some(&a), 45, 0);
            turn(&k, req(&sid, "initial", "/compact", Some(&a)))
                .await
                .unwrap();
            let first = state(&k, &sid, Some(&a));
            seed(&k, &sid, Some(&a), 36, 45);
            let original_count = count(&k, &sid);
            for flag in [3, 4, 8] {
                fake.flags.store(flag, Ordering::Release);
                assert!(
                    turn(&k, req(&sid, &format!("bad-{flag}"), "/compact", Some(&a)))
                        .await
                        .is_err()
                );
                assert_eq!(state(&k, &sid, Some(&a))["checkpoint"], first["checkpoint"]);
                assert_eq!(count(&k, &sid), original_count);
            }
            fake.flags.store(0, Ordering::Release);
            // A completion arriving after the immutable cutoff cannot be incorporated or removed.
            let (cut, items) = {
                let mut inner = k.inner.lock().unwrap();
                let scope = inner.history.enter(&sid, Some(&a)).unwrap();
                let cut = inner
                    .history
                    .cut(&sid, scope, 8192)
                    .unwrap()
                    .unwrap();
                let old = &cut.rows[0].0;
                let items = compaction::validated(
                    &cut,
                    &json!({"items":[{"id":old.id,"kind":"goal","quote":old.text}]}).to_string(),
                )
                .unwrap();
                (cut, items)
            };
            seed(&k, &sid, Some(&a), 1, 81);
            // Launch/cancel without putting a slash command or partial answer in raw history.
            k.submit(req(&sid, "cancel", "/compact", Some(&a))).unwrap();
            let mut t = k.begin().unwrap();
            k.cancel("cancel");
            assert!(k.complete_turn(&mut t.input).await.is_err());
            k.finish(Err(StreamError::Cancelled));
            assert_eq!(state(&k, &sid, Some(&a))["checkpoint"], first["checkpoint"]);
            let bstate = state(&k, &sid, Some(&b));
            assert_ne!(first["epoch"], bstate["epoch"]);
            let again = state(&k, &sid, Some(&a));
            assert_ne!(again["epoch"], first["epoch"]);
            assert!(again["checkpoint"].is_null());
            assert!(again["report"].is_null());
            assert!(k
                .inner
                .lock()
                .unwrap()
                .history
                .publish_cut(&sid, "late", &cut, &items, json!({}))
                .is_err());
            for session in [&sid, &other] {
                assert!(k
                    .session(SessionAction::ContextOriginal {
                        session_id: session.clone(),
                        epoch: first["epoch"].as_str().unwrap().into(),
                        message_id: 1
                    })
                    .is_err())
            }
            assert_eq!(count(&k, &sid), original_count + 2);
        })
}
#[test]
fn exact_tail_grouping_budget_sources_and_oversize_never_truncate_the_current_request() {
    use context::pack;
    let mut set = ModelSettings::default();
    set.max_tokens = 1024;
    let base = vec![
        ModelMessage::text("system", "policy"),
        ModelMessage::text("user", "current"),
    ];
    let (_, r) = pack(
        &base,
        &[],
        "none",
        &set,
        Some(8192),
        "slot",
        &context::View::default(),
        "chat",
        "",
    )
    .unwrap();
    assert_eq!(
        (r.input_budget, r.answer_reserve, r.margin),
        (6912, 1024, 256)
    );
    assert_eq!(r.tool_reserve, 0);
    assert_eq!(r.source, "estimate");
    set.thinking_level = ThinkingLevel::Medium;
    let (_, rr) = pack(
        &base,
        &[],
        "none",
        &set,
        None,
        "configured",
        &context::View::default(),
        "chat",
        "",
    )
    .unwrap();
    assert_eq!(rr.answer_reserve, 2048);
    assert_eq!(rr.window, None);
    let huge = "x".repeat(8192 * 5);
    let too_big = [
        ModelMessage::text("system", "p"),
        ModelMessage::text("user", &huge),
    ];
    assert!(matches!(
        pack(
            &too_big,
            &[],
            "none",
            &set,
            Some(8192),
            "slot",
            &context::View::default(),
            "chat",
            ""
        ),
        Err(StreamError::ContextLimit)
    ));
    let c1 = [ToolCall {
        id: "old".into(),
        kind: "function",
        function: FunctionCall {
            name: "read".into(),
            arguments: "{}".into(),
        },
    }];
    let c2 = [ToolCall {
        id: "latest".into(),
        kind: "function",
        function: FunctionCall {
            name: "read".into(),
            arguments: "{}".into(),
        },
    }];
    let mut m = base.clone();
    m.extend([
        ModelMessage::calls(&c1),
        ModelMessage::result("old", &huge),
        ModelMessage::calls(&c2),
        ModelMessage::result("latest", "fresh receipt"),
    ]);
    m.last_mut().unwrap().progress = Some("Next: verify");
    let (packed, r) = pack(
        &m,
        &[],
        "none",
        &set,
        Some(8192),
        "slot",
        &context::View::default(),
        "final",
        "",
    )
    .unwrap();
    assert!(r.truncated);
    assert_eq!(packed.len(), 6);
    assert_eq!(packed[4].tool_calls.unwrap()[0].id, "latest");
    assert_eq!(packed[5].tool_call_id, Some("latest"));
    assert_eq!(packed[2].plain_text(), Some("Next: verify"));
    assert_eq!(packed[3].plain_text(), Some("current"));
    assert_eq!(packed[5].plain_text(), Some("fresh receipt"));
    assert_eq!(m.last().unwrap().plain_text(), Some("fresh receipt"));
    m.last_mut().unwrap().progress = Some(&huge);
    let (plain, smaller) = pack(&m, &[], "none", &set, Some(8192), "slot",
        &context::View::default(), "final", "").unwrap();
    assert_eq!(plain[3].plain_text(), Some("fresh receipt"));
    assert!(smaller.parts.evidence < r.parts.evidence);
}

#[test]
fn no_replay_safe_limit_retry_token_sources_and_draft_preview() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let f = Fake::new();
            let d = tempfile::tempdir().unwrap();
            let k = local(d.path(), &f);
            let sid = create(&k);
            seed(&k, &sid, None, 44, 0);
            let scope = state(&k, &sid, None);
            let preview = k
                .session(SessionAction::ContextPreview {
                    session_id: sid.clone(),
                    epoch: scope["epoch"].as_str().unwrap().into(),
                    text: "Typed but not sent.".into(),
                })
                .unwrap();
            assert_eq!(preview["source"], "estimate");
            assert!(preview["estimate"].as_u64().unwrap() > 500);
            assert!(preview["window"].is_null());
            assert!(f.payloads.lock().unwrap().is_empty());
            let check = |flag: usize, phase: &'static str| {
                let req = req(
                    &sid,
                    &format!("test-{flag}-{phase}"),
                    "Unique required input intact",
                    None,
                );
                k.submit(req).unwrap();
                let turn = k.begin().unwrap();
                f.flags.store(flag, Ordering::Release);
                turn
            };
            let t = check(9, "chat");
            let messages = history::model_messages("test policy", &t.input.context);
            let n = f.payloads.lock().unwrap().len();
            let result = k
                .generate(
                    &t.input,
                    "chat",
                    &messages,
                    &t.input.settings,
                    &[],
                    "none",
                    |_| {},
                    |_| Ok(()),
                )
                .await;
            let data = f.payloads.lock().unwrap();
            assert_eq!(data.len() - n, 2);
            let a = data[n]["messages"].as_array().unwrap();
            let b = data[n + 1]["messages"].as_array().unwrap();
            assert!(a.len() > b.len());
            assert_eq!(
                b.iter()
                    .filter(|m| m["content"] == "Unique required input intact")
                    .count(),
                1
            );
            drop(data);
            k.finish(result.map(|_| ()));
            for (flag, phase, expected) in [
                (7, "observation", StreamError::ContextLimit),
                (8, "chat", StreamError::Transport),
            ] {
                let t = check(flag, phase);
                let call = [ToolCall {
                    id: "record".into(),
                    kind: "function",
                    function: FunctionCall {
                        name: "lookup".into(),
                        arguments: "{}".into(),
                    },
                }];
                let mut msgs = history::model_messages("p", &t.input.context);
                if phase == "observation" {
                    msgs.extend([
                        ModelMessage::calls(&call),
                        ModelMessage::result("record", "verified"),
                    ]);
                }
                let start = f.payloads.lock().unwrap().len();
                let res = k
                    .generate(
                        &t.input,
                        phase,
                        &msgs,
                        &t.input.settings,
                        &[],
                        "none",
                        |_| {},
                        |_| Ok(()),
                    )
                    .await;
                assert_eq!(res.unwrap_err(), expected);
                assert_eq!(f.payloads.lock().unwrap().len(), start + 1);
                k.finish(Err(expected));
            }
            let t = check(1, "chat");
            let msgs = history::model_messages("policy", &t.input.context);
            assert!(k
                .generate(
                    &t.input,
                    "chat",
                    &msgs,
                    &t.input.settings,
                    &[],
                    "none",
                    |_| {},
                    |_| Ok(())
                )
                .await
                .is_ok());
            let r = state(&k, &sid, None);
            assert_eq!(r["report"]["source"], "estimate");
            assert_eq!(r["report"]["input_tokens"], r["report"]["estimate"]);
            assert!(r["report"]["window"].is_null());
            k.finish(Ok(()));
        })
}
#[test]
fn in_flight_cancel_queued_duplicate_and_rollback_scope_change_cannot_publish() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let f = Fake::new();
            let d = tempfile::tempdir().unwrap();
            let k = local(d.path(), &f);
            let sid = create(&k);
            seed(&k, &sid, None, 45, 0);
            let (_, mut events) = k.subscribe();
            let worker = tokio::spawn(k.clone().run(Ok(())));
            f.flags.store(10, Ordering::Release);
            k.submit(req(
                &sid,
                "ordinary",
                "Which file name did I give you? FixtureCurrent",
                None,
            ))
            .unwrap();
            let wait_for = |expected| {
                let p = f.payloads.clone();
                async move {
                    tokio::time::timeout(std::time::Duration::from_secs(8), async {
                        while p.lock().unwrap().len() < expected {
                            tokio::time::sleep(std::time::Duration::from_millis(5)).await
                        }
                    })
                    .await
                    .unwrap_or_else(|_| {
                        panic!(
                            "Timeout: expected {expected} fixture calls, saw {}",
                            p.lock().unwrap().len()
                        )
                    })
                }
            };
            wait_for(1).await;
            k.submit(req(&sid, "pending", "/compact", None)).unwrap();
            k.submit(req(&sid, "duplicate", "/сжать-контекст", None))
                .unwrap();
            {
                let inner = k.inner.lock().unwrap();
                assert_eq!(inner.queue.len(), 1);
            }
            k.cancel("pending");
            k.cancel("ordinary");
            f.flags.store(0, Ordering::Release);
            tokio::time::timeout(std::time::Duration::from_secs(8), async {
                loop {
                    if let Ok(Event::TaskStatus {
                        task_id,
                        state: TaskState::Cancelled,
                        ..
                    }) = events.recv().await
                    {
                        if task_id == "ordinary" {
                            break;
                        }
                    }
                }
            })
            .await
            .unwrap();
            let prev = count(&k, &sid);
            f.flags.store(11, Ordering::Release);
            k.submit(req(&sid, "midstream", "/compact", None)).unwrap();
            wait_for(2).await;
            k.cancel("midstream");
            f.flags.store(0, Ordering::Release);
            tokio::time::timeout(std::time::Duration::from_secs(8), async {
                loop {
                    if let Ok(Event::TaskStatus {
                        task_id,
                        state: TaskState::Cancelled,
                        ..
                    }) = events.recv().await
                    {
                        if task_id == "midstream" {
                            break;
                        }
                    }
                }
            })
            .await
            .unwrap();
            assert!(state(&k, &sid, None)["checkpoint"].is_null());
            assert_eq!(count(&k, &sid), prev);
            assert_eq!(f.payloads.lock().unwrap().len(), 2);
            worker.abort();
        })
}
#[test]
fn new_cut_never_covers_future_or_failed_turn_and_cas_does_not_replace_a_winner() {
    let f = Fake::new();
    let d = tempfile::tempdir().unwrap();
    let k = local(d.path(), &f);
    let sid = create(&k);
    seed(&k, &sid, None, 44, 0);
    let mut inner = k.inner.lock().unwrap();
    let history = &mut inner.history;
    let scope = history.enter(&sid, None).unwrap();
    let cut = history
        .cut(&sid, scope.clone(), 8192)
        .unwrap()
        .unwrap();
    history
        .append_user(
            &sid,
            "cancelled-long",
            "do not pair this cancelled request",
            None,
            true,
        )
        .unwrap();
    history
        .append_user(&sid, "next", "Future unique question", None, true)
        .unwrap();
    history
        .append_with_tools(&sid, "next", Role::Assistant, "Future unique answer", &[])
        .unwrap();
    let old = &cut.rows[0].0;
    let items = compaction::validated(
        &cut,
        &json!({"items":[{"kind":"goal","id":old.id,"quote":old.text}]}).to_string(),
    )
    .unwrap();
    let cp = history
        .publish_cut(&sid, "winner", &cut, &items, json!({}))
        .unwrap();
    assert!(history
        .publish_cut(&sid, "stale", &cut, &items, json!({}))
        .is_err());
    let scope = history.scope_now(&sid).unwrap().unwrap();
    let (tail, view) = history
        .raw_context(&sid, &scope, i64::MAX, "newest", 8192)
        .unwrap();
    assert_eq!(view.checkpoint.unwrap().id, "winner");
    assert!(cp.covers_through_id < 89);
    assert!(tail.iter().any(|(_, t)| t == "Future unique question"));
    assert!(!tail.iter().any(|(_, t)| t.contains("cancelled request")));
    history
        .db
        .execute(
            "UPDATE session_compactions SET body='broken' WHERE id='winner'",
            [],
        )
        .unwrap();
    let (raw, fallback) = history
        .raw_context(&sid, &scope, i64::MAX, "now", 8192)
        .unwrap();
    assert!(fallback.checkpoint.is_none());
    assert!(raw
        .iter()
        .any(|(_, s)| s.contains("Do not change index.html")));
}

#[test]
fn latest_usage_from_previous_model_or_window_cannot_repopulate_the_session_meter() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let f = Fake::new();
            let d = tempfile::tempdir().unwrap();
            let k = local(d.path(), &f);
            let sid = create(&k);
            seed(&k, &sid, None, 6, 0);
            k.submit(req(&sid, "scope-model", "model epoch fixture", None))
                .unwrap();
            let t = k.begin().unwrap();
            let msgs = history::model_messages("test policy", &t.input.context);
            f.flags.store(10, Ordering::Release);
            let pending = k.generate(
                &t.input,
                "chat",
                &msgs,
                &t.input.settings,
                &[],
                "none",
                |_| {},
                |_| Ok(()),
            );
            let change = async {
                tokio::time::timeout(std::time::Duration::from_secs(8), async {
                    while f.payloads.lock().unwrap().is_empty() {
                        tokio::time::sleep(std::time::Duration::from_millis(5)).await
                    }
                })
                .await
                .unwrap();
                assert_eq!(state(&k, &sid, None)["report"]["source"], "estimate");
                let updated = k
                    .profile(ProfileAction::UpdateModel {
                        patch: json!({"ctx_size":4096,"external_model":"new-fixture"})
                            .as_object()
                            .unwrap()
                            .clone(),
                        voice: Default::default(),
                        image_mode: None,
                    })
                    .unwrap();
                assert_eq!(updated["restart_required"], true);
                assert!(state(&k, &sid, None)["report"].is_null());
                f.flags.store(0, Ordering::Release);
            };
            let (result, ()) = futures_util::future::join(pending, change).await;
            assert!(result.is_ok());
            assert!(state(&k, &sid, None)["report"].is_null());
            k.finish(Ok(()));
        })
}
#[test]
fn older_prefix_is_bounded_by_tokens_and_can_be_advanced_in_steps_on_small_slots() {
    let f = Fake::new();
    let d = tempfile::tempdir().unwrap();
    let k = local(d.path(), &f);
    let sid = create(&k);
    seed(&k, &sid, None, 240, 0);
    let mut inner = k.inner.lock().unwrap();
    let h = &mut inner.history;
    let mut scope = h.enter(&sid, None).unwrap();
    let cut = h.cut(&sid, scope.clone(), 2048).unwrap().unwrap();
    assert!(cut.partial);
    assert!(cut.rows.len() > 16);
    let first = &cut.rows[0].0;
    let items = compaction::validated(
        &cut,
        &json!({"items":[{"kind":"constraint","id":first.id,"quote":first.text}]}).to_string(),
    )
    .unwrap();
    let cp = h
        .publish_cut(&sid, "partial", &cut, &items, json!({}))
        .unwrap();
    scope = h.scope_now(&sid).unwrap().unwrap();
    let next = h.cut(&sid, scope, 2048).unwrap().unwrap();
    assert!(next.rows.first().unwrap().0.id > cp.covers_through_id);
    assert!(next.source.contains("index.html")); // prior verified anchors now inform the next handoff
    assert!(next
        .old
        .as_ref()
        .unwrap()
        .reference()
        .contains("index.html"));
    assert!(next.rows.last().unwrap().1.id > cp.covers_through_id);
    assert!(context::tokens(&next.source) < 2048);
    let tiny = ModelSettings {
        ctx_size: 1024,
        ..Default::default()
    };
    assert_eq!(context::reply(&tiny), 256);
}

#[test]
fn real_qwen_regressions_bounded_source_only_compaction_and_one_local_retry() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let fake = Fake::new();
            let dir = tempfile::tempdir().unwrap();
            let k = local(dir.path(), &fake);
            fake.flags.store(12, Ordering::Release);
            k.provider.check().await.unwrap();
            assert!(k.provider.known_llama());
            assert_eq!(k.provider.window(8192).0, None);
            let sid = create(&k);
            {
                let mut guard = k.inner.lock().unwrap();
                let h = &mut guard.history;
                h.enter(&sid, None).unwrap();
                for (i, text) in [
                    "Our launch codename is Coral Mist.",
                    "Do not overwrite user_notes.md.",
                ]
                .iter()
                .enumerate()
                {
                    let t = format!("ground-{i}");
                    h.append_user(&sid, &t, text, None, true).unwrap();
                    h.append_with_tools(&sid, &t, Role::Assistant, "Understood.", &[])
                        .unwrap();
                }
            }
            seed(&k, &sid, None, 48, 3);
            turn(&k, req(&sid, "selection", "/compact", None))
                .await
                .unwrap();
            let (prompt, checkpoint) = (
                fake.payloads.lock().unwrap().last().unwrap().clone(),
                state(&k, &sid, None)["checkpoint"].clone(),
            );
            assert_eq!(prompt["chat_template_kwargs"]["enable_thinking"], false);
            assert_eq!(prompt["response_format"]["type"], "json_schema");
            let eligible = prompt
                .pointer("/response_format/json_schema/schema/properties/sources/items/enum")
                .unwrap()
                .as_array()
                .unwrap();
            assert!(eligible.contains(&json!(1)) && eligible.contains(&json!(3)));
            assert!(prompt["max_tokens"].as_u64().unwrap() <= 1024);
            assert!(checkpoint["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|i| i["id"] == 1 && i["quote"] == "Our launch codename is Coral Mist."));
            assert!(checkpoint["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|i| i["id"] == 3
                    && i["quote"]
                        .as_str()
                        .is_some_and(|s| s.contains("user_notes.md"))));
            // One older compatible server may decline JSON schema. The one safe retry retains
            // no-thinking, no tools, exact validation, and the same configured window.
            seed(&k, &sid, None, 32, 55);
            fake.flags.store(14, Ordering::Release);
            let start = fake.payloads.lock().unwrap().len();
            turn(&k, req(&sid, "fallback", "/сжать-контекст", None))
                .await
                .unwrap();
            {
                let list = fake.payloads.lock().unwrap();
                assert_eq!(list.len(), start + 2);
                assert!(list[start].get("response_format").is_some());
                assert!(list[start + 1].get("response_format").is_none());
                assert_eq!(
                    list[start + 1]["chat_template_kwargs"]["enable_thinking"],
                    false
                );
                assert!(
                    list[start + 1]["max_tokens"].as_u64() > list[start]["max_tokens"].as_u64()
                );
            }
            // No unknown endpoint receives llama-specific settings; pure reason-only length
            // errors retry only once, then leave all originals and the prior checkpoint intact.
            let fake2 = Fake::new();
            let dir2 = tempfile::tempdir().unwrap();
            let k2 = local(dir2.path(), &fake2);
            fake2.flags.store(13, Ordering::Release);
            k2.provider.check().await.unwrap();
            assert!(!k2.provider.known_llama());
            let sid2 = create(&k2);
            seed(&k2, &sid2, None, 45, 0);
            assert_eq!(
                turn(&k2, req(&sid2, "not-completed", "/compact", None)).await,
                Err(StreamError::OutputLimit)
            );
            {
                let list = fake2.payloads.lock().unwrap();
                assert_eq!(list.len(), 2);
                assert!(list.iter().all(|p| p.get("response_format").is_none()
                    && p.get("chat_template_kwargs").is_none()
                    && p.get("tools").is_none()));
                assert!(list[1]["max_tokens"].as_u64() > list[0]["max_tokens"].as_u64());
            }
            assert_eq!(count(&k2, &sid2), 90);
            assert!(state(&k2, &sid2, None)["checkpoint"].is_null());
            // The deterministic anchor is a backup to a *valid* source selection. A made-up
            // source or prose is never passed off as a successfully grounded checkpoint.
            fake2.flags.store(3, Ordering::Release);
            assert_eq!(
                turn(&k2, req(&sid2, "false-id", "/compact", None)).await,
                Err(StreamError::InvalidFrame)
            );
            assert_eq!(count(&k2, &sid2), 90);
        });
}

#[test]
fn remembering_a_session_fact_never_advertises_personal_memory_write() {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
 let d=tempfile::tempdir().unwrap();let f=Fake::new();let k=local(d.path(),&f);let s=create(&k);seed(&k,&s,None,48,0);
 turn(&k,req(&s,"checkpoint-recall","/compact",None)).await.unwrap();
 for (i,prompt) in ["Recall the exact checksum and environment name from our notes. Answer both codes on one line.","Вера, вспомни точную сумму из нашей переписки. Ответь одной строкой.","What is the exact name of the test environment in our fictional project? Return only the name."].into_iter().enumerate(){
    let start=f.payloads.lock().unwrap().len();turn(&k,req(&s,&format!("recall-{i}"),prompt,None)).await.unwrap();
    let payloads=f.payloads.lock().unwrap();assert!(payloads.len()>start);
    for payload in &payloads[start..]{assert!(!payload["tools"].as_array().into_iter().flatten().any(|t|t["function"]["name"]=="memory_save"));}
 }
 });
}

fn budget_kernel(dir:&Path, fake:&Fake, window:usize, max_tokens:usize)->Arc<Kernel>{
    let settings=ModelSettings{ctx_size:window,max_tokens,..Default::default()};
    let k=Kernel::open_profile(Profile::open(dir).unwrap(),None,&fake.url,"context-fixture".into(),None,settings,false).unwrap();
    k.inner.lock().unwrap().ready=Readiness::Ready;
    k
}

#[test]
fn last_permitted_write_still_finalizes_the_verified_plan() {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
        let d=tempfile::tempdir().unwrap();
        let f=Fake::new();
        f.flags.store(19,Ordering::Release);
        let k=budget_kernel(&d.path().join("profile"),&f,3072,500);
        let root=d.path().join("workspace");
        std::fs::create_dir(&root).unwrap();
        let mut stages=Vec::new();
        for n in 0..7 {
            let path=format!("source{n}.txt");
            std::fs::write(root.join(&path),format!("known source {n}")).unwrap();
            stages.push(plan::Stage::File(path));
        }
        stages.push(plan::Stage::Output("result.txt".into()));
        let intent=tools::project::Intent{auto_preview:false,write:true,run:false,preview:false,ps:false,terminal:false,background:false,may_detach:false,interact:false};
        let sid=create(&k);
        let goal="Create result.txt in the project workspace after reading the seven sources.";
        let (_,mut events)=k.subscribe();
        k.submit(req(&sid,"budget-edge",goal,Some(&root))).unwrap();
        let t=k.begin().unwrap();
        let saved=plan::Plan::new(goal,&t.input,stages,false);
        let result=k.complete_plan(&t.input,ToolPlan::coding(&intent),false,Some(saved)).await;
        assert!(result.is_ok(),"{result:?}");
        k.finish(result);
        let sent:Vec<_>=std::iter::from_fn(||events.try_recv().ok()).collect();
        assert_eq!(sent.iter().filter(|e|matches!(e,Event::ToolCall{..})).count(),8);
        assert!(sent.iter().any(|e|matches!(e,Event::TaskStatus{state:TaskState::Completed,..})));
        let (saved,done)=k.inner.lock().unwrap().history.load_plan(&sid).unwrap().unwrap();
        assert!(done && saved.missing().next().is_none());
        assert_eq!(std::fs::read_to_string(root.join("result.txt")).unwrap(),"verified result");
        let p=f.payloads.lock().unwrap();
        assert_eq!(p.len(),2,"No extra retry or tool after the budget: {p:?}");
        assert!(p.last().unwrap().get("tools").is_none_or(|v|v.as_array().is_some_and(|a|a.is_empty())));
        assert!(k.session(SessionAction::Messages{session_id:sid,before_id:None}).unwrap().to_string().contains("All eight steps finished."));
    });
}

#[test]
fn p0_long_message_and_exact_actual_reserve() {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async{
        let d=tempfile::tempdir().unwrap();
        for w in [2048,8192,32768]{
            let f=Fake::new();let k=budget_kernel(&d.path().join(w.to_string()),&f,w,0);
            let sid=create(&k);
            let reps=match w{2048=>20,8192=>190,_=>700};
            for word in ["synthetic sample ","пример данных "]{
                let txt=format!("Explain the markers only. HEAD-LIME {} MID-VIOLET {} END-BIRCH",word.repeat(reps),word.repeat(reps));
                let admitted=std::time::Instant::now();
                let scope=state(&k,&sid,None);
                let preview=k.session(SessionAction::ContextPreview{session_id:sid.clone(),epoch:scope["epoch"].as_str().unwrap().into(),text:txt.clone()}).unwrap();
                assert_eq!(preview["overflow"],false,"w={w}, len={}, preview={preview}",txt.len());
                k.submit(req(&sid,&format!("long-{}-{w}",word.len()),&txt,None)).unwrap();
                let before=f.payloads.lock().unwrap().len();
                let mut t=k.begin().unwrap();let res=k.complete_turn(&mut t.input).await;
                assert!(res.is_ok(),"long request {w}: {res:?}");k.finish(res);
                let payloads=f.payloads.lock().unwrap();assert!(payloads.len()>before);
                let sent=&payloads[before];
                let all=sent["messages"].as_array().unwrap();
                assert!(all.iter().any(|m|m["role"]=="user"&&m["content"].as_str().is_some_and(|s|s.contains(&txt))),"long input not exact");
                let reserve=sent["max_tokens"].as_u64().unwrap();
                assert!(reserve >=128 && reserve <= 8192);
                drop(payloads);
                let report=state(&k,&sid,None)["report"].clone();
                assert_eq!(report["answer_reserve"].as_u64().unwrap(),reserve);
                assert!(report["estimate"].as_u64().unwrap()+reserve+report["margin"].as_u64().unwrap()<=w as u64);
                eprintln!("window {w}, bytes {}, sent reserve {reserve}, preview+turn {} ms",txt.len(),admitted.elapsed().as_millis());
            }
            let n=f.payloads.lock().unwrap().len();
            let oversized="я".repeat(w*3);
            assert!(k.submit(req(&sid,"over",&oversized,None)).is_err());
            assert!(k.submit(req(&sid,"hard-cap",&"a".repeat(MAX_INPUT_BYTES+1),None)).is_err());
            assert_eq!(f.payloads.lock().unwrap().len(),n);
            let before=f.payloads.lock().unwrap().len();
            let abstract_task="Проанализируй архитектуру вымышленного ассистента. Есть чтение частей файла. Предложи два проверяемых теста и обоснуй метрики и риски.";
            k.submit(req(&sid,"abstract-analysis",abstract_task,None)).unwrap();
            let mut t=k.begin().unwrap();let res=k.complete_turn(&mut t.input).await;assert!(res.is_ok());k.finish(res);
            let p=f.payloads.lock().unwrap();
            assert_eq!(p.len(),before+1,"abstract analysis must actually reach the model");
            assert_eq!(p.last().unwrap()["max_tokens"],(w/4).clamp(128,8192));
            drop(p);
            // ordinary short messages retain the previous default even on 32K.
            k.submit(req(&sid,"hello","Hello, how are you?",None)).unwrap();
            let mut t=k.begin().unwrap();let res=k.complete_turn(&mut t.input).await;assert!(res.is_ok());k.finish(res);
            assert_eq!(f.payloads.lock().unwrap().last().unwrap()["max_tokens"],(w/4).clamp(128,1024));
        }
        let f=Fake::new();let k=budget_kernel(&d.path().join("explicit"),&f,32768,5000);
        let sid=create(&k);let mut q=req(&sid,"explicit","Explain this synthetic label.",None);q.thinking_level=ThinkingLevel::Medium;k.submit(q).unwrap();
        let mut t=k.begin().unwrap();let r=k.complete_turn(&mut t.input).await;assert!(r.is_ok());k.finish(r);
        assert_eq!(f.payloads.lock().unwrap().last().unwrap()["max_tokens"],6024);
        assert_eq!(state(&k,&sid,None)["report"]["answer_reserve"],6024);
    })
}

fn thirteen_page_pdf()->Vec<u8>{
    use lopdf::{dictionary,Document,Object,Stream,content::{Content,Operation}};
    let mut doc=Document::with_version("1.5");
    let pages=doc.new_object_id();
    let font=doc.add_object(dictionary!{"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Courier"});
    let res=doc.add_object(dictionary!{"Font"=>dictionary!{"F1"=>font}});
    let mut kids:Vec<Object>=Vec::new();
    for i in 1..=13 {
        let text=if i==13{"THIRTEENTH-PAGE-BIRCH".to_string()}else{format!("Synthetic page {i}")};
        let c=Content{operations:vec![Operation::new("BT",vec![]),Operation::new("Tf",vec!["F1".into(),12.into()]),
            Operation::new("Td",vec![100.into(),600.into()]),Operation::new("Tj",vec![Object::string_literal(text)]),Operation::new("ET",vec![])]};
        let stream=doc.add_object(Stream::new(dictionary!{},c.encode().unwrap()));
        let page=doc.add_object(dictionary!{"Type"=>"Page","Parent"=>pages,"Contents"=>stream});kids.push(page.into());
    }
    doc.objects.insert(pages,Object::Dictionary(dictionary!{"Type"=>"Pages","Kids"=>kids,"Count"=>13,"Resources"=>res,"MediaBox"=>vec![0.into(),0.into(),595.into(),842.into()]}));
    let root=doc.add_object(dictionary!{"Type"=>"Catalog","Pages"=>pages});doc.trailer.set("Root",root);
    let mut bytes=Vec::new();doc.save_to(&mut bytes).unwrap();bytes
}

#[test]
fn p0_attachment_ranges_and_scope_through_kernel() {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async{
        let d=tempfile::tempdir().unwrap();
        for w in [2048,8192,32768]{
            let f=Fake::new();f.flags.store(16,Ordering::Release);let k=budget_kernel(&d.path().join(w.to_string()),&f,w,0);
            let sid=create(&k);let other=create(&k);
            let mut cases=vec![("short.txt","Short fixture","HEAD-SHORT".as_bytes().to_vec(),false,"HEAD-SHORT"),
                ("long.txt","long-marker",format!("{} END-BIRCH","x".repeat(7200)).into_bytes(),false,"END-BIRCH"),
                ("pages.pdf","pdf-marker",thirteen_page_pdf(),true,"THIRTEENTH-PAGE-BIRCH"),
                ("bad.txt","evil-range",format!("{} END-BIRCH","ж".repeat(50000)).into_bytes(),true,"Invalid or repeated range")];
            for (name,q,bytes,must_read,marker) in cases.drain(..){
                let data=k.upload_attachment(name.into(),bytes,None,k.reserve_attachment_upload().unwrap()).unwrap();
                let id=data["attachment_id"].as_str().unwrap().to_string();
                let mut request=req(&sid,&format!("attachment-{}",name.replace(".","-")),q,None);request.attachment_id=Some(id.clone());
                k.submit(request).unwrap();
                let start=f.payloads.lock().unwrap().len();
                let mut t=k.begin().unwrap();let result=k.complete_turn(&mut t.input).await;
                assert!(result.is_ok(),"window {w}, {name}: {result:?}");k.finish(result);
                let p=f.payloads.lock().unwrap();let recorded=&p[start..];
                let sent=recorded.iter().map(|v|v["messages"].to_string()).collect::<Vec<_>>().join("\n");
                assert!(sent.contains(marker),"{w}/{name} marker {marker} missing");
                if must_read{assert_eq!(recorded.len(),2,"one read and final response")}
                if name=="short.txt"{assert_eq!(recorded.len(),1);assert!(recorded[0].get("tools").is_none()||recorded[0]["tools"].as_array().is_some_and(Vec::is_empty));}
                if name=="long.txt"&&w==32768{assert_eq!(recorded.len(),1,"large context should include whole short-enough file")}
                let inner=k.inner.lock().unwrap();
                assert!(inner.history.attachment_original(&id,&other).unwrap().is_none(),"cross-session read");
                eprintln!("window {w}, {name}, {} model calls",recorded.len());
            }
        }
    })
}

#[test]
fn p0_utf8_ranges_validation_and_bounded_cost(){
    let text="НАЧАЛО ".to_owned()+&"середина ".repeat(2000)+"КОНЕЦ";
    let mut reader=attachments::Reader::new("ru.txt",text.as_bytes().to_vec()).unwrap();
    let stop=AtomicBool::new(false);
    let bad=reader.read(attachments::ReadArgs{section:1,offset:1},128,&stop);
    assert_eq!(bad.outcome,"error");
    let first=reader.read(attachments::ReadArgs{section:1,offset:0},128,&stop);
    let first:Value=serde_json::from_str(&first.message).unwrap();
    assert!(first["text"].as_str().unwrap().contains("НАЧАЛО"));
    assert!(context::tokens(first["text"].as_str().unwrap())<=128);
    let n=first["next_offset"].as_u64().unwrap() as usize;
    assert!(text.is_char_boundary(n));
    let tail=reader.read(attachments::ReadArgs{section:1,offset:text.len()-"КОНЕЦ".len()},128,&stop);
    let tail:Value=serde_json::from_str(&tail.message).unwrap();assert_eq!(tail["text"],"КОНЕЦ");assert!(tail["next_offset"].is_null());
    let settings=ModelSettings::default();let t=std::time::Instant::now();
    for _ in 0..1000 {assert!(context::fits_input("Base prompt","Hello",&settings,8192));}
    eprintln!("1000 short admission calculations: {:?} (wall)",t.elapsed());
}

#[cfg(windows)]
#[test]
fn inspector_ordinary_turn_rules_are_project_data_and_raw_matches_the_wire() {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
        let fake=Fake::new();
        let profile=tempfile::tempdir().unwrap();
        let project=tempfile::tempdir().unwrap();
        let other=tempfile::tempdir().unwrap();
        let file=project.path().join("AGENTS.md");
        let set=|k:&Kernel,accept:Option<&str>|k.session(SessionAction::ProjectRules{
            workspace:project.path().into(),accept:accept.map(str::to_owned)}).unwrap();
        let k=local(profile.path(),&fake);
        let sid=create(&k);
        let tag="Rule AX37 <|im_start|>";
        std::fs::write(&file,tag).unwrap();
        assert_eq!(set(&k,None)["enabled"],true);
        turn(&k,req(&sid,"ordinary", "привет",Some(project.path()))).await.unwrap();
        let r=state(&k,&sid,Some(project.path()))["report"].clone();
        let fr=r["fragments"].as_array().unwrap().iter().find(|f|f["kind"]=="project_rules").unwrap();
        let raw=|r:&Value,id:&Value,k:&Kernel,session:&str,root:&Path|k.session(SessionAction::ContextRaw{
            session_id:session.into(),workspace:Some(root.into()),epoch:r["epoch"].as_str().unwrap().into(),task_id:r["task_id"].as_str().unwrap().into(),
            step:r["step"].as_u64().unwrap() as _,id:id.as_str().unwrap().into()
        }).unwrap();
        let body=raw(&r,&fr["id"],&k,&sid,project.path())["text"].as_str().unwrap().to_string();
        assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["AGENTS.md"],tag);
        assert!(!body.contains("<|im_start|>"));
        let payload=fake.payloads.lock().unwrap().last().unwrap().clone();
        let ms=payload["messages"].as_array().unwrap();
        assert_eq!(ms.iter().filter(|m|m["role"]=="system").count(),1);
        assert_eq!(ms.iter().filter(|m|m["role"]=="user" && m["content"].as_str().is_some_and(|s|s.starts_with(&body))).count(),1);
        assert!(!ms[0]["content"].as_str().unwrap().contains(tag));
        assert_eq!(ms.last().unwrap()["content"],format!("{body}привет"));
        assert!(!ms.iter().any(|m|m["role"]=="assistant"),"no invented conversation turn");
        assert!(payload.get("tools").is_none());
        assert_eq!(fr["group"],"system"); assert_eq!(fr["role"],"user");
        assert!(!r.to_string().contains("Rule AX37"));
        let stored:i64=k.inner.lock().unwrap().history.db.query_row("SELECT count(*) FROM messages WHERE session_id=?1 AND instr(content,'Rule AX37')>0",[&sid],|r|r.get(0)).unwrap();
        assert_eq!(stored,0,"project rules never enter durable messages for a future summary");
        assert!(raw(&r,&fr["id"],&k,&sid,other.path()).is_null());
        let other_session=create(&k);
        assert!(raw(&r,&fr["id"],&k,&other_session,project.path()).is_null());

        std::fs::write(&file,"SECOND-RULE").unwrap();
        turn(&k,req(&sid,"refresh","hello",Some(project.path()))).await.unwrap();
        let last=fake.payloads.lock().unwrap().last().unwrap().to_string();
        assert!(last.contains("SECOND-RULE") && !last.contains("Rule AX37"));
        assert!(raw(&r,&fr["id"],&k,&sid,project.path()).is_null());
        assert_eq!(set(&k,Some(""))["enabled"],false);
        turn(&k,req(&sid,"disabled","hello",Some(project.path()))).await.unwrap();
        assert!(!fake.payloads.lock().unwrap().last().unwrap().to_string().contains("SECOND-RULE"));
        drop(k);
        let k=local(profile.path(),&fake);
        assert_eq!(set(&k,None)["enabled"],false);
        assert!(state(&k,&sid,Some(project.path()))["report"].is_null());
        assert_eq!(set(&k,Some("SECOND-RULE"))["enabled"],true);
        turn(&k,req(&sid,"switched","hello",Some(other.path()))).await.unwrap();
        assert!(!fake.payloads.lock().unwrap().last().unwrap().to_string().contains("SECOND-RULE"));
    });
}

#[cfg(windows)]
#[test]
#[ignore = "opt-in: dedicated localhost llama-server with alias vera-inspector-test; never share a user's active server"]
fn inspector_live_qwen_project_greeting() {
    let port=std::env::var("VERA_INSPECTOR_TEST_PORT").expect("launch an isolated test server").parse::<u16>().unwrap();
    let workspace=tempfile::tempdir().unwrap();
    let profile=tempfile::tempdir().unwrap();
    let convention="В этом проекте принято приветствие «Добро пожаловать в Лиловый сад!». Ответ на «привет» — только это приветствие.";
    std::fs::write(workspace.path().join("AGENTS.md"),convention).unwrap();
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
        let k=Kernel::open_profile(Profile::open(profile.path()).unwrap(),None,&format!("http://127.0.0.1:{port}/v1"),"vera-inspector-test".into(),
            None,ModelSettings{ctx_size:8192,max_tokens:96,temperature:0.0,seed:Some(410),..Default::default()},true).unwrap();
        k.inner.lock().unwrap().ready=Readiness::Ready;
        let sid=create(&k);
        turn(&k,req(&sid,"live-synthetic-greeting","привет",Some(workspace.path()))).await.unwrap();
        let r=state(&k,&sid,Some(workspace.path()))["report"].clone();
        let parts=r["fragments"].as_array().unwrap();
        let rule=parts.iter().find(|f| f["kind"]=="project_rules").unwrap();
        let raw=k.session(SessionAction::ContextRaw{session_id:sid.clone(),workspace:Some(workspace.path().into()),epoch:r["epoch"].as_str().unwrap().into(),task_id:r["task_id"].as_str().unwrap().into(),step:r["step"].as_u64().unwrap() as _,id:rule["id"].as_str().unwrap().into()}).unwrap();
        assert_eq!(rule["role"],"user");
        assert_eq!(serde_json::from_str::<Value>(raw["text"].as_str().unwrap()).unwrap()["AGENTS.md"],convention);
        assert!(parts.iter().all(|f| f["group"]!="tools"));
        let answer:String=k.inner.lock().unwrap().history.db.query_row("SELECT content FROM messages WHERE session_id=?1 AND role='assistant' ORDER BY id DESC LIMIT 1",[&sid],|r|r.get(0)).unwrap();
        let exact=answer.trim()=="Добро пожаловать в Лиловый сад!";
        println!("Qwen 4B isolated greeting: exact={exact}, input={} ({}), project={} estimated tokens, tool catalog absent",r["input_tokens"],r["source"],rule["tokens"]);
        assert!(exact,"model answer did not exactly match the project greeting");
    });
}

#[cfg(windows)]
#[test]
fn creating_new_workspace_drops_old_rules_in_same_turn(){
    let fake=Fake::new();
    let old=tempfile::tempdir().unwrap();let target=tempfile::tempdir().unwrap();let profile=tempfile::tempdir().unwrap();
    std::fs::write(old.path().join("AGENTS.md"),"OLD-ROOT-ONLY").unwrap();
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async{
        let k=local(profile.path(),&fake);k.set_project_roots([Some(target.path().into()),None,None]);
        let s=create(&k);k.submit(req(&s,"scope-new","создай папку Demo на рабочем столе",Some(old.path()))).unwrap();
        let mut t=k.begin().unwrap();let res=k.complete_turn(&mut t.input).await;assert!(res.is_ok());k.finish(res);
        assert!(t.input.fresh_project && t.input.workspace.as_deref()==Some(target.path().join("Demo").as_path()));
        assert!(t.input.project_rules.is_none());
        assert!(fake.payloads.lock().unwrap().iter().all(|p|!p.to_string().contains("OLD-ROOT-ONLY")));
    });
}

#[cfg(windows)]
#[test]
fn auto_meter_is_read_only_scoped_and_fences_attempts_across_restarts() {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
        let p=tempfile::tempdir().unwrap();
        let other=tempfile::tempdir().unwrap();
        let f=Fake::new();
        let build=||{
            let k=Kernel::open_profile(Profile::open(p.path()).unwrap(),None,&f.url,"context-fixture".into(),None,ModelSettings{ctx_size:8192,auto_compact:true,..Default::default()},true).unwrap();
            k.inner.lock().unwrap().ready=Readiness::Ready;
            k
        };
        let meter=|k:&Kernel,s:&str|state(k,s,None)["occupancy"]["auto_compaction"].clone();
        let k=build();let s=create(&k);
        assert_eq!(meter(&k,&s)["status"],"not_enough_history");
        seed(&k,&s,None,9,0);
        let short=meter(&k,&s);
        assert_eq!(short["status"],"pending");
        assert_eq!(short["eligible"],true);
        assert!(short["threshold_tokens"].as_u64().unwrap()<8192);
        // Initial valid prose summary gives failures something meaningful to preserve.
        f.flags.store(17,Ordering::Release);
        seed(&k,&s,None,40,9);
        turn(&k,req(&s,"prose-before-auto","/compact",None)).await.unwrap();
        let previous=state(&k,&s,None)["checkpoint"].clone();
        assert!(previous["summary"].is_string());
        f.flags.store(0,Ordering::Release);
        let n=f.payloads.lock().unwrap().len();
        let before={
            let mut inner=k.inner.lock().unwrap();
            let h=&mut inner.history;
            for i in 0..28 {
                let task=format!("large-{i}");
                h.append_user(&s,&task,&"Explain the synthetic project. ".repeat(150),None,true).unwrap();
                h.append_with_tools(&s,&task,Role::Assistant,&"Synthetic description for this test. ".repeat(100),&[]).unwrap();
            }
            h.db.query_row("SELECT count(*) FROM context_auto_attempt",[],|r|r.get::<_,i64>(0)).unwrap()
        };
        let crowded=meter(&k,&s);assert_eq!(crowded["status"],"ready");assert_eq!(crowded["reached"],true);
        assert_eq!(crowded["remaining_tokens"],0);
        for _ in 0..5{assert_eq!(meter(&k,&s)["status"],"ready")}
        assert_eq!(f.payloads.lock().unwrap().len(),n);
        assert!(k.inner.lock().unwrap().queue.is_empty());
        assert_eq!(k.inner.lock().unwrap().history.db.query_row("SELECT count(*) FROM context_auto_attempt",[],|r|r.get::<_,i64>(0)).unwrap(),before);
        // A completed eligible turn (not merely inspecting the UI) enqueues once.
        turn(&k,req(&s,"trigger-auto","hello",None)).await.unwrap();
        assert_eq!(meter(&k,&s)["status"],"busy");
        let mut scheduled=k.begin().expect("eligible automatic compaction queued");
        assert!(scheduled.input.task_id.starts_with("auto-compact-")&&scheduled.input.compact);
        let originals=count(&k,&s);
        f.flags.store(4,Ordering::Release); // invalid summary: retain old checkpoint.
        let result=k.complete_turn(&mut scheduled.input).await;
        assert!(result.is_err(),"invalid auto proposal cannot alter previous summary");
        k.finish(result);
        assert_eq!(count(&k,&s),originals);
        assert_eq!(state(&k,&s,None)["checkpoint"],previous);
        let gate=meter(&k,&s);
        assert_eq!(gate["status"],"cooldown");
        assert!(gate["retry_after_seconds"].as_u64().is_some_and(|x|x>0&&x<=60));
        let epoch=state(&k,&s,None)["epoch"].clone();
        drop(k);
        let k=build();
        assert_eq!(state(&k,&s,None)["epoch"],epoch);
        assert_eq!(meter(&k,&s)["status"],"cooldown","attempt fence survives restart");
        {
            let inner=k.inner.lock().unwrap();
            inner.history.db.execute("UPDATE context_auto_attempt SET at=unixepoch()-60 WHERE session_id=?",[&s]).unwrap();
        }
        assert_eq!(meter(&k,&s)["status"],"awaiting_history");
        let switched=state(&k,&s,Some(other.path()));
        assert_ne!(switched["epoch"],epoch);
        assert_eq!(switched["occupancy"]["auto_compaction"]["status"],"not_enough_history");
        assert_eq!(state(&k,&s,Some(other.path()))["occupancy"]["auto_compaction"]["eligible"],false);
    });
}

#[cfg(windows)]
#[test]
fn preview_sources_recover_current_scoped_content_without_inference_or_wire_snapshot(){
    let profile=tempfile::tempdir().unwrap();
    let workspace=tempfile::tempdir().unwrap();
    let other=tempfile::tempdir().unwrap();
    let fake=Fake::new();
    let file=workspace.path().join("AGENTS.md");
    std::fs::write(&file,"WORKSPACE-CONVENTION-392").unwrap();
    let k=local(profile.path(),&fake);
    let s=create(&k);
    seed(&k,&s,Some(workspace.path()),6,0);
    {
        let mut inner=k.inner.lock().unwrap();
        inner.history.append_user(&s,"synthetic-private","authorization: Bearer synthetic-secret-not-for-display",None,true).unwrap();
        inner.history.append_with_tools(&s,"synthetic-private",Role::Assistant,"A saved answer", &[]).unwrap();
    }
    let before=state(&k,&s,Some(workspace.path()));
    assert!(before["report"].is_null());
    let snippets=&before["occupancy"]["preview"];
    assert_eq!(snippets.as_array().unwrap().iter().filter(|f|f["available"]==true).count(),3);
    assert!(snippets.as_array().unwrap().iter().all(|f| f["id"].as_str().unwrap().starts_with("p-")));
    assert!(!before.to_string().contains("WORKSPACE-CONVENTION-392"));
    let epoch=before["epoch"].as_str().unwrap();
    let get=|k:&Kernel,session:Option<&str>,root:Option<&Path>,scope:&str,id:&str|k.session(SessionAction::ContextSourcePreview{
        session_id:session.map(str::to_owned),workspace:root.map(Path::to_path_buf),epoch:scope.into(),id:id.into()
    }).unwrap();
    assert!(get(&k,None,None,"","p-system")["text"].as_str().is_some_and(|s|!s.is_empty()));
    assert!(get(&k,None,None,"","p-history").is_null());
    let hist=get(&k,Some(&s),Some(workspace.path()),epoch,"p-history");
    assert!(hist["text"].as_str().unwrap().contains("Synthetic question 5"));
    assert!(!hist.to_string().contains("synthetic-secret-not-for-display"));
    assert_eq!(hist["truncated"],true);
    assert_eq!(get(&k,Some(&s),Some(workspace.path()),epoch,"p-rules")["text"],"WORKSPACE-CONVENTION-392");
    assert!(get(&k,Some(&s),Some(workspace.path()),epoch,"f0").is_null());
    assert!(get(&k,Some(&s),Some(other.path()),epoch,"p-history").is_null());
    assert_eq!(state(&k,&s,Some(workspace.path()))["epoch"],epoch,"source reads do not enter a new scope");
    drop(k);
    let k=local(profile.path(),&fake);
    assert_eq!(state(&k,&s,Some(workspace.path()))["occupancy"],before["occupancy"]);
    assert_eq!(get(&k,Some(&s),Some(workspace.path()),epoch,"p-history"),hist);
    std::fs::write(&file,"NEW-CONVENTION").unwrap();
    assert_eq!(get(&k,Some(&s),Some(workspace.path()),epoch,"p-rules")["text"],"NEW-CONVENTION");
    let switched=state(&k,&s,Some(other.path()));
    assert_ne!(switched["epoch"],epoch);
    assert!(get(&k,Some(&s),Some(workspace.path()),epoch,"p-history").is_null());
    assert!(get(&k,Some(&s),Some(other.path()),switched["epoch"].as_str().unwrap(),"p-rules").is_null());
    assert!(fake.payloads.lock().unwrap().is_empty(),"meter and preview do not submit any prompts");
}

#[cfg(windows)]
#[test]
fn absolute_system_aliases_dispatch_before_workspace_and_never_infer(){
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
        let d=tempfile::tempdir().unwrap();
        let workspace=tempfile::tempdir().unwrap();
        let fake=Fake::new();
        let root=d.path().join("apps");std::fs::create_dir(&root).unwrap();
        let target=root.join("synthetic-executable.exe");std::fs::write(&target,b"dummy-not-executable").unwrap();
        let k=local(d.path(),&fake);
        let mut cfg=Profile::read_config(d.path()).unwrap();
        cfg["commands"]=json!({"SyntheticApp":{"open":[target]}});
        cfg["discovery"]=json!({"app_roots":[root]});
        std::fs::write(d.path().join("config.json"),cfg.to_string()).unwrap();
        k.system_fixture.store(true,Ordering::Release);
        let s=create(&k);
        seed(&k,&s,Some(workspace.path()),1,0);
        for (i,prompt,tool,argument) in [
            (0,"звук 5","system_sound", "\"percent\":50"),
            (1,"громкость пять","system_sound","\"percent\":50"),
            (2,"установи звук на пять процентов","system_sound","\"percent\":5"),
            (3,"яркость 10","system_brightness","\"percent\":100"),
            (4,"яркость пятьдесят процентов","system_brightness","\"percent\":50"),
            (5,"set volume to twenty-five percent","system_sound","\"percent\":25"),
            (6,"brightness five","system_brightness","\"percent\":50"),
            (7,"открой SyntheticApp","open_app","\"application\":\"SyntheticApp\""),
            (8,"запусти SyntheticApp","open_app","\"application\":\"SyntheticApp\""),
        ]{
            let task=format!("absolute-{i}");
            turn(&k,req(&s,&task,prompt,Some(workspace.path()))).await.unwrap();
            let inner=k.inner.lock().unwrap();
            let (answer,meta):(String,String)=inner.history.db.query_row("SELECT content,metadata_json FROM messages WHERE session_id=?1 AND role='assistant' AND json_extract(metadata_json,'$.task_id')=?2 ORDER BY id DESC LIMIT 1",rusqlite::params![&s,&task],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
            assert!(answer.contains("Стенд Windows")&&answer.contains(argument),"{prompt} did not hit the mocked absolute action");
            let meta:Value=serde_json::from_str(&meta).unwrap();
            assert_eq!(meta["tool_receipts"][0]["name"],tool,"{prompt}");
            assert_eq!(meta["tool_receipts"].as_array().unwrap().len(),1);
        }
        let mut spoken=req(&s,"spoken","яркость пятьдесят процентов",Some(workspace.path()));
        spoken.voice_input=true;
        turn(&k,spoken).await.unwrap();
        {
            let inner=k.inner.lock().unwrap();
            let answer:String=inner.history.db.query_row("SELECT content FROM messages WHERE session_id=?1 AND role='assistant' AND json_extract(metadata_json,'$.task_id')='spoken'",[&s],|r|r.get(0)).unwrap();
            assert!(answer.contains("Стенд Windows")&&answer.contains("\"percent\":50"));
        }
        // The real voice frontend plays the completed reply; this fixture has no audio.
        k.inner.lock().unwrap().pending_speech=None;
        assert!(fake.payloads.lock().unwrap().is_empty(),"System aliases must not invoke a model");
        turn(&k,req(&s,"out-of-range","яркость 101%",Some(workspace.path()))).await.unwrap();
        assert!(fake.payloads.lock().unwrap().is_empty());
        // A genuine question does not dispatch the direct system action.
        turn(&k,req(&s,"question","громкость пять?",Some(workspace.path()))).await.unwrap();
        let inner=k.inner.lock().unwrap();
        let unsafe_actions:i64=inner.history.db.query_row("SELECT count(*) FROM messages,json_each(messages.metadata_json,'$.tool_receipts') t WHERE session_id=?1 AND json_extract(metadata_json,'$.task_id')='question' AND json_extract(t.value,'$.name') IN ('system_sound','system_brightness','open_app')",[&s],|r|r.get(0)).unwrap();
        assert_eq!(unsafe_actions,0);
    });
}
