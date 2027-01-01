// Opt-in external GitHub, native chat + real importer/storage, local loopback reply fixture.
// Never installs dependencies or runs commands from these packages. All installs are in temporary profiles.
const test=require('node:test'),assert=require('node:assert/strict'),http=require('node:http');
const {once}=require('node:events'),{createHash}=require('node:crypto'),path=require('node:path'),fs=require('node:fs/promises');
const {desktop,until}=require('./webview2.cjs'),{readMessages}=require('./profile-fixture.cjs');
const sel='.vera-workspace-composer-input',repo='https://github.com/DietrichGebert/ponytail';
async function submit(chat,prompt){
 await until(()=>chat.evaluate('!!document.querySelector('+JSON.stringify(sel+':enabled')+') && !document.querySelector(".vera-workspace-stop-button")'),'Composer ready');
 await chat.evaluate('(()=>{const e=document.querySelector('+JSON.stringify(sel)+');e.focus();Object.getOwnPropertyDescriptor(Object.getPrototypeOf(e),"value").set.call(e,'+JSON.stringify(prompt)+');e.dispatchEvent(new Event("input",{bubbles:true}))})()');
 await until(()=>chat.evaluate('document.querySelector('+JSON.stringify(sel)+').value==='+JSON.stringify(prompt)),'Exact input');
 await chat.evaluate('document.querySelector('+JSON.stringify(sel)+').form.requestSubmit()');
}
const catalog=chat=>chat.evaluate("window.__TAURI_INTERNALS__.invoke('agent_profile',{action:{type:'skills'}}).then(x=>x.skills)");
const close=async chat=>{await chat.evaluate("document.querySelector('.skills-manager .skills-header-actions button:last-child')?.click()");await until(()=>chat.evaluate('!document.querySelector(".skills-manager")'),'Review closed')};
async function preview(chat,dir='skills/ponytail') {
 let chosen=false;
 await until(async()=>{
    const error=await chat.evaluate('document.querySelector(".skills-manager .sm-error")?.textContent');if(error)throw new Error(error);
    if(await chat.evaluate('!!document.querySelector(".skill-review pre")'))return true;
    if(!chosen)chosen=await chat.evaluate('(()=>{const rows=Array.from(document.querySelectorAll(".sm-path"));if(!rows.length)return false;const b=rows.find(x=>x.querySelector("code")?.textContent==='+JSON.stringify(dir)+');if(!b)throw Error("Missing requested candidate: "+rows.map(x=>x.textContent).join(", "));b.click();return true})()');
    return false;
 },'Human review of pinned package',100000);
 return chat.evaluate('(()=>{const el=document.querySelector(".skill-review");return {content:el.querySelector("h4 + pre").textContent,meta:Array.from(el.querySelectorAll("dd"),v=>v.textContent).join(" "),files:Array.from(el.querySelectorAll(".sm-files code"),x=>x.textContent)}})()');
}
async function localDesktop(t,source) {
 const calls=[];const server=http.createServer(async(req,res)=>{
   if(req.url==='/v1/models')return res.end(JSON.stringify({data:[{id:'fixture'}]}));
   if(req.url!=='/v1/chat/completions')return res.writeHead(404).end();
   let data='';for await(const chunk of req)data+=chunk;const p=JSON.parse(data);calls.push(p);
   res.writeHead(200,{'Content-Type':'text/event-stream'});
   const defs=(p.tools||[]).map(t=>t.function?.name),answer=source==='reference'&&defs.includes('read_skill_resource')&&!p.messages.some(m=>m.role==='tool')
    ?{choices:[{delta:{tool_calls:[{index:0,id:'call_reference',type:'function',function:{name:'read_skill_resource',arguments:JSON.stringify({path:'references/schemas.md'})}}]},finish_reason:'tool_calls'}]}
    :{choices:[{delta:{content:'Local test reply.'}}]};
   res.end('data: '+JSON.stringify(answer)+'\n\ndata: [DONE]\n\n');
 });
 server.listen(0,'127.0.0.1');await once(server,'listening');t.after(()=>new Promise(r=>{server.close(r);server.closeAllConnections()}));
 const endpoint='http://127.0.0.1:'+server.address().port+'/v1';
 const app=await desktop('window.__veraTestRenderer=true;',{
    args:['--rust-chat'],environment:d=>({VERA_RUST_CHAT_PROFILE:d,VERA_RUST_CHAT_URL:endpoint,VERA_RUST_CHAT_MODEL:'fixture'}),
    seed:async dir=>{const data=path.join(dir,'Vera/data');await fs.mkdir(data,{recursive:true});
    await fs.writeFile(path.join(data,'config.json'),JSON.stringify({model:{use_external_server:true,external_api_url:endpoint,external_model:'fixture',ctx_size:source==='reference'?32768:8192},audio:{voice_enabled:false},tts:{speak_responses:'off'}}))}
 });t.after(()=>app.stop());
 const chat=await app.view('chat'),data=path.join(app.directory,'Vera/data'),statePath=path.join(app.directory,'Vera/skills-state');
 async function ask(text){
   const old=readMessages(data).reduce((max,row)=>Math.max(max,row.id),0),i=calls.length;
   await submit(chat,text);
   const answer=await until(()=>{const rows=readMessages(data),user=rows.find(m=>m.id>old&&m.role==='user'&&m.content===text);
     return user&&rows.find(m=>m.id>user.id&&m.role==='assistant'&&m.session_id===user.session_id)},'Completed corresponding user turn',35000);
   return {answer,calls:calls.slice(i)};
 }
 return {app,chat,data,statePath,calls,ask};
}
test('Real public GitHub URL typed into Vera: review, denial, confirmation, per-chat mode and off', {
 timeout:360000,skip:process.env.VERA_SKILLS_LIVE_GITHUB!=='1',
},async t=>{
 const {chat,statePath,calls,ask}=await localDesktop(t);
 const prompt='установи пж скилл в себя '+repo;
 await submit(chat,prompt);const first=await preview(chat);
 assert.ok(!(await catalog(chat)).some(s=>s.name==='ponytail'));await assert.rejects(fs.access(path.join(statePath,'registry.json')),{code:'ENOENT'});
 await chat.evaluate('document.querySelector(".sm-confirm button").click()');
 if(await chat.evaluate('!!document.querySelector(".skills-manager")'))await close(chat);
 assert.ok(!(await catalog(chat)).some(s=>s.name==='ponytail'));assert.equal(calls.length,0);
 await submit(chat,prompt);const reviewed=await preview(chat);
 // For both independent discoveries use the actual pinned SHA rather than assuming HEAD never changes.
 assert.match(first.meta,/\b[a-f0-9]{40}\b/i);const commit=reviewed.meta.match(/\b[a-f0-9]{40}\b/i)?.[0];
 assert.ok(commit);assert.ok(reviewed.content.includes('name: ponytail'));assert.ok(reviewed.files.includes('SKILL.md'));
 await chat.evaluate('document.querySelector(".sm-confirm .sm-primary").click()');
 const installed=await until(async()=>(await catalog(chat)).find(x=>x.name==='ponytail'),'Installed after distinct confirmation');
 assert.equal(installed.origin.revision,commit);assert.equal(calls.length,0,'No model consulted for import');
 const exact=await fs.readFile(path.join(statePath,'packages','ponytail',installed.revision,'SKILL.md'));
 assert.deepEqual(exact,Buffer.from(reviewed.content,'utf8'),'Saved exact reviewed bytes');
 const packageFiles=await fs.readdir(path.join(statePath,'packages','ponytail',installed.revision),{recursive:true});assert.ok(!packageFiles.some(n=>/\.(?:cmd|js|ps1|exe|sh|mjs|py)$/i.test(n)));
 if(await chat.evaluate('!!document.querySelector(".skills-manager")'))await close(chat);
 const mode=await ask('Включи Ponytail в режиме full до конца этого диалога');const sid=mode.answer.session_id;
 const binding=()=>chat.evaluate("window.__TAURI_INTERNALS__.invoke('agent_skill',{action:{type:'session',session_id:"+JSON.stringify(sid)+"}})");
 assert.equal((await binding()).name,'ponytail');assert.equal((await binding()).mode,'full');
 const body=reviewed.content.split(/^---\s*$/m).slice(2).join('---').split(/\r?\n/).map(x=>x.trim()).filter(x=>x.length>40)[0];
 assert.ok(body);const marker=body.slice(0,40);
 for(const p of ['Объясни, почему у радуги несколько цветов.','Чем облако отличается от тумана?']){
    const turn=await ask(p);assert.ok(turn.calls.length>0);assert.ok(turn.calls.some(c=>c.messages.some(m=>String(m.content).includes(marker))),'Active body in actual native model request');
 }
 await ask('/ponytail off');assert.equal(await binding(),null);
 const after=await ask('Почему лёд легче жидкой воды?');assert.ok(after.calls.length>0);assert.ok(after.calls.every(c=>!c.messages.some(m=>String(m.content).includes(marker))));
 t.diagnostic(JSON.stringify({repository:'DietrichGebert/ponytail',commit,pinnedBytes:exact.length,sha256:createHash('sha256').update(exact).digest('hex'),fileCount:reviewed.files.length,previews:2,activeTurns:2,offTurns:1}));
});
test('Actual local SKILL.md attachment and chat draft: preview, other-chat isolation and no draft leakage',{timeout:85000},async t=>{
 const {app,chat,calls,ask}=await localDesktop(t),body='ATTACHED_RULE_ONLY_QA_487',id='qa-attached';
 const content='---\r\nname: '+id+'\r\ndescription: >\r\n  Two lines read as\r\n  one description.\r\n---\r\n'+body+'\r\n';
 await until(()=>chat.evaluate('!!document.querySelector('+JSON.stringify(sel+':enabled')+')'),'Composer ready');
 await chat.evaluate('(()=>{const f=document.querySelector("input[type=file]"),d=new DataTransfer();d.items.add(new File(['+JSON.stringify(content)+'],"SKILL.md",{type:"text/markdown"}));f.files=d.files;f.dispatchEvent(new Event("change",{bubbles:true}))})()');
 await until(()=>chat.evaluate('document.body.textContent.includes("SKILL.md")'),'Attachment visible');
 await submit(chat,'Вера, установи себе этот навык');const reviewed=await preview(chat);
 assert.equal(reviewed.content.replace(/\r\n/g,'\n'),content.replace(/\r\n/g,'\n'));assert.equal(calls.length,0);
 await chat.evaluate('document.querySelector(".sm-confirm .sm-primary").click()');
 await until(async()=>(await catalog(chat)).some(s=>s.name===id),'Attachment installed');
 if(await chat.evaluate('!!document.querySelector(".skills-manager")'))await close(chat);
 const mode=await ask('Включи qa-attached для этого чата');const sid=mode.answer.session_id;
 const active=await ask('Объясни, почему небо голубое.');assert.ok(active.calls.some(c=>c.messages.some(m=>String(m.content).includes(body))));
 if(await chat.evaluate("document.querySelector('#sessions-drawer')?.getAttribute('aria-hidden')!=='false'"))await chat.evaluate("document.querySelector('#open-sessions-drawer')?.click()");
 await until(()=>chat.evaluate('!!document.querySelector(".session-new-button")'),'New chat');await chat.evaluate('document.querySelector(".session-new-button").click()');
 await until(()=>chat.evaluate('!localStorage.getItem("vera_active_session_id")'),'New empty chat');
 const other=await ask('Что такое облако?');assert.notEqual(other.answer.session_id,sid);assert.ok(other.calls.length>0&&other.calls.every(c=>!c.messages.some(m=>String(m.content).includes(body))));
 await chat.evaluate(`(()=>{const orig=window.fetch;window.fetch=async(input,opts)=>{const res=await orig(input,opts),u=new URL(input instanceof Request?input.url:input,location.href);if(u.hostname==='ipc.localhost'&&decodeURIComponent(u.pathname.slice(1))==='agent_skill'){const op=JSON.parse(opts.body).action.type,obj=await res.clone().json();if(op==='preview')window.__qaReviewToken=obj.previewToken||obj.preview_token;if(op==='cancel')window.__qaCancelled=!!obj.ok;}return res};return true})()`);
 await submit(chat,'Создай навык qa-draft: QADRAFT_SECRET_785');const draft=await preview(chat);
 assert.match(draft.content,/QADRAFT_SECRET_785/);await chat.evaluate('document.querySelector(".sm-confirm button").click()');
 if(await chat.evaluate('!!document.querySelector(".skills-manager")'))await close(chat);
 await until(()=>chat.evaluate('window.__qaCancelled && typeof window.__qaReviewToken==="string"'),'Native cancel completed');
 const stale=await chat.evaluate("window.__TAURI_INTERNALS__.invoke('agent_skill',{action:{type:'commit',token:window.__qaReviewToken}}).then(()=>false,e=>String(e))");assert.match(stale,/stale_preview/);
 const second=await chat.evaluate("window.__TAURI_INTERNALS__.invoke('agent_skill',{action:{type:'cancel',token:window.__qaReviewToken}})");assert.equal(second.cancelled,false);
 const privateTurn=await ask('Чем снег отличается от льда?');assert.ok(privateTurn.calls.length>0&&privateTurn.calls.every(c=>!JSON.stringify(c.messages).includes('QADRAFT_SECRET_785')));
 assert.ok(!(await catalog(chat)).some(s=>s.name==='qa-draft'));
 await app.stop();
 const reopened=await desktop('window.__veraTestRenderer=true;', {directory:app.directory,args:['--rust-chat'],environment:d=>({VERA_RUST_CHAT_PROFILE:d})});t.after(()=>reopened.stop());
 const again=await reopened.view('chat'),getBinding=session_id=>again.evaluate("window.__TAURI_INTERNALS__.invoke('agent_skill',"+JSON.stringify({action:{type:'session',session_id}})+")");
 assert.equal((await getBinding(sid)).name,id);assert.equal(await getBinding(other.answer.session_id),null);
 assert.ok((await catalog(again)).some(s=>s.name===id));
 t.diagnostic('Native attachment→commit, independent chats and restarted profile preserved; refused draft excluded, revoked token rejected.');
});

