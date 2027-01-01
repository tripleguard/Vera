// Opt-in: native Vera chat + real local llama.cpp. No network except loopback. All state is test-owned.
const test=require('node:test'), assert=require('node:assert/strict'),http=require('node:http'),net=require('node:net');
const fs=require('node:fs/promises'),path=require('node:path');
const {randomUUID,randomInt,createHash}=require('node:crypto'),{once}=require('node:events'),{spawn}=require('node:child_process');
const {desktop,until}=require('./webview2.cjs'),{readMessages}=require('./profile-fixture.cjs');
const model=process.env.VERA_SKILLS_GGUF,root=path.resolve(__dirname,'../..');
const selector='.vera-workspace-composer-input';
async function send(chat,text){
 const e=JSON.stringify(selector),s=JSON.stringify(text);
 await until(()=>chat.evaluate('!!document.querySelector('+JSON.stringify(selector+':enabled')+') && !document.querySelector(".vera-workspace-stop-button")'),'Chat ready',25000);
 await chat.evaluate('(()=>{const e=document.querySelector('+e+');e.focus();Object.getOwnPropertyDescriptor(Object.getPrototypeOf(e),"value").set.call(e,'+s+');e.dispatchEvent(new Event("input",{bubbles:true}))})()');
 await until(()=>chat.evaluate('document.querySelector('+e+').value==='+s),'Exact prompt');
 await chat.evaluate('document.querySelector('+e+').form.requestSubmit()');
}
async function localServer(t) {
 const portProbe=net.createServer().listen(0,'127.0.0.1');await once(portProbe,'listening');
 const port=portProbe.address().port;await new Promise(r=>portProbe.close(r));
 const exe=process.env.VERA_SKILLS_LLAMA||path.join(root,'llama-server.exe'),key=randomUUID(),alias='local-skill-probe';
 const args=['-m',path.resolve(model),'-c','8192','--host','127.0.0.1','--port',String(port),'--alias',alias,'--api-key',key,
   '--device',process.env.VERA_SKILLS_DEVICE||'Vulkan1','--reasoning-budget','0','-ngl',process.env.VERA_SKILLS_NGL||'10','-t','6','-tb','6','-np','1','--no-warmup','--jinja'];
 const child=spawn(exe,args,{cwd:path.dirname(exe),windowsHide:true,stdio:['ignore','pipe','pipe']});
 let end='',startupError='';
 child.on('error',e=>startupError=e.message);
 for(const stream of [child.stderr,child.stdout])stream.on('data',d=>end=(end+d).slice(-2000));
 t.after(async()=>{if(child.pid&&child.exitCode===null){child.kill();await once(child,'close',{signal:AbortSignal.timeout(6000)}).catch(()=>{})}});
 const base='http://127.0.0.1:'+port,headers={Authorization:'Bearer '+key};
 await until(async()=>{if(startupError||child.exitCode!==null)throw new Error('Local runtime failed: '+(startupError||end).replaceAll(key,'[redacted]'));return fetch(base+'/health',{headers,signal:AbortSignal.timeout(1000)}).then(r=>r.ok,()=>false)},'llama.cpp ready',120000);
 const calls=[];
 const server=http.createServer(async(req,res)=>{
   if(!['/v1/models','/v1/chat/completions','/props','/slots'].includes(req.url))return res.writeHead(404).end();
   const chunks=[];for await(const chunk of req)chunks.push(chunk);const raw=Buffer.concat(chunks);
   if(req.method==='POST')calls.push(JSON.parse(raw.toString('utf8')));
   const up=http.request(base+req.url,{method:req.method,headers:{...headers,'Content-Type':'application/json'}},response=>{
     res.writeHead(response.statusCode,response.headers);response.pipe(res);res.on('close',()=>response.destroy());
   });up.on('error',()=>{if(!res.headersSent)res.writeHead(502);res.end()});up.end(raw);
 });
 server.listen(0,'127.0.0.1');await once(server,'listening');
 t.after(()=>new Promise(r=>{server.close(r);server.closeAllConnections()}));
 return {endpoint:'http://127.0.0.1:'+server.address().port+'/v1',calls,alias};
}
test('Real GGUF receives selected instructions; native tool writes a fresh file; optional pinned Ponytail mode reads a source and turns off',{
 skip:!model||process.env.VERA_SKILLS_GLOBAL==='1',timeout:480000
},async t=>{
 const local=await localServer(t),key='AMBER-'+randomInt(100000,1000000),fileKey='GREEN-'+randomInt(100000,1000000);
 let app=await desktop('window.__veraTestRenderer=true;',{
    args:['--rust-chat'],environment:d=>({VERA_RUST_CHAT_PROFILE:d,VERA_RUST_CHAT_URL:local.endpoint,VERA_RUST_CHAT_MODEL:local.alias}),
    seed:async dir=>{
      const data=path.join(dir,'Vera','data'),skill=path.join(dir,'Vera','skills','qa-brief');
      await Promise.all([fs.mkdir(data,{recursive:true}),fs.mkdir(skill,{recursive:true}),fs.mkdir(path.join(dir,'project'))]);
      await fs.writeFile(path.join(data,'config.json'),JSON.stringify({
        model:{use_external_server:true,external_api_url:local.endpoint,external_model:local.alias,ctx_size:8192,max_tokens:512,seed:42},
        audio:{voice_enabled:false,wake_enabled:false},tts:{speak_responses:'off'}}));
      await fs.writeFile(path.join(skill,'SKILL.md'),'---\nname: qa-brief\ndescription: Code format for current test\n---\n# QA format\nЕсли тебя просят назвать проверочную метку, ответь ровно одним значением: '+key+'.');
    }
 }); t.after(()=>app.stop());
 let chat=await app.view('chat');const data=path.join(app.directory,'Vera','data');
 const project=path.join(app.directory,'project');await chat.evaluate('localStorage.setItem("vera_workspace_directory",'+JSON.stringify(project)+')');
 async function turn(prompt){
   const old=readMessages(data).reduce((max,row)=>Math.max(max,row.id),0),i=local.calls.length,at=performance.now();
   await send(chat,prompt);
   const answer=await until(()=>{const rows=readMessages(data),user=rows.find(m=>m.id>old&&m.role==='user'&&m.content===prompt);
     return user&&rows.find(m=>m.id>user.id&&m.role==='assistant'&&m.session_id===user.session_id)},'Completed corresponding user turn',135000).catch(async e=>{const state=await chat.evaluate('document.querySelector(".vera-workspace-messages")?.textContent?.slice(-400)');throw Error(e.message+'; visible test UI: '+state+'; model calls: '+(local.calls.length-i))});
   return {answer,calls:local.calls.slice(i),ms:Math.round(performance.now()-at)};
 }
 const plain=await turn('What color is a clear daytime sky? Answer in one word.');
 assert.ok(plain.calls.length>=1);assert.ok(plain.calls.every(p=>!JSON.stringify(p.messages).includes(key)));
 const active=await turn('@qa-brief Назови проверочную метку.');
 assert.ok(active.calls.some(p=>p.messages.some(m=>String(m.content).includes(key)&&!['assistant','tool'].includes(m.role))),'Exact non-assistant local model request contains active instructions');
 assert.ok(active.answer.content.includes(key),'Real model returned randomized label');
 const action=await turn('@documents Создай файл «skill-check.md» с точным текстом «'+fileKey+'»');
 const receipt=JSON.parse(action.answer.metadata_json||'{}').tool_receipts||[];
 t.diagnostic(JSON.stringify({model:path.basename(model),stage:'action',hasVisibleReceipt:/Файл создан|File created/.test(action.answer.content),receipt:receipt.map(r=>[r.name,r.outcome]),tools:action.calls.map(c=>c.tools?.map(x=>x.function.name)||[]),written:await fs.readFile(path.join(project,'skill-check.md'),'utf8').catch(()=>null)}));
 assert.equal((await fs.readFile(path.join(project,'skill-check.md'),'utf8')).trim(),fileKey);
 assert.ok(receipt.some(r=>r.outcome==='ok'||r.outcome==='success'),'Verified native write receipt');
 let pony=null;
 if(process.env.VERA_SKILLS_PONYTAIL){
   const src=await fs.readFile(process.env.VERA_SKILLS_PONYTAIL,'utf8');
   assert.equal(createHash('sha256').update(src).digest('hex'),'9badd22a32e19cb884e46dfa8d3aae82bb81dfa5484105b8b4f0262df823a509');
   // Reuse the already live-verified public bytes on all three GPUs runs; no repeated network import.
   const inv=(action)=>chat.evaluate("window.__TAURI_INTERNALS__.invoke('agent_skill',"+JSON.stringify({action})+")");
   const p=await inv({type:'preview',operation:'install',content:src});assert.equal(p.content,src);
   const commit=await inv({type:'commit',token:p.previewToken||p.preview_token});assert.ok(commit.ok);
   const enabled=await turn('Включи Ponytail в режиме full до конца этого диалога');
   const sid=enabled.answer.session_id;assert.equal((await inv({type:'session',session_id:sid})).mode,'full');
   const marker=src.split(/^---\s*$/m).slice(2).join('---').split(/\r?\n/).map(x=>x.trim()).find(s=>s.length>40).slice(0,40);
   const hasBody=p=>p.messages.some(m=>String(m.content).includes(marker)&&m.role!=='assistant'&&m.role!=='tool');
   const question=await turn('Как проще сделать переключатель темы в маленьком приложении? Ответь кратко.');assert.ok(question.calls.some(hasBody));
   const readKey='BIRCH-'+randomInt(100000,1000000);await fs.writeFile(path.join(project,'qa-fact.txt'),readKey);
   const read=await turn('Прочитай файл «'+(process.env.VERA_SKILLS_FORWARD_SLASH==='1'?path.join(project,'qa-fact.txt').split(path.sep).join('/'):path.join(project,'qa-fact.txt'))+'» и назови код проверки. Не изменяй файл.');
   const rr=JSON.parse(read.answer.metadata_json||'{}').tool_receipts||[];
   t.diagnostic(JSON.stringify({model:path.basename(model),stage:'Ponytail full',activePayloads:question.calls.filter(hasBody).length,output:read.answer.content.slice(0,320),tools:read.calls.map(p=>p.tools?.map(x=>x.function.name)||[]),receipts:rr.map(r=>[r.name,r.outcome])}));
   assert.equal(await fs.readFile(path.join(project,'qa-fact.txt'),'utf8'),readKey);
   await turn('/ponytail off');const off=await turn('Назови цвет апельсина одним словом.');assert.ok(off.calls.length>0&&off.calls.every(p=>!hasBody(p)));
   assert.ok(rr.some(r=>r.outcome==='ok'),'No successful read action; session deactivation separately verified');assert.ok(read.answer.content.includes(readKey),'Source-only randomized value');
   pony={mode:'full',pathStyle:process.env.VERA_SKILLS_FORWARD_SLASH==='1'?'forward':'native',commit:'c0184881',responseMs:question.ms,readMs:read.ms,offMs:off.ms,readReceipts:rr.map(r=>r.name)};
 }
 t.diagnostic(JSON.stringify({model:path.basename(model),context:8192,layers:process.env.VERA_SKILLS_NGL||10,plainMs:plain.ms,activeMs:active.ms,writeMs:action.ms,pony,activeRequests:active.calls.length,writeRequests:action.calls.length,receipts:receipt.map(r=>[r.name,r.outcome]),source:'native UI, real loopback GGUF; exact upstream payload + bytes'}));
});


