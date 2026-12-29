// Independent native WebView2 regression: exact request vs reconstructed current context.
// The profile, project files and model endpoint are synthetic and local to this test.
const test=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs/promises');
const http=require('node:http');
const {once}=require('node:events');
const path=require('node:path');
const {desktop,until,createSmokeDirectory}=require('./webview2.cjs');
const {seedHistory,readMessages}=require('./profile-fixture.cjs');

const q=JSON.stringify,trigger='.ctx-trigger',panel='.workspace-panel .ctx-panel',dialog='dialog.ctx-dialog[open]';
const category=name=>'[data-ctx-category='+q(name)+']';
const activeSource='[data-ctx-source][aria-current=true]';
const text=(chat,css)=>chat.evaluate('document.querySelector('+q(css)+')?.textContent||""');
const exists=(chat,css,why=css)=>until(()=>chat.evaluate('!!document.querySelector('+q(css)+')').catch(()=>false),why,15000);
const wait=(chat,expr,why)=>until(()=>chat.evaluate('Boolean('+expr+')').catch(()=>false),why,15000);
async function click(chat,css){await exists(chat,css);await chat.evaluate('document.querySelector('+q(css)+').click()');}
async function key(chat,key,code){for(const type of ['keyDown','keyUp'])await chat.command('Input.dispatchKeyEvent',{type,key,code:key,windowsVirtualKeyCode:code,...(type==='keyDown'&&key==='Enter'?{text:'\r',unmodifiedText:'\r'}:{})});}
async function press(chat,css){await exists(chat,css);await chat.evaluate('document.querySelector('+q(css)+').focus()');await key(chat,'Enter',13);}
async function open(chat){if(!await chat.evaluate('!!document.querySelector('+q(panel)+')'))await press(chat,trigger);await exists(chat,panel);}
async function closeDialog(chat){await key(chat,'Escape',27);await wait(chat,'!document.querySelector('+q(dialog)+')','Escape dismisses source dialog only');assert.ok(await chat.evaluate('!!document.querySelector('+q(panel)+')'),'The dock stays open');}
async function closePanel(chat){if(await chat.evaluate('!!document.querySelector('+q(panel)+')')){await chat.evaluate('document.querySelector('+q(panel)+').focus()');await key(chat,'Escape',27);await wait(chat,'!document.querySelector('+q(panel)+')','Escape dismisses dock');}}
async function prompt(chat,message){
    const sel='.vera-workspace-composer-input';
    await exists(chat,sel+':enabled');
    await chat.evaluate('(()=>{const e=document.querySelector('+q(sel)+');e.focus();Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value").set.call(e,'+q(message)+');e.dispatchEvent(new Event("input",{bubbles:true}));})()');
    await wait(chat,'document.querySelector('+q(sel)+').value==='+q(message),'Synthetic user input ready');
    await click(chat,'.composer-send');
}
async function screenshot(chat,name){
    const dir=process.env.VERA_CONTEXT_RECOVERY_SCREENSHOTS;if(!dir)return;
    await fs.mkdir(dir,{recursive:true});
    const {data}=await chat.command('Page.captureScreenshot',{format:'png',captureBeyondViewport:false});
    await fs.writeFile(path.join(dir,name+'.png'),Buffer.from(data,'base64'));
}
async function copyCheck(chat,expected){
    await chat.evaluate('(()=>{window.__ctxCopied=null;Object.defineProperty(navigator,"clipboard",{configurable:true,value:{writeText:async t=>{window.__ctxCopied=t;}}});})()');
    await press(chat,'[data-ctx-copy]');
    await wait(chat,'window.__ctxCopied==='+q(expected),'Keyboard copy returns actual selected source');
}
async function ringOnly(chat){
    await exists(chat,trigger+'[data-source="estimate"]');
    const ring=await chat.evaluate('(()=>{const b=document.querySelector(".ctx-trigger"),r=b.getBoundingClientRect();return {text:b.textContent.trim(),svg:!!b.querySelector("svg"),aria:b.getAttribute("aria-label"),title:b.title,width:r.width,height:r.height};})()');
    assert.equal(ring.text,'','Only the ring is visible; no Context/percentage text');
    assert.ok(ring.svg&&ring.width>0&&ring.height>0);
    assert.match(ring.aria,/Контекст|Context/i);
    assert.match(ring.title,/Контекст|Context/i);
    assert.match(ring.aria,/\d/,'Screen reader still exposes the actual occupancy value');
}

test('Native recovered context rows open current data after restart without pretending it is the old raw request',{timeout:140000},async()=>{
    const directory=await createSmokeDirectory('vera-context-recovery-'),data=path.join(directory,'Vera','data');
    const a=path.join(directory,'recovery-a'),b=path.join(directory,'recovery-b'),session='ctx-recovery-native';
    const oldRules='QA-RECOVERY-A-ORIGINAL. Use concise local project notes.';
    const currentRules='QA-RECOVERY-A-CURRENT. Current rules are read after reopening the project.';
    const otherRules='QA-RECOVERY-B. Different project; never reuse A rules.';
    const first='QA-HISTORY-731. Keep the example dashboard entirely local.';
    const second='QA-HISTORY-732. Explain how the local interface should handle a narrow window.';
    const calls=[];
    const server=http.createServer(async(req,res)=>{
        if(req.method==='GET'&&req.url==='/v1/models')return res.end(JSON.stringify({data:[{id:'recovery-fixture'}]}));
        if(req.method!=='POST'||req.url!=='/v1/chat/completions')return res.writeHead(404).end();
        const chunks=[];for await(const chunk of req)chunks.push(chunk);
        const payload=JSON.parse(Buffer.concat(chunks).toString('utf8'));calls.push(payload);
        const answer='QA-REPLY-'+calls.length+'. This is an isolated response about a local example.';
        res.writeHead(200,{'Content-Type':'text/event-stream; charset=utf-8'});
        res.write('data: '+JSON.stringify({choices:[{delta:{content:answer}}]})+'\n\n');
        if(payload.messages.some(m=>m.role==='user'&&m.content?.includes('QA-STREAM-733')))await new Promise(r=>setTimeout(r,1800));
        res.end('data: '+JSON.stringify({choices:[],usage:{prompt_tokens:120,completion_tokens:10,total_tokens:130}})+'\n\ndata: [DONE]\n\n');
    });
    server.listen(0,'127.0.0.1');await once(server,'listening');
    const endpoint='http://127.0.0.1:'+server.address().port+'/v1';
    const options={directory,args:['--rust-chat'],environment:d=>({VERA_RUST_CHAT_PROFILE:d,VERA_RUST_CHAT_URL:endpoint,VERA_RUST_CHAT_MODEL:'recovery-fixture'})};
    const boot='localStorage.setItem("vera_active_session_id",'+q(session)+');';
    let app,chat,widget,workspace=a;
    const ipc=action=>chat.evaluate('window.__TAURI_INTERNALS__.invoke("agent_session",{action:'+q(action)+'})');
    const state=()=>ipc({type:'context_state',session_id:session,workspace});
    const exact=(report,id,w=workspace,s=session)=>ipc({type:'context_raw',session_id:s,workspace:w,epoch:report.epoch,task_id:report.task_id,step:report.step,id});
    const preview=(state,id,w=workspace,s=session)=>ipc({type:'context_source_preview',session_id:s,workspace:w,epoch:state.epoch,id});
    const missing=async fn=>{try{return await fn()===null;}catch{return true;}};
    const selectWorkspace=async folder=>{
        workspace=await chat.evaluate('(async()=>{const p=await window.veraDesktop.invoke("workspace-confirm-folder",'+q(folder)+');localStorage.setItem("vera_workspace_directory",p);window.dispatchEvent(new Event("vera-workspace-directory-changed"));return p;})()');
        return state();
    };
    const next=async message=>{
        await closePanel(chat);
        const count=calls.length;await prompt(chat,message);
        await until(()=>calls.length>count,'Actual provider request',20000);
        await until(()=>readMessages(data,session).at(-1)?.content.includes('QA-REPLY-'+(count+1)+'.'),'Synthetic assistant reply committed',20000);
        return until(async()=>{const x=await state();return x.report?.fragments?.length&&x.report?.task_id&&x.report?.step!==undefined?x:false;},'Exact raw report available',15000);
    };
    const showRow=async(kind,mode,loader)=>{
        await open(chat);await wait(chat,mode==='raw'?'/Исходный контекст|Raw context/i.test(document.querySelector("[data-ctx-raw]")?.textContent||"")':'/Предпросмотр|Preview/i.test(document.querySelector("[data-ctx-raw]")?.textContent||"")','Correct exact/preview dock mode loaded');await press(chat,category(kind));await exists(chat,dialog+'[data-ctx-mode='+q(mode)+']',kind+' opens '+mode+' dialog');
        const id=await until(()=>chat.evaluate('document.querySelector('+q(activeSource)+')?.dataset.ctxSource'),'Selected raw source');
        const value=await loader(id);
        assert.ok(value&&typeof value.text==='string'&&value.text.length>0,kind+' opens actual nonempty source');
        await wait(chat,'document.querySelector(".ctx-dialog pre")?.textContent==='+q(value.text),'Displayed text equals native IPC response');
        assert.equal(await text(chat,'.ctx-dialog pre'),value.text);
        return {id,value};
    };
    try{
        app=await desktop(boot,{...options,seed:async()=>{
            await fs.mkdir(data,{recursive:true});await fs.mkdir(a);await fs.mkdir(b);
            await fs.writeFile(path.join(a,'AGENTS.md'),oldRules);await fs.writeFile(path.join(b,'AGENTS.md'),otherRules);
            await fs.writeFile(path.join(data,'config.json'),JSON.stringify({
                interface:{language:'ru'},model:{use_external_server:true,external_api_url:endpoint,external_model:'recovery-fixture',ctx_size:8192,max_tokens:256,auto_compact:true},
                audio:{voice_enabled:false,wake_enabled:false},tts:{speak_responses:'off'}
            }));
            seedHistory(data,{id:session,title:'Recovered context synthetic',messages:[['user','Seeded note.',{task_id:'seed-1'}],['assistant','Seeded answer.',{task_id:'seed-1'}]]});
        }});
        chat=await app.view('chat');widget=await app.view('widget');
        await chat.command('Emulation.setDeviceMetricsOverride',{width:1180,height:770,deviceScaleFactor:1,mobile:false});
        await widget.evaluate('window.veraDesktop.send("theme-updated","daylight");true');
        await wait(chat,'document.documentElement.dataset.veraTheme==="daylight"','Light theme');
        await selectWorkspace(a);await ringOnly(chat);
        await next(first);const sent=await next(second),report=sent.report,payload=calls.at(-1),oldEpoch=sent.epoch;
        assert.ok(payload.messages.some(m=>m.role==='user'&&m.content.includes(first)),'Model actually received history');
        assert.ok(payload.messages.some(m=>m.role==='user'&&m.content.includes(oldRules)),'Model actually received project instructions');
        await ringOnly(chat);
        const h=await showRow('history','raw',id=>exact(report,id));
        assert.match(h.id,/^f/);
        const hist=report.fragments.find(f=>f.id===h.id);
        assert.ok(hist&&payload.messages.some(m=>m.role===hist.role&&typeof m.content==='string'&&m.content.includes(h.value.text)),'Exact history source matches provider payload');
        await copyCheck(chat,h.value.text);
        await screenshot(chat,'recovery-before-exact-history-ru');
        await closeDialog(chat);
        const sys=await showRow('system','raw',id=>exact(report,id));
        assert.match(sys.id,/^f/);assert.notEqual(sys.id,h.id);
        assert.ok(payload.messages.some(m=>m.role==='system'&&m.content.includes(sys.value.text)),'Exact system source matches provider payload');
        assert.ok(!/Предпросмотр контекста|Context preview/i.test(await text(chat,'.ctx-dialog h2')));
        await closeDialog(chat);
        const known=await state();assert.equal(known.occupancy.auto_compaction.enabled,true);
        if(known.occupancy.window_source==='configured'){
            assert.equal(known.occupancy.auto_compaction.threshold_tokens,null);
            assert.equal(known.occupancy.auto_compaction.status,'unknown_window');
            assert.equal(await chat.evaluate('!!document.querySelector("[data-ctx-auto-threshold]")'),false,'Unknown external window does not fabricate a threshold');
        }
        await closePanel(chat);
        const previousCalls=calls.length;
        await prompt(chat,'QA-STREAM-733. Confirm the local example in one sentence.');
        await until(()=>calls.length>previousCalls,'Streaming provider turn started',20000);
        const live=await until(async()=>{const x=await state();return x.report?.task_id&&x.report.task_id!==report.task_id&&x.report.fragments?.length?x:false;},'New streaming request sources');
        const openDuring=await showRow('system','raw',id=>exact(live.report,id));
        await until(()=>readMessages(data,session).at(-1)?.content.includes('QA-REPLY-'+(previousCalls+1)+'.'),'Final assistant reply persisted while dialog open',20000);
        await new Promise(r=>setTimeout(r,350));
        assert.ok(await chat.evaluate('!!document.querySelector('+q(dialog+'[data-ctx-mode="raw"]')+')'),'Same-request raw dialog stays open when the assistant history is saved');
        assert.equal(await text(chat,'.ctx-dialog pre'),openDuring.value.text,'Selected exact source does not jump on history refresh');
        await closeDialog(chat);
        const count=calls.length;
        await app.stop();app=null;
        await fs.writeFile(path.join(a,'AGENTS.md'),currentRules);
        app=await desktop(boot,options);chat=await app.view('chat');widget=await app.view('widget');
        await chat.command('Emulation.setDeviceMetricsOverride',{width:1180,height:770,deviceScaleFactor:1,mobile:false});
        await selectWorkspace(a);await ringOnly(chat);
        const restored=await state();
        assert.equal(restored.report,null,'A process restart cannot reconstruct an old exact request');
        assert.ok(restored.occupancy.preview?.some(f=>f.kind==='history'&&f.available),'Recovered history has real preview descriptors');
        assert.ok(restored.occupancy.preview?.some(f=>f.kind==='system'&&f.available),'Recovered system has real preview descriptors');
        assert.ok(await missing(()=>exact(report,h.id)),'The old raw request ID is unavailable');
        assert.ok(await missing(()=>preview(restored,h.id)),'Preview endpoint cannot be used with an old raw ID');
        assert.equal(calls.length,count,'Restoring and inspecting never invoke the model');
        const recoveredH=await showRow('history','preview',id=>preview(restored,id));
        assert.match(recoveredH.id,/^p/);
        assert.match(recoveredH.value.text,/QA-HISTORY-73[12]|QA-REPLY-[12]/,'Recovered history includes actual SQLite chat data');
        assert.match(await text(chat,'.ctx-dialog'),/Исходный запрос недоступен|The original request is unavailable/i,'Preview never claims exact past request');
        await copyCheck(chat,recoveredH.value.text);
        await screenshot(chat,'recovery-after-history-ru');
        await closeDialog(chat);
        const recoveredSys=await showRow('system','preview',id=>preview(restored,id));
        assert.match(recoveredSys.id,/^p/);
        assert.notEqual(recoveredSys.id,recoveredH.id);
        await screenshot(chat,'recovery-after-system-ru');
        await closeDialog(chat);
        const recoveredRules=await showRow('project_rules','preview',id=>preview(restored,id));
        assert.ok(recoveredRules.value.text.includes(currentRules),'Preview uses the actual current rules');
        assert.doesNotMatch(recoveredRules.value.text,/QA-RECOVERY-A-ORIGINAL/);
        // Switch project while a preview dialog is open. The old scoped result
        // must not remain visible, even if IDs are reused for new preview rows.
        const switched=await selectWorkspace(b);
        await wait(chat,'!document.querySelector('+q(dialog)+')','Project change dismisses stale source dialog');
        assert.notEqual(switched.epoch,restored.epoch);
        assert.ok(await missing(()=>preview(restored,recoveredRules.id,a,session)),'Old workspace preview ID rejected');
        const newRules=await showRow('project_rules','preview',id=>preview(switched,id));
        assert.ok(newRules.value.text.includes(otherRules));
        assert.doesNotMatch(newRules.value.text,/QA-RECOVERY-A/);
        await closeDialog(chat);await closePanel(chat);
        await chat.evaluate('window.__TAURI_INTERNALS__.invoke("agent_profile",{action:{type:"set_language",language:"en"}})');
        await chat.command('Page.reload',{ignoreCache:true});
        await wait(chat,'document.documentElement.lang==="en"','English locale');
        await selectWorkspace(b);await ringOnly(chat);
        await widget.evaluate('window.veraDesktop.send("theme-updated","obsidian");true');
        await wait(chat,'document.documentElement.dataset.veraTheme==="obsidian"','Dark theme');
        const en=await state();
        await showRow('system','preview',id=>preview(en,id));
        assert.match(await text(chat,'.ctx-dialog h2'),/Context preview/i);
        await chat.command('Emulation.setDeviceMetricsOverride',{width:320,height:700,deviceScaleFactor:1,mobile:false});
        const bounds=await chat.evaluate('(()=>{const r=document.querySelector(".ctx-dialog").getBoundingClientRect();return {left:r.left,right:r.right,top:r.top,bottom:r.bottom,w:innerWidth,h:innerHeight};})()');
        assert.ok(bounds.left>=-1&&bounds.right<=bounds.w+1&&bounds.top>=-1&&bounds.bottom<=bounds.h+1,JSON.stringify(bounds));
        await screenshot(chat,'recovery-system-en-320');
        await closeDialog(chat);await closePanel(chat);
        await chat.command('Emulation.setDeviceMetricsOverride',{width:1180,height:770,deviceScaleFactor:1,mobile:false});
        if(!await chat.evaluate('!!document.querySelector(".session-new-button")'))await click(chat,'[aria-label="Show sessions"], [aria-label="Показать сессии"]');
        await click(chat,'.session-new-button');await wait(chat,'!localStorage.getItem("vera_active_session_id")','Fresh session selected');await ringOnly(chat);
        await open(chat);
        assert.equal(await chat.evaluate('document.querySelectorAll('+q(category('history'))+').length'),0,'Fresh session cannot show the old history row');
        const fresh=await ipc({type:'context_empty'});
        assert.ok(fresh.occupancy.preview?.some(f=>f.kind==='system'&&f.available),'Fresh empty session has inspectable current system');
        assert.ok(await missing(()=>preview(en,recoveredH.id,workspace,null)),'Wrong session preview cannot return old data');
        assert.equal(calls.length,count,'No extra model submissions for restart/navigate/inspect/copy');
        // Original persisted user records are not modified by context inspection.
        assert.ok(readMessages(data,session).some(m=>m.role==='user'&&m.content===first));
        assert.ok(readMessages(data,session).some(m=>m.role==='user'&&m.content===second));
        void oldEpoch;
    }finally{if(app)await app.stop();server.closeAllConnections();await new Promise(r=>server.close(r));}
});
