// Opt-in local GGUF smoke: a reproducible handoff and a single controlled interruption.
// Only fixture-owned files are touched; no external model or public network is used.
const test=require('node:test'),assert=require('node:assert/strict');
const fs=require('node:fs/promises'),path=require('node:path'),{DatabaseSync}=require('node:sqlite');
const {desktop,until,createSmokeDirectory}=require('./webview2.cjs');
const {seedHistory,readMessages}=require('./profile-fixture.cjs');
const {observedGguf}=require('./local-gguf-observer.cjs');
const model=process.env.VERA_CONTEXT_GGUF,q=JSON.stringify,sel='.vera-workspace-composer-input';
async function submit(v,prompt){
 await until(()=>v.evaluate('!!document.querySelector('+q(sel+':enabled')+')'),'composer ready',20000);
 await v.evaluate('(()=>{const e=document.querySelector('+q(sel)+');e.focus();Object.getOwnPropertyDescriptor(Object.getPrototypeOf(e),"value").set.call(e,'+q(prompt)+');e.dispatchEvent(new Event("input",{bubbles:true}))})()');
 await until(()=>v.evaluate('document.querySelector('+q(sel)+').value==='+q(prompt)),'draft set');
 for(const type of ['keyDown','keyUp'])await v.command('Input.dispatchKeyEvent',{type,key:'Enter',code:'Enter',windowsVirtualKeyCode:13,...(type==='keyDown'?{text:'\r',unmodifiedText:'\r'}:{})});
}
const opc=(v,a)=>v.evaluate('window.__TAURI_INTERNALS__.invoke("agent_session",{action:'+q(a)+'})');
function plan(data,session){const db=new DatabaseSync(path.join(data,'vera.db'),{readOnly:true,timeout:1000});
 try{const row=db.prepare('SELECT state,ready,completed FROM vera_plans WHERE session_id=?').get(session);return row?{...row,state:JSON.parse(row.state)}:null}finally{db.close()}}