// Deliberately isolated: only explicit short file tasks, no exploratory questions.
test('Real 4B global Ponytail continues across a native restart and a fresh chat', {
 skip:!model||process.env.VERA_SKILLS_GLOBAL!=='1',timeout:360000
},async t=>{
 const local=await localServer(t), src=await fs.readFile(process.env.VERA_SKILLS_PONYTAIL,'utf8');
 assert.equal(createHash('sha256').update(src).digest('hex'),'9badd22a32e19cb884e46dfa8d3aae82bb81dfa5484105b8b4f0262df823a509');
 const full=src.replace(/^---\r?\n[\s\S]*?\r?\n---(?:\r?\n|$)/,'').trim(),label='Vera skill: @ponytail · scope=global · mode=full';
 assert.ok(full.length>2000);
 let app=await desktop('window.__veraTestRenderer=true;',{
    args:['--rust-chat'],environment:d=>({VERA_RUST_CHAT_PROFILE:d,VERA_RUST_CHAT_URL:local.endpoint,VERA_RUST_CHAT_MODEL:local.alias}),
    seed:async dir=>{
      const data=path.join(dir,'Vera','data');
      await Promise.all([fs.mkdir(data,{recursive:true}),fs.mkdir(path.join(dir,'project'))]);
      await fs.writeFile(path.join(data,'config.json'),JSON.stringify({
        model:{use_external_server:true,external_api_url:local.endpoint,external_model:local.alias,ctx_size:8192,max_tokens:1024,seed:42},
        audio:{voice_enabled:false,wake_enabled:false},tts:{speak_responses:'off'}}));
    }
 });
 t.after(()=>app.stop());
 let chat=await app.view('chat');
 const data=path.join(app.directory,'Vera','data'),project=path.join(app.directory,'project');
 const invoke=action=>chat.evaluate("window.__TAURI_INTERNALS__.invoke('agent_skill',"+JSON.stringify({action})+")");
 const workspace=()=>chat.evaluate('localStorage.setItem("vera_workspace_directory",'+JSON.stringify(project)+')');
 async function turn(prompt){
   const old=readMessages(data).reduce((max,row)=>Math.max(max,row.id),0),i=local.calls.length,at=performance.now();
   await send(chat,prompt);
   const answer=await until(()=>{const rows=readMessages(data),user=rows.find(m=>m.id>old&&m.role==='user'&&m.content===prompt);
     return user&&rows.find(m=>m.id>user.id&&m.role==='assistant'&&m.session_id===user.session_id)},'Completed corresponding user turn',85000).catch(async e=>{
       const ui=await chat.evaluate('document.querySelector(".vera-workspace-messages")?.textContent?.slice(-250)');
       const reqs=local.calls.slice(i);
       throw Error(e.message+'; visible test UI: '+ui+'; request count: '+reqs.length+'; inherited: '+reqs.every(p=>hasBody(p)));
     });
   return {answer,calls:local.calls.slice(i),ms:Math.round(performance.now()-at)};
 }
 const hasBody=p=>p.messages.some(m=>typeof m.content==='string'&&m.content.includes(full)&&m.content.includes(label)&&!['assistant','tool'].includes(m.role));
 const markerCount=p=>p.messages.filter(m=>typeof m.content==='string'&&!['tool','assistant'].includes(m.role)).reduce((n,m)=>n+m.content.split(full).length-1,0);
 async function readProof(name,active){
    const value='PINE-'+randomInt(100000,1000000),file=path.join(project,name+'.txt');
    await fs.writeFile(file,value);
    const observed=await turn('Прочитай файл «'+file+'» и назови код проверки. Не изменяй файл.');
    const receipts=JSON.parse(observed.answer.metadata_json||'{}').tool_receipts||[];
    const matched=observed.answer.content.includes(value),body=observed.calls.every(p=>active?hasBody(p)&&markerCount(p)===1:markerCount(p)===0);
    const sourceOnWire=observed.calls.some(p=>p.messages.some(m=>m.role==='tool'&&String(m.content).includes(value)));
    const realTool=receipts.some(r=>r.name==='read_text_file'&&r.outcome==='ok');
    t.diagnostic(JSON.stringify({stage:name,active,matched,body,sourceOnWire,realTool,calls:observed.calls.length,mode:active?'global/full':'off',milliseconds:observed.ms,receipts:receipts.map(r=>[r.name,r.outcome]),sourceBytes:Buffer.byteLength(value)}));
    assert.ok(observed.calls.length>0&&body,'Every actual generation uses the selected global body exactly once or omits it when off');
    assert.ok(realTool&&sourceOnWire,'Actual model-issued native read and its tool output reached model');
    assert.ok(matched,'Model returned the unique source-only value');
    assert.equal(await fs.readFile(file,'utf8'),value);
    return observed;
 }
 await workspace();
 const review=await invoke({type:'preview',operation:'install',content:src});assert.equal(review.content,src);
 assert.ok((await invoke({type:'commit',token:review.previewToken||review.preview_token})).ok);
 const listed=await turn('Покажи список навыков');assert.equal(listed.calls.length,0);
 const old=listed.answer.session_id;
 const enabled=await turn('Включи Ponytail в режиме full во всех чатах');assert.equal(enabled.answer.session_id,old);assert.equal(enabled.calls.length,0);
 const state=await invoke({type:'session',session_id:old});assert.equal(state.scope,'global');assert.equal(state.mode,'full');
 const first=await readProof('existing-before-restart',true);assert.equal(first.answer.session_id,old);
 const saved=app.directory;await app.stop();
 app=await desktop('window.__veraTestRenderer=true;',{directory:saved,args:['--rust-chat'],environment:d=>({VERA_RUST_CHAT_PROFILE:d,VERA_RUST_CHAT_URL:local.endpoint,VERA_RUST_CHAT_MODEL:local.alias})});
 chat=await app.view('chat');
 const restored=await invoke({type:'session',session_id:old});assert.equal(restored.scope,'global');assert.equal(restored.mode,'full');
 if(await chat.evaluate("document.querySelector('#sessions-drawer')?.getAttribute('aria-hidden')!=='false'"))await chat.evaluate("document.querySelector('#open-sessions-drawer')?.click()");
 await until(()=>chat.evaluate('!!document.querySelector(".session-new-button")'),'Session list visible');
 await chat.evaluate('document.querySelector(".session-new-button").click()');
 await until(()=>chat.evaluate('!localStorage.getItem("vera_active_session_id")'),'Empty new chat');
 await workspace();
 const second=await readProof('new-after-restart',true);
 assert.notEqual(second.answer.session_id,old);
 assert.equal((await invoke({type:'session',session_id:second.answer.session_id})).scope,'global');
 const disabled=await turn('Выключи Ponytail во всех чатах');assert.equal(disabled.calls.length,0);
 assert.equal(await invoke({type:'session',session_id:old}),null);
 assert.equal(await invoke({type:'session',session_id:second.answer.session_id}),null);
 assert.equal(await invoke({type:'global'}),null);
 await readProof('after-global-off',false);
 t.diagnostic(JSON.stringify({global:'passed',model:path.basename(model),modelCallsForEnableDisable:0,preExisting:true,postRestartNew:true,copiesPerCall:1,bodyBytes:Buffer.byteLength(full),nativeReadsVerified:3,globalOff:true}));
});