test('Second real public skill: scoped text reference reaches model, executable attachments excluded', {timeout:140000,skip:process.env.VERA_SKILLS_LIVE_REFERENCE!=='1'},async t=>{
 const {chat,calls,ask,statePath}=await localDesktop(t,'reference');
 await submit(chat,'Установи скилл https://github.com/anthropics/skills/tree/main/skills/skill-creator');
 const r=await preview(chat,'skills/skill-creator');assert.ok(r.files.includes('references/schemas.md'));assert.ok(r.files.some(p=>/license/i.test(p)));assert.ok(!r.files.some(p=>p.startsWith('scripts/')));
 await chat.evaluate('document.querySelector(".sm-confirm .sm-primary").click()');
 const installed=await until(async()=>(await catalog(chat)).find(s=>s.name==='skill-creator'),'Installed second public skill');
 if(await chat.evaluate('!!document.querySelector(".skills-manager")'))await close(chat);
 assert.equal(calls.length,0);
 const ref=await fs.readFile(path.join(statePath,'packages','skill-creator',installed.revision,'references/schemas.md'),'utf8');
 const turn=await ask('@skill-creator Прочитай справку references/schemas.md и назови её заголовок.');
 const receipts=JSON.parse(turn.answer.metadata_json||'{}').tool_receipts||[];
 t.diagnostic(JSON.stringify({referenceProbe:installed.name,sha:installed.origin.revision,reference:installed.resources,visible:turn.answer.content.slice(0,320),tools:turn.calls.map(c=>c.tools?.map(x=>x.function.name)||[]),receipts}));
 assert.ok(receipts.some(x=>x.name==='read_skill_resource'&&x.outcome==='ok'),'Completed native read: '+JSON.stringify(receipts));
 assert.ok(turn.calls.some(c=>c.messages.some(m=>m.role==='tool'&&String(m.content).includes(ref.trim().split(/\r?\n/)[0]))),'Read bytes, not just receipt, in second model request');
 t.diagnostic(JSON.stringify({repository:'anthropics/skills',commit:installed.origin.revision,path:installed.origin.path,reference:'references/schemas.md',totalFiles:r.files.length,referenceBytes:Buffer.byteLength(ref),receipt:'ok'}));
});