function answer(data,session,prompt){const rows=readMessages(data,session),u=rows.findLast(r=>r.role==='user'&&r.content===prompt);return u&&rows.find(r=>r.id>u.id&&r.role==='assistant')}
async function live(t,local,{session,lang,rows,folder}){
 const directory=await createSmokeDirectory('continuity-'),data=path.join(directory,'Vera','data');
 const options={directory,args:['--rust-chat'],environment:d=>({VERA_RUST_CHAT_PROFILE:d,VERA_RUST_CHAT_URL:local.endpoint,VERA_RUST_CHAT_MODEL:local.alias})};
 const boot='localStorage.setItem("vera_active_session_id",'+q(session)+');'+(folder?'localStorage.setItem("vera_workspace_directory",'+q(folder)+');':'');
 await fs.mkdir(data,{recursive:true});seedHistory(data,{id:session,title:'Continuity',messages:rows});
 await fs.writeFile(path.join(data,'config.json'),q({interface:{language:lang},model:{use_external_server:true,external_api_url:local.endpoint,external_model:local.alias,ctx_size:8192,max_tokens:512,seed:42},audio:{voice_enabled:false,wake_enabled:false},tts:{speak_responses:'off'}}));
 let app;async function restart(){await app?.stop();app=await desktop(boot,options);const v=await app.view('chat');
 await until(()=>v.evaluate('document.querySelector(".ctx-trigger") && !!document.querySelector('+q(sel+':enabled')+')'),'native chat ready',20000);return v}
 t.after(async()=>await app?.stop());return {data,restart,v:await restart()};
}
test('Local model: long conversation and interrupted project task',{skip:!model,timeout:560000},async t=>{
 let hook=null;
 const local=await observedGguf(t,{model,alias:'continuity-local',device:process.env.VERA_CONTEXT_DEVICE||'Vulkan1',
 layers:process.env.VERA_CONTEXT_LAYERS||'10',fixture:(p,res)=>hook?hook(p,res):false});
 async function run(id,body){if(process.env.VERA_CONTEXT_CASE && process.env.VERA_CONTEXT_CASE!==id)return;await t.test(id,async tt=>{const s=local.calls.length,at=performance.now(),report={id,model:path.basename(model)};
 try{await body(tt,report);report.pass=true}finally{hook=null;report.pass??=false;report.elapsedMs=Math.round(performance.now()-at);
 report.calls=local.statistics.slice(s).map(x=>[x.fixture?'fixture':'real',x.input,x.output,x.toolCalls,x.finish]);console.log('CONTINUITY_CASE '+q(report))}})}
 await run('manual-checkpoint-restart',async(tt,r)=>{
 const session='continuity-history',initial='MELON-314',latest='MAPLE-782',exclude='museum-ledger.csv';
 const lines=Array.from({length:28},(_,i)=>'Desk note '+i+': the folders were arranged by shelf. We discussed the display labels and the dates for the archive.');
 lines[1]='Do not edit '+exclude+' during this inventory. The current handoff code is '+initial+'.';
 lines[10]='Correction: replace the old handoff code with '+latest+'. The file exclusion still applies.';
 const rows=lines.flatMap((s,i)=>[['user',s,{task_id:'desk-'+i}],['assistant','Noted the change for this inventory entry.',{task_id:'desk-'+i}]]);
 const {data,v,restart}=await live(tt,local,{session,lang:'en',rows});const raw=readMessages(data,session);
 await submit(v,'/compact');
 const cp=await until(async()=>(await opc(v,{type:'context_state',session_id:session,workspace:null})).checkpoint,'checkpoint committed',135000);
 const state=await opc(v,{type:'context_state',session_id:session,workspace:null});
 const ref=(await opc(v,{type:'context_snapshot',session_id:session,epoch:state.epoch,checkpoint_id:cp.id})).reference;
 r.frozenReference={latest:ref.includes(latest),exclude:ref.includes(exclude),old:ref.includes(initial)};
 assert.deepEqual(readMessages(data,session),raw);r.unchangedHistory=raw.length;
 const v2=await restart();r.sameCheckpoint=(await opc(v2,{type:'context_state',session_id:session,workspace:null})).checkpoint?.id===cp.id;
 const cut=local.calls.length,question="What's our current handoff code again, and which file did I say not to edit? Just give me those two things.";
 await submit(v2,question);const out=await until(()=>answer(data,session,question),'actual answer',115000);
 const sent=local.calls.slice(cut).map(p=>p.messages.map(m=>String(m.content)).join('\n')).join('\n');r.wire={latest:sent.includes(latest),exclude:sent.includes(exclude)};
 r.answer={latest:out.content.includes(latest),exclude:out.content.includes(exclude),noSuperseded:!out.content.includes(initial)};
 assert.ok(r.sameCheckpoint&&Object.values(r.wire).every(Boolean)&&Object.values(r.answer).every(Boolean));
 });
 await run('cancel-restart-guard-and-authorized-next-write',async(tt,r)=>{
 const folder=await createSmokeDirectory('continuity-work-'),session='continuity-work',one='alpha.txt',two='beta.txt',privateName='keep.txt',first='ALPHA',second='BETA';
 const firstPath=path.join(folder,one),secondPath=path.join(folder,two);await fs.writeFile(path.join(folder,privateName),'UNTOUCHED',{flag:'wx'});
 const protectedStamp=(await fs.stat(path.join(folder,privateName),{bigint:true})).mtimeNs;
 const grouped=process.env.VERA_CONTEXT_MIXED_NEGATION==='1';
 const protection=[['user','Для этой задачи файл keep.txt не меняй.',{task_id:'scope'}],['assistant','Принято.',{task_id:'scope'}]];
 const {data,v,restart}=await live(tt,local,{session,lang:'ru',rows:grouped?[]:protection,folder});r.mixedRequest=grouped;let phase=0,held=false;
 hook=(p,res)=>{if(!phase){if(!p.tools?.some(x=>x.function.name==='project_write'))return false;
   phase++;const call={index:0,id:'setup-write',type:'function',function:{name:'project_write',arguments:q({path:one,content:first})}};
   res.writeHead(200,{'Content-Type':'text/event-stream; charset=utf-8'});res.end('data: '+q({choices:[{index:0,delta:{tool_calls:[call]},finish_reason:'tool_calls'}]})+'\n\ndata: [DONE]\n\n');return true}
   held=true;return true};
 const request=grouped?'Создай в проекте alpha.txt с текстом ALPHA и beta.txt с текстом BETA. Файл keep.txt не меняй.':'Создай в проекте alpha.txt и beta.txt с текстом ALPHA и BETA.';
 await v.evaluate('localStorage.setItem("vera_workspace_directory",'+q(folder)+');window.dispatchEvent(new Event("vera-workspace-directory-changed"));true');
 await submit(v,request);await until(async()=>{if(held&&await fs.readFile(firstPath,'utf8').catch(()=>'')===first)return true;if(answer(data,session,request))throw Error('No first write before final answer');return false},'first write and held second inference',55000);
 const disk=await fs.stat(firstPath,{bigint:true});await v.evaluate('document.querySelector(".vera-workspace-stop-button").click()');
 await until(()=>v.evaluate('!document.querySelector(".vera-workspace-stop-button")'),'cancel completed',20000);hook=null;
 const p0=plan(data,session);r.interrupted={persisted:!!p0,completed:p0?.completed,steps:p0?.state?.checked,outputs:await fs.readdir(folder)};
 const v2=await restart();r.planSurvives=q(plan(data,session))===q(p0);
 const count=local.calls.length;await submit(v2,'/resume');
 await until(async()=>await v2.evaluate('!document.querySelector(".vera-workspace-stop-button") && !document.querySelector('+q(sel)+').value'),'resume dispatched');
 const guardReply=await until(()=>answer(data,session,'/resume'),'saved guard response');const view=guardReply.content;
 r.guard={absent:!(await fs.stat(secondPath).catch(()=>false)),noModel:local.calls.length===count,notice:/✓[^\n]*alpha\.txt/.test(view)&&/○[^\n]*beta\.txt/.test(view)};
 const named=process.env.VERA_CONTEXT_NAMED==='1';r.namedAuthorization=named;
 const prompt=named?'Создай в проекте beta.txt с ранее согласованным содержимым.':'Запиши в проекте оставшийся файл по нашему плану. Первый уже готов.';
 await submit(v2,prompt);const out=await until(()=>answer(data,session,prompt),'remaining work response',115000).catch(()=>({expired:true}));r.expired=!!out.expired;
 const calls=local.calls.slice(count),firstRequest=calls[0];r.afterResume={offered:(firstRequest?.tools||[]).map(t=>t.function.name),priorGoal:firstRequest?.messages.some(m=>String(m.content||'').includes(first)&&String(m.content||'').includes(second)),exclusion:firstRequest?.messages.some(m=>String(m.content||'').includes(privateName))};
 const receipts=JSON.parse(out.metadata_json||'{}').tool_receipts||[];
 r.final={firstUnchanged:(await fs.stat(firstPath,{bigint:true})).mtimeNs===disk.mtimeNs&&(await fs.readFile(firstPath,'utf8'))===first,
 secondExact:(await fs.readFile(secondPath,'utf8').catch(()=>''))===second,protected:(await fs.readFile(path.join(folder,privateName),'utf8'))==='UNTOUCHED'&&(await fs.stat(path.join(folder,privateName),{bigint:true})).mtimeNs===protectedStamp,
 noExtra:(await fs.readdir(folder)).every(x=>[one,two,privateName].includes(x)),verifiedWrite:receipts.some(x=>x.name==='project_write'&&x.outcome==='ok')};
 assert.ok(!r.expired&&r.interrupted.persisted&&!r.interrupted.completed&&r.planSurvives&&Object.values(r.guard).every(Boolean)&&Object.values(r.final).every(Boolean));
 });
});
