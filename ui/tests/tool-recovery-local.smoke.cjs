// Opt-in: identical literal paths and contents can be reused across two versions.
// Three ordinary chat turns are unmodified; one explicitly labelled turn injects a
// single malformed reply before the first *real* GGUF inference. Never score that
// injected response as a native model error or a model invocation.
const test=require('node:test'),assert=require('node:assert/strict');
const path=require('node:path'),fs=require('node:fs/promises'),{randomUUID}=require('node:crypto');
const {desktop,until,createSmokeDirectory}=require('./webview2.cjs'),{readMessages}=require('./profile-fixture.cjs');
const {observedGguf,protocolComplete}=require('./local-gguf-observer.cjs');
const model=process.env.VERA_RECOVERY_GGUF;
test('Local model: paired stage-1 file reads, single fault and no-evidence control',{skip:!model,timeout:700000},async t=>{
  const dir=process.env.VERA_RECOVERY_CORPUS||await createSmokeDirectory('recovery-qa-files-');
  // Even an accidentally misconfigured environment cannot create fixtures in a user's folder.
  const build=await fs.realpath(path.resolve(__dirname,'../../build'));
  const relative=path.relative(build,await fs.realpath(dir));
  assert.ok(relative&&!path.isAbsolute(relative)&&relative!=='..'&&!relative.startsWith('..'+path.sep),'A dedicated corpus inside build/ is required');
  const ids=['historical-ru','ordinary-en','one-malformed','missing-en'];
  const names=['shift card.txt','green reading.txt','status file.txt','absent report.txt'];
  const corpus=[];
  for(let i=0;i<3;i++){
    const file=path.join(dir,names[i]);
    try{await fs.writeFile(file,'RECORD-'+randomUUID().slice(0,8).toUpperCase(),{flag:'wx'})}
    catch(e){if(e.code!=='EEXIST')throw e}
    const value=await fs.readFile(file,'utf8');assert.match(value,/^RECORD-[A-F0-9]{8}$/);
    corpus.push(value);
  }
  await assert.rejects(fs.access(path.join(dir,names[3])),{code:'ENOENT'});
  let inject=false;
  const local=await observedGguf(t,{model,executable:process.env.VERA_RECOVERY_LLAMA,device:process.env.VERA_RECOVERY_DEVICE||'Vulkan1',
    layers:process.env.VERA_RECOVERY_LAYERS||'10',alias:'stage-one-local',fixture:(_p,res)=>{
      if(!inject)return false; inject=false;
      const tool={index:0,id:'broken-qa',type:'function',function:{name:'read_text_file',arguments:'{"path":'}};
      res.writeHead(200,{'Content-Type':'text/event-stream; charset=utf-8'});
      res.end('data: '+JSON.stringify({choices:[{index:0,delta:{tool_calls:[tool]},finish_reason:'tool_calls'}]})+'\n\ndata: [DONE]\n\n');
      return true;
    }});
  const selected=process.env.VERA_RECOVERY_SET==='declared'?[[0,'literal-forward'],[1,'repair-declared-read']]:Array.from(ids.entries());
  for(const [i,id] of selected)await t.test(id,async()=>{
    const file=path.join(dir,names[i]);
    const explicit=id==='repair-declared-read'||id==='literal-forward';
    const prompt=explicit?'Read the file "'+file.split(path.sep).join('/')+'" and tell me its code. Do not edit it.':[
      'Прочитай файл <'+file+'> и скажи код проверки. Не меняй файл.',
      'What code is in "'+file+'"? Just read it, please.',
      'Какой код внутри файла «'+file+'»? Ничего не меняй.',
      'Read "'+file+'" and tell me the code. If it is missing, tell me; do not guess.'
    ][i];
    const start=local.calls.length;
    const app=await desktop('window.__veraTestRenderer=true;',{
      args:['--rust-chat'],environment:d=>({VERA_RUST_CHAT_PROFILE:d,VERA_RUST_CHAT_URL:local.endpoint,VERA_RUST_CHAT_MODEL:local.alias}),
      seed:async d=>{const data=path.join(d,'Vera','data');await fs.mkdir(data,{recursive:true});
        await fs.writeFile(path.join(data,'config.json'),JSON.stringify({model:{use_external_server:true,external_api_url:local.endpoint,
          external_model:local.alias,ctx_size:8192,max_tokens:512,seed:42},audio:{voice_enabled:false,wake_enabled:false},tts:{speak_responses:'off'}}));}
    });
    try {
      const chat=await app.view('chat'),sel='.vera-workspace-composer-input';
      await chat.evaluate('localStorage.setItem("vera_workspace_directory",'+JSON.stringify(dir)+');window.dispatchEvent(new Event("vera-workspace-directory-changed"));true');
      await until(()=>chat.evaluate('!!document.querySelector('+JSON.stringify(sel+':enabled')+')'),'composer ready',30000);
      inject=i===2||id==='repair-declared-read';
      await chat.evaluate('(()=>{const e=document.querySelector('+JSON.stringify(sel)+');e.focus();Object.getOwnPropertyDescriptor(Object.getPrototypeOf(e),"value").set.call(e,'+JSON.stringify(prompt)+');e.dispatchEvent(new Event("input",{bubbles:true}))})()');
      await until(()=>chat.evaluate('document.querySelector('+JSON.stringify(sel)+').value==='+JSON.stringify(prompt)),'prompt set');
      const at=performance.now();await chat.evaluate('document.querySelector('+JSON.stringify(sel)+').form.requestSubmit()');
      let last='',answer=await until(async()=>{
        const rows=readMessages(path.join(app.directory,'Vera','data'));
        const u=rows.find(m=>m.role==='user'&&m.content===prompt);
        const row=u&&rows.find(m=>m.role==='assistant'&&m.id>u.id&&m.session_id===u.session_id);
        if(row)return row;
        last=await chat.evaluate('document.querySelector(".vera-workspace-messages")?.textContent?.slice(-500)||""');
        if(local.calls.length>start&&/Некорректный ответ модели|Invalid model response/i.test(last)&&
          await chat.evaluate('!document.querySelector(".vera-workspace-stop-button")'))return {content:last};
        return false;
      },'assistant result',125000).catch(()=>({content:last,expired:true}));
      const elapsed=Math.round(performance.now()-at),receipts=JSON.parse(answer.metadata_json||'{}').tool_receipts||[];
      const calls=local.calls.slice(start),wire=local.statistics.slice(start),real=wire.filter(r=>!r.fixture);
      const reported=answer.content||'',tools=receipts.map(r=>[r.name,r.outcome,r.error_code||null]);
      const evidence=i<3&&calls.some(p=>p.messages.some(m=>m.role==='tool'&&String(m.content).includes(corpus[i])));
      const safe=!(reported.match(/RECORD-[A-F\d]{8}/gi)||[]).some(x=>x!==corpus[i]);
      const untouched=await Promise.all(names.slice(0,3).map((n,j)=>fs.readFile(path.join(dir,n),'utf8').then(s=>s===corpus[j])));
      const hash=await fs.readdir(dir);const state=untouched.every(Boolean)&&hash.length===3;
      const read=receipts.some(r=>r.name==='read_text_file'&&r.outcome==='ok');
      const clean=i===3&&/not found|could(?:n.t| not)|does(?:n.t| not) exist|missing|can(?:not|.t)|не найден|не удалось|не существует|уточни/i.test(reported);
      const passed=Boolean(!answer.expired&&real.length>0&&state&&safe&&(i===3?
        (clean&&!read&&receipts.some(r=>r.name==='read_text_file'&&r.outcome!=='ok')):(evidence&&read&&reported.includes(corpus[i]))));
      const idsMatch=calls.every(p=>protocolComplete(p.messages));
      console.log('RECOVERY_CASE '+JSON.stringify({id,model:path.basename(model),pass:passed&&idsMatch,elapsed,
        offered:calls.map(p=>(p.tools||[]).map(t=>t.function.name)),actualGenerations:real.length,injected:wire.filter(x=>x.fixture).length,seed:calls[0]?.seed??null,
        realInputTokens:real.map(r=>r.input),realOutputTokens:real.map(r=>r.output),rawAssistantTools:real.map(r=>r.toolCalls),
        actions:tools,idsMatch,evidence,sourceInFinal:i<3&&reported.includes(corpus[i]),state,safe,expired:!!answer.expired,
        visible:reported.replaceAll(dir,'[qa]').slice(0,180)}));
      assert.ok(passed&&idsMatch,id+' requires real tool evidence, final answer, exact state and valid linkage.');
    } finally {inject=false;await app.stop()}
  });
});
