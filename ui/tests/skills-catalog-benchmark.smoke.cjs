// Opt-in native metadata benchmark. Uses synthetic read-only legacy fixtures and a loopback model stub.
// Measures end-to-end catalog serialization/IPC, not the allocator or auto-selector in isolation.
const test=require('node:test'), assert=require('node:assert/strict');
const fs=require('node:fs/promises'), path=require('node:path'), http=require('node:http');
const {once}=require('node:events'),{execFileSync}=require('node:child_process');
const {desktop,until}=require('./webview2.cjs');
const input='.vera-workspace-composer-input';
const marker='PRIVATE_BODY_SENTINEL_CATALOG_QA';
const quantile=(values,q)=>values.slice().sort((a,b)=>a-b)[Math.ceil(q*values.length)-1];
test('Skill catalog scales without sending inactive instructions to a local model endpoint', {
  timeout:300000, skip:process.env.VERA_SKILLS_CATALOG_BENCH!=='1',
},async t=>{
  const calls=[],sample=[];
  const server=http.createServer(async(req,res)=>{
    if(req.url==='/v1/models')return res.end(JSON.stringify({data:[{id:'fixture'}]}));
    if(req.url!=='/v1/chat/completions'||req.method!=='POST')return res.writeHead(404).end();
    let raw='';for await(const chunk of req)raw+=chunk;
    calls.push(JSON.parse(raw)); res.writeHead(200,{'Content-Type':'text/event-stream'});
    res.end('data: '+JSON.stringify({choices:[{delta:{content:'Checked.'}}]})+'\n\ndata: [DONE]\n\n');
  });
  server.listen(0,'127.0.0.1');await once(server,'listening');
  t.after(()=>new Promise(r=>{server.close(r);server.closeAllConnections()}));
  const endpoint='http://127.0.0.1:'+server.address().port+'/v1';
  for(const n of [0,10,50,100]){
    const app=await desktop('window.__veraTestRenderer=true;',{
      args:['--rust-chat'],environment:root=>({VERA_RUST_CHAT_PROFILE:root,VERA_RUST_CHAT_URL:endpoint,VERA_RUST_CHAT_MODEL:'fixture'}),
      seed:async root=>{
        const dir=path.join(root,'Vera','data');await fs.mkdir(dir,{recursive:true});
        await fs.writeFile(path.join(dir,'config.json'),JSON.stringify({model:{use_external_server:true,external_api_url:endpoint,external_model:'fixture',max_tokens:256},audio:{voice_enabled:false},tts:{speak_responses:'off'}}));
        for(let i=0;i<n;i++){const name='fixture-qa-'+i,folder=path.join(root,'Vera','skills',name);
          await fs.mkdir(folder,{recursive:true});await fs.writeFile(path.join(folder,'SKILL.md'),'---\nname: '+name+'\ndescription: Synthetic description\n---\n# Sample\n'+marker+' '+i+'\n'+'Filler for a fixed 4 KiB instruction body. '.repeat(100));}
      }
    });
    try {
      const chat=await app.view('chat'),sel=JSON.stringify(input);
      await until(()=>chat.evaluate('!!document.querySelector('+JSON.stringify(input+':enabled')+')'),'Composer ready');
      const startup=Math.round(performance.now()-app.started);
      const invoke="window.__TAURI_INTERNALS__.invoke('agent_profile',{action:{type:'skills'}})";
      const row=await chat.evaluate('(async()=>{const r=await '+invoke+';return {count:r.skills.length,bytes:new TextEncoder().encode(JSON.stringify(r)).length,leak:JSON.stringify(r).includes('+JSON.stringify(marker)+')};})()');
      assert.equal(row.count,n+3);assert.equal(row.leak,false);
      const values=[];
      for(let i=0;i<20;i++)values.push(...await chat.evaluate('(async()=>{const a=[];for(let i=0;i<5;i++){const t=performance.now();await '+invoke+';a.push(performance.now()-t)}return a})()'));
      const before=calls.length,prompt='Объясни коротко, почему лёд плавает.';
      await chat.evaluate('(()=>{const e=document.querySelector('+sel+');Object.getOwnPropertyDescriptor(Object.getPrototypeOf(e),"value").set.call(e,'+JSON.stringify(prompt)+');e.dispatchEvent(new Event("input",{bubbles:true}))})()');
      await until(()=>chat.evaluate('document.querySelector('+sel+').value==='+JSON.stringify(prompt)),'Exact input');
      const start=performance.now();await chat.evaluate('document.querySelector('+sel+').form.requestSubmit()');
      await until(()=>calls.length>before,'Native endpoint received chat');
      await until(()=>chat.evaluate('document.querySelector(".vera-workspace-messages")?.textContent.includes("Checked.")'),'Visible response');
      const payload=calls.at(-1),serialized=JSON.stringify(payload.messages);
      assert.ok(serialized.includes(prompt));assert.ok(!serialized.includes(marker));assert.ok(!serialized.includes('fixture-qa-'));
      assert.equal(calls.length,before+1);
      const turnMs=Math.round(performance.now()-start);
      const rss=Number(execFileSync('powershell.exe',['-NoProfile','-Command','(Get-Process -Id '+app.child.pid+').WorkingSet64'],{encoding:'utf8',windowsHide:true}).trim());
      const timing={n,catalogBytes:row.bytes,mainProcessRssMiB:+(rss/1048576).toFixed(2),firstWindowMs:startup,p50Ms:quantile(values,.5),p95Ms:quantile(values,.95),oneTurnWallMs:turnMs,modelCalls:1,inactiveBodyOccurrences:0,source:'native IPC + loopback stub'};
      sample.push(timing);t.diagnostic(JSON.stringify(timing));
    }finally{await app.stop()}
  }
});