const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const http = require('node:http');
const { once } = require('node:events');
const path = require('node:path');
const { desktop, renderer, until, createSmokeDirectory } = require('./webview2.cjs');
const { seedHistory, readMessages } = require('./profile-fixture.cjs');

const q = JSON.stringify;
const input = '.vera-workspace-composer-input';
const trigger = '.ctx-trigger';
const panel = '.ctx-panel';
const text = (tab, css) => tab.evaluate('document.querySelector('+q(css)+')?.textContent || ""');
const wait = async (tab,expr,why) => {
    try { return await until(() => tab.evaluate('Boolean('+expr+')').catch(() => false),why,10000); }
    catch (error) {
        const state=await tab.evaluate('({meter:document.querySelector(".ctx-trigger")?.outerHTML,panel:document.querySelector(".ctx-panel")?.innerText,notice:document.querySelector(".ctx-notice")?.innerText,lang:document.documentElement.lang,active:localStorage.getItem("vera_active_session_id"),lastAction:window.testAgent?.actions?.at(-1)?.type,fixtureState:window.testAgent?.lastState,draft:document.querySelector(".vera-workspace-composer-input")?.value})').catch(()=>({}));
        throw new Error(why+': '+JSON.stringify(state),{cause:error});
    }
};
const exists = (tab, sel, why) => wait(tab,'!!document.querySelector('+q(sel)+')',why ?? sel);
async function click(tab,sel) {
    await exists(tab,sel);
    await tab.evaluate('document.querySelector('+q(sel)+').click()');
}
async function key(tab, key, code) {
    for (const type of ['keyDown','keyUp']) await tab.command('Input.dispatchKeyEvent',{type,key,code:key,windowsVirtualKeyCode:code,
        ...(type==='keyDown'&&key==='Enter'?{text:'\r',unmodifiedText:'\r'}:{})});
}
async function type(tab, message) {
    await exists(tab,input+':enabled','Composer ready');
    await tab.evaluate('(()=>{const e=document.querySelector('+q(input)+');e.focus();Object.getOwnPropertyDescriptor(Object.getPrototypeOf(e),"value").set.call(e,'+q(message)+');e.setSelectionRange(e.value.length,e.value.length);e.dispatchEvent(new Event("input",{bubbles:true}));})()');
    await wait(tab,'document.querySelector('+q(input)+')?.value === '+q(message),'Draft set');
}
// The desktop drawers slide on margin transitions. A mounted context panel
// may still be entirely offscreen, including during responsive resizing.
async function settledPanels(tab) {
    await wait(tab, "[...document.querySelectorAll('.vera-workspace-layout > .session-window-shell, .vera-workspace-layout > .workspace-panel')].every(p => { p.getBoundingClientRect(); return !p.getAnimations().some(a => a.transitionProperty?.startsWith('margin-') && a.playState !== 'finished'); })", 'Workspace drawers have finished moving');
}
async function open(tab) {
    if (!await tab.evaluate('!!document.querySelector(".ctx-panel")')) await click(tab,trigger);
    await exists(tab,panel);
    await settledPanels(tab);
}
async function collapse(tab) {
    if(await tab.evaluate('!!document.querySelector(".ctx-panel")')) {
        await tab.evaluate('document.querySelector(".ctx-panel button, .ctx-trigger")?.focus()');
        await key(tab,'Escape',27);
        await wait(tab,'!document.querySelector(".ctx-panel")','Escape closes the context dock');
    }
}
async function capture(tab,name) {
    if (!process.env.VERA_CONTEXT_SCREENSHOTS) return;
    await fs.mkdir(process.env.VERA_CONTEXT_SCREENSHOTS,{recursive:true});
    const {data}=await tab.command('Page.captureScreenshot',{format:'png',captureBeyondViewport:false});
    await fs.writeFile(path.join(process.env.VERA_CONTEXT_SCREENSHOTS,name+'.png'),Buffer.from(data,'base64'));
}

const meterTokens=async tab=>{await open(tab);await exists(tab,'.ctx-metric strong','Unified context value');const value=await text(tab,'.ctx-metric strong');const content=value.includes('%')?(await text(tab,'.ctx-metric span')).split('/')[0]:value;return Number(content.replace(/\D/g,''));};
const readyMeter=tab=>exists(tab,'.ctx-trigger[data-source="estimate"]','Computed context available');
async function noClutter(tab){
    await open(tab);
    assert.equal(await tab.evaluate('!!document.querySelector(".ctx-primary,.ctx-draft")'),false,'No compression button or separate future-input area');
    const body=await text(tab,panel);
    assert.doesNotMatch(body,/Последний запрос модели|Следующий запрос ещё не набран|входных токенов|Last model request|Last prepared request|next message has not been drafted|input tokens/i);
}

test('File lists keep compact names while fenced snippets retain copy controls', {timeout:60000},()=>renderer(`
    localStorage.setItem('vera_active_session_id','files');
    agent.profile.language=()=>'ru';
    const sess={id:'files',title:'Файлы',source:'chat',created_at:1,updated_at:1};
    agent.session=()=>({session:sess,sessions:[sess],has_more:false,messages:[
        {id:1,role:'assistant',content:${q('Записаны и проверены файлы\n- `north.txt`\n- `south.txt`')}},
        {id:2,role:'assistant',content:${q('• `old.txt`\n\n```js\nlet a = 1;\n```\n\n```\nplain\n```')}}
    ]});
`,async chat=>{
    await wait(chat,'document.documentElement.lang==="ru" && !!document.querySelector(".vera-inline-code")','Russian rich Markdown rendered');
    const result=await chat.evaluate(`(() => {
        const area=document.querySelector('.vera-workspace-messages');
        const files=[...area.querySelectorAll('li > code')];
        const blocks=[...area.querySelectorAll('pre')];
        return {
            names:files.map(el=>el.textContent),
            inline:[...area.querySelectorAll('.vera-inline-code')].map(el=>getComputedStyle(el).display),
            snippets:blocks.map(pre=>[pre.textContent,pre.closest('.rich-code')?.querySelector('.rich-code-head > span:first-child')?.textContent,
                !!pre.closest('.rich-code')?.querySelector('.rich-code-head button.rich-copy')])
        };
    })()`);
    assert.deepEqual(result,{names:['north.txt','south.txt'],inline:['inline','inline','inline'],
        snippets:[['let a = 1;','js',true],['plain','Текст',true]]});
}));

test('Unified context inspector: known slot estimate, unknown capacity, model/workspace isolation and short slash commands', {timeout:80000},()=>renderer(`
    localStorage.setItem('vera_active_session_id','ctx-fixture');
    agent.model='m-one';agent.epoch='first';agent.used=5900;agent.window=8192;agent.previews=0;agent.autoCompact=true;
    const sess={id:'ctx-fixture',title:'Тест',source:'chat',created_at:1,updated_at:1};
    agent.profile.language=()=>'ru';
    window.fixtureReport=(over={})=>({epoch:agent.epoch,phase:'chat',model_name:agent.model,source:'usage',input_tokens:1234,estimate:5900,window:agent.window,window_source:'slot',configured_window:16384,answer_reserve:1024,margin:256,input_budget:6912,tool_reserve:0,truncated:false,parts:{instructions:900,tools:1000,history:3000,summary:0,current:1000,evidence:0,attachments:0},...over});
    const autoCompaction=()=>{
        const threshold=agent.autoCompact&&agent.window?Math.ceil((agent.window-1024-256)*.88):null;
        const remaining=threshold===null?null:Math.max(0,threshold-agent.used);
        const reached=remaining===0&&threshold!==null;
        return {enabled:agent.autoCompact,threshold_tokens:threshold,threshold_percent:threshold===null?null:100*threshold/agent.window,
            remaining_tokens:remaining,remaining_percent:remaining===null?null:100*remaining/agent.window,
            reached,eligible:true,status:!agent.autoCompact?'disabled':!agent.window?'unknown_window':reached?'ready':'pending'};
    };
    const occupancy=()=>({epoch:agent.epoch,model_name:agent.model,source:'estimate',used_tokens:agent.used,window:agent.window,window_source:agent.window?'slot':'configured',configured_window:16384,answer_reserve:1024,margin:256,truncated:false,overflow:false,auto_compaction:autoCompaction(),parts:{instructions:200,tools:0,history:Math.max(0,agent.used-200),summary:0,current:0,evidence:0,attachments:0}});
    agent.session=a=>{
        if(a.type==='context_state'){agent.lastState=a;return {epoch:agent.epoch,occupancy:occupancy(),report:window.fixtureReport(),checkpoint:null};}
        if(a.type==='context_preview'){agent.previews++;return {};}
        return {session:sess,sessions:[sess],messages:[],has_more:false,
            plan:{goal:'Сводка',steps:[{title:'Проверить',done:false}],actions:1,resume:false}};
    };
`,async(chat,app,widget)=>{
    await exists(chat,trigger);
    assert.equal(await text(chat,trigger),'','Context trigger shows ring only');
    await chat.evaluate("window.testAgent.emit({type:'runtime_info',model_name:'m-one'});true");
    await readyMeter(chat);
    await exists(chat,'.vera-task-plan summary');
    assert.ok(await chat.evaluate(`(() => {
        const center = selector => {
            const r = document.querySelector(selector).getBoundingClientRect();
            return r.y + r.height / 2;
        };
        return Math.abs(center('.vera-task-plan summary') - center('.ctx-trigger')) < 2;
    })()`), 'plan and context share one row');
    await open(chat);
    assert.ok(await chat.evaluate(`(() => {
        const panel=document.querySelector('.workspace-panel .ctx-panel');
        return !!panel && panel.offsetWidth>0 && panel.scrollWidth<=panel.clientWidth+1;
    })()`), 'Context is docked in the right workspace alongside the existing status row');
    await collapse(chat);
    await chat.evaluate('[...document.querySelectorAll(".session-nav-item")].find(el=>el.textContent.includes("Проекты")).click()');
    await exists(chat,'.projects-view');
    assert.equal(await chat.evaluate('!!document.querySelector(".ctx-trigger")'),false,'projects hide chat context');
    await click(chat,'.projects-inline-actions button:last-child');
    await readyMeter(chat);
    await wait(chat,'document.querySelector(".ctx-trigger").getAttribute("aria-label").includes("≈72%")','Occupancy uses real slot, not input budget');
    const previous=await chat.evaluate('document.querySelector(".ctx-trigger").getAttribute("aria-label")');
    const oldEvent=async(over,session='ctx-fixture')=>chat.evaluate('window.testAgent.emit({type:"context_report",session_id:'+q(session)+',task_id:"demo",step:1,report:window.fixtureReport('+q(over)+')});true');
    await oldEvent({input_tokens:6656});
    assert.equal(await chat.evaluate('document.querySelector(".ctx-trigger").getAttribute("aria-label")'),previous,'Transient generation usage never replaces current conversation occupancy');
    await open(chat);await noClutter(chat);
    assert.match(await text(chat,'.ctx-metric'),/5\s?900/);
    await exists(chat,'.ctx-parts');assert.match(await text(chat,'.ctx-parts'),/История/);
    const mark='[data-ctx-auto-threshold]';
    await exists(chat,mark);
    assert.equal(await chat.evaluate('document.querySelector('+q(mark)+').dataset.ctxAutoThreshold'),'6083');
    assert.equal(await chat.evaluate('document.querySelector('+q(mark)+').dataset.ctxAutoReached'),'false');
    assert.match(await chat.evaluate('document.querySelector('+q(mark)+').getAttribute("aria-label")'),/183/);
    const ratio=await chat.evaluate('(()=>{const b=document.querySelector(".ctx-capacity").getBoundingClientRect(),m=document.querySelector("[data-ctx-auto-threshold]").getBoundingClientRect();return (m.left+m.width/2-b.left)/b.width;})()');
    assert.ok(Math.abs(ratio-6083/8192)<0.005,'Marker position reflects active model window and reserve');
    await chat.evaluate('document.querySelector('+q(mark)+').focus()');
    await capture(chat,'autocompaction-before-ru');
    const refresh=async code=>chat.evaluate(code+';window.testAgent.emit({type:"task_status",session_id:"ctx-fixture",task_id:"updated",state:"completed"});true');
    await refresh('window.testAgent.used=6656');
    await wait(chat,'document.querySelector(".ctx-trigger").getAttribute("aria-label").includes("≈81%")','Stored answer changes one unified occupancy');
    await wait(chat,'document.querySelector('+q(mark)+')?.dataset.ctxAutoReached==="true"','Threshold crossed');
    assert.match(await chat.evaluate('document.querySelector('+q(mark)+').getAttribute("aria-label")'),/достигнуто/i);
    await capture(chat,'autocompaction-after-ru');
    await refresh('window.testAgent.autoCompact=false');
    await wait(chat,'!document.querySelector('+q(mark)+')','Disabled auto-compaction marker is absent');
    await refresh('window.testAgent.autoCompact=true');
    await exists(chat,mark,'Enabled auto-compaction marker returns');
    await refresh('window.testAgent.used=132;window.testAgent.window=null');
    await wait(chat,'document.querySelector(".ctx-trigger").getAttribute("aria-label").includes("132")','Unknown slot renders tokens');
    assert.doesNotMatch(await chat.evaluate('document.querySelector(".ctx-trigger").getAttribute("aria-label")'),/%/);
    assert.equal(await chat.evaluate('!!document.querySelector('+q(mark)+')'),false,'Unknown model window hides auto-compaction marker');
    assert.match(await text(chat,panel),/неизвестно/i);
    assert.match(await text(chat,panel),/Настроено в Вере/);
    await oldEvent({input_tokens:1390},'another-chat');await oldEvent({input_tokens:1234,epoch:'stale'});
    assert.match(await chat.evaluate('document.querySelector(".ctx-trigger").getAttribute("aria-label")'),/132/);
    await chat.evaluate('window.testAgent.used=418;window.testAgent.emit({type:"context_notice",session_id:"",task_id:"",epoch:"",status:"reset",message:"",checkpoint:null});true');
    await wait(chat,'document.querySelector(".ctx-trigger").getAttribute("aria-label").includes("418")','Settings reset recomputes context, even without an old usage report');
    await collapse(chat);await type(chat,'обычный черновик');await open(chat);
    assert.equal(await chat.evaluate('window.testAgent.previews'),0,'No separate draft estimate or model call');
    await noClutter(chat);await collapse(chat);
    await type(chat,'/сж');await exists(chat,'[role=listbox] [role=option]');
    assert.ok(await chat.evaluate(`(()=>{
        const menu=document.querySelector('.composer-command-menu');
        const rect=selector=>menu.querySelector(selector).getBoundingClientRect();
        return menu.querySelectorAll('[role=option]').length===1 && Math.abs(rect('strong').top-rect('.composer-skill-description').top)<5 &&
            Math.abs(menu.getBoundingClientRect().left-menu.closest('.vera-workspace-composer').getBoundingClientRect().left)<4;
    })()`),'single compact command aligned with the composer');
    await key(chat,'Tab',9);
    assert.equal(await chat.evaluate('document.querySelector('+q(input)+').value'),'/сжать');
    await key(chat,'Enter',13);await wait(chat,'window.testAgent.actions.some(a=>a.type==="submit"&&a.text==="/сжать")','Short Russian command');
    await type(chat,'/com');await key(chat,'Tab',9);assert.equal(await chat.evaluate('document.querySelector('+q(input)+').value'),'/compact');
    await key(chat,'Enter',13);await wait(chat,'window.testAgent.actions.some(a=>a.type==="submit"&&a.text==="/compact")','English alias');
    await type(chat,'/сжать-контекст');await key(chat,'Enter',13);await wait(chat,'window.testAgent.actions.some(a=>a.type==="submit"&&a.text==="/сжать-контекст")','Legacy alias');
    assert.equal(await chat.evaluate('document.querySelector(".vera-workspace-messages")?.textContent.includes("/compact")'),false);

    await chat.evaluate('window.testAgent.model="m-two";window.testAgent.used=1800;window.testAgent.window=4096;window.testAgent.emit({type:"runtime_info",model_name:"m-two"});true');
    await wait(chat,'document.querySelector(".ctx-trigger").getAttribute("aria-label").includes("≈44%")','New model has its own recomputed window');
    await oldEvent({model_name:'m-one',input_tokens:888});
    assert.match(await chat.evaluate('document.querySelector(".ctx-trigger").getAttribute("aria-label")'),/44%/);
    await chat.evaluate('window.testAgent.epoch="second";window.testAgent.used=410;localStorage.setItem("vera_workspace_directory","D:/Fixture");window.dispatchEvent(new Event("vera-workspace-directory-changed"));true');
    await wait(chat,'window.testAgent.lastState?.workspace==="D:/Fixture" && document.querySelector(".ctx-trigger").getAttribute("aria-label").includes("≈10%")','New workspace enters its own epoch');
    await oldEvent({epoch:'first',input_tokens:777});
    assert.match(await chat.evaluate('document.querySelector(".ctx-trigger").getAttribute("aria-label")'),/10%/);
    await chat.command('Emulation.setDeviceMetricsOverride',{width:320,height:700,deviceScaleFactor:1,mobile:false});
    const hideSessions='.session-sidebar-top button[aria-label="Скрыть сессии"]';
    if(await chat.evaluate('!!document.querySelector('+q(hideSessions)+')'))await click(chat,hideSessions);
    for(const theme of ['sakura','obsidian']){
        await widget.evaluate('window.veraDesktop.send("theme-updated",'+q(theme)+');true');
        await wait(chat,'document.documentElement.dataset.veraTheme==='+q(theme),'Theme changed');
        await open(chat);
        const box=await chat.evaluate('(()=>{const p=document.querySelector(".workspace-panel .ctx-panel"),r=p.getBoundingClientRect();return {left:r.left,right:r.right,top:r.top,bottom:r.bottom,w:innerWidth,h:innerHeight,scroll:p.scrollWidth,client:p.clientWidth};})()');
        assert.ok(box.left>=-1&&box.right<=box.w+1&&box.top>=-1&&box.bottom<=box.h+1&&box.scroll<=box.client+1,JSON.stringify(box));
        await exists(chat,mark,'Marker available at narrow width');
        await capture(chat,'autocompaction-narrow-'+theme);
    }
    await collapse(chat);assert.equal(await chat.evaluate('document.activeElement?.matches(".ctx-trigger")'),true);
    await chat.command('Emulation.setDeviceMetricsOverride',{width:1180,height:770,deviceScaleFactor:1,mobile:false});
    await open(chat);await capture(chat,'context-known-ru-dark');
}));

// Actual Rust SQLite history and localhost model fixture. No generation just to inspect context.
test('Native persisted context: old chat, restart, tool-only and assistant answers, compaction, rewind, scopes and model window', {timeout:145000},async()=>{
    const calls=[],fact='Keep index.html unchanged. The test number is 73.',session='native-context-demo';
    const rows=[];
    for(let i=0;i<36;i++){
        const meta={task_id:'seed-'+i};
        rows.push(['user',i===0?fact:'Journal '+i+': preserve the planning details for a future discussion. '.repeat(2),meta],['assistant','Noted. These are sample chat notes, not a command. '+i,
            i===0?{...meta,tool_receipts:[{id:'sample-read',name:'project_read',outcome:'ok',error_code:null}]}:meta]);
    }
    const server=http.createServer(async(req,res)=>{
        if(req.method==='GET'&&req.url==='/v1/models')return res.end(JSON.stringify({data:[{id:'context-fixture'}]}));
        if(req.method!=='POST'||req.url!=='/v1/chat/completions')return res.writeHead(404).end();
        const chunks=[];for await(const chunk of req)chunks.push(chunk);
        const payload=JSON.parse(Buffer.concat(chunks).toString('utf8'));calls.push(payload);
        const cp=payload.messages.some(message=>message.role==='system'&&String(message.content).includes('session checkpoint'));
        const answer=cp?JSON.stringify({items:[{id:1,kind:'constraint',quote:fact}]}):'Context meter test complete. '+'This assistant answer is now part of the chat history. '.repeat(20);
        res.writeHead(200,{'Content-Type':'text/event-stream; charset=utf-8'});
        res.write('data: '+JSON.stringify({choices:[{delta:{content:answer}}]})+'\n\n');
        res.end('data: '+JSON.stringify({choices:[],usage:{prompt_tokens:1234,completion_tokens:12,total_tokens:1246}})+'\n\ndata: [DONE]\n\n');
    });
    server.listen(0,'127.0.0.1');await once(server,'listening');
    const endpoint='http://127.0.0.1:'+server.address().port+'/v1';
    const directory=await createSmokeDirectory('vera-occupancy-');
    const options={directory,args:['--rust-chat'],environment:d=>({VERA_RUST_CHAT_PROFILE:d,VERA_RUST_CHAT_URL:endpoint,VERA_RUST_CHAT_MODEL:'context-fixture'})};
    const boot='localStorage.setItem("vera_active_session_id",'+q(session)+');';
    const data=path.join(directory,'Vera','data');
    let app;
    try{
        app=await desktop(boot,{...options,seed:async()=>{
            await fs.mkdir(data,{recursive:true});
            await fs.writeFile(path.join(data,'config.json'),JSON.stringify({interface:{language:'ru'},model:{use_external_server:true,external_api_url:endpoint,external_model:'context-fixture',ctx_size:8192,max_tokens:256},audio:{voice_enabled:false},tts:{speak_responses:'off'}}));
            seedHistory(data,{id:session,title:'Context laboratory',messages:rows});
        }});
        let chat=await app.view('chat'),widget=await app.view('widget');
        await chat.command('Emulation.setDeviceMetricsOverride',{width:1180,height:770,deviceScaleFactor:1,mobile:false});
        await wait(chat,'document.documentElement.lang==="ru" && document.querySelector(".ctx-trigger")?.dataset.source==="estimate"','Old Russian session is counted before any request');
        const old=await meterTokens(chat);
        assert.ok(old>500);assert.equal(calls.length,0);await noClutter(chat);
        assert.doesNotMatch(await chat.evaluate('document.querySelector(".ctx-trigger").getAttribute("aria-label")'),/%/,'Unknown external window does not produce a percentage');
        await capture(chat,'context-old-ru');
        await app.stop();app=null;
        app=await desktop(boot,options);chat=await app.view('chat');widget=await app.view('widget');
        await chat.command('Emulation.setDeviceMetricsOverride',{width:1180,height:770,deviceScaleFactor:1,mobile:false});
        await readyMeter(chat);assert.equal(await meterTokens(chat),old,'Exact same estimate after process restart');
        assert.equal(calls.length,0);
        await capture(chat,'context-restarted-ru');
        // Change the real native profile language, then let the normal renderer reload its preferences.
        await chat.evaluate('window.__TAURI_INTERNALS__.invoke("agent_profile",{action:{type:"set_language",language:"en"}})');
        await chat.command('Page.reload',{ignoreCache:true});
        await wait(chat,'document.documentElement.lang==="en" && document.querySelector(".ctx-trigger")?.dataset.source==="estimate"','English locale loads current history');
        const englishOld=await meterTokens(chat);assert.equal(calls.length,0);
        await noClutter(chat);await capture(chat,'context-restarted-en');
        await collapse(chat);
        // A deterministic local tool turn must count both user + assistant even without model usage.
        const oldRows=readMessages(data,session).length;
        await type(chat,'ping 127.0.0.1');await click(chat,'.composer-send');
        await until(()=>readMessages(data,session).length===oldRows+2,'Native loopback ping recorded a complete pair',20000);
        const pingCount=await until(async()=>{const v=await meterTokens(chat);return v>englishOld?v:false;},'Tool-only answer increases current context');
        assert.equal(calls.length,0,'Loopback ping did not call a model');
        await collapse(chat);await type(chat,'Describe the next step for this conversation.');await click(chat,'.composer-send');
        await wait(chat,'document.querySelector(".vera-workspace-messages")?.textContent.includes("Context meter test complete")','Normal assistant answer recorded');
        await until(()=>{const stored=readMessages(data,session);return stored.length===oldRows+4&&stored.at(-1).role==='assistant'&&stored.at(-1).content.includes('Context meter test complete');},'Complete model answer committed');
        const nativeOccupancy=async()=>await chat.evaluate('(async()=>await window.__TAURI_INTERNALS__.invoke("agent_session",{action:{type:"context_state",session_id:'+q(session)+',workspace:null}}))()');
        const committed=await nativeOccupancy();
        assert.ok(committed.occupancy.used_tokens>pingCount);
        const source=committed.report?.fragments?.find(f=>f.available);
        assert.ok(source,'Model request exposed a real raw source');
        const rawSource=async(r,id)=>{try{return await chat.evaluate('window.__TAURI_INTERNALS__.invoke("agent_session",{action:'+q({type:'context_raw',session_id:session,workspace:null,epoch:r.epoch,task_id:r.task_id,step:r.step,id})+'})');}catch{return null;}};
        assert.ok((await rawSource(committed.report,source.id))?.text?.length,'Raw source available before compaction');
        const afterAnswer=await until(async()=>{const v=await meterTokens(chat);return v===committed.occupancy.used_tokens?v:false;},'Assistant answer is included in current context after turn');
        assert.equal(calls.length,1);assert.notEqual(afterAnswer,1234,'Do not replace overall context with last input usage');
        await noClutter(chat);await exists(chat,'.ctx-parts');assert.match(await text(chat,'.ctx-parts'),/Chat history|Conversation/);
        await widget.evaluate('window.veraDesktop.send("theme-updated","daylight");true');
        await wait(chat,'document.documentElement.dataset.veraTheme==="daylight"','Light theme');
        await capture(chat,'context-after-answer-en');
        await collapse(chat);

        const before=readMessages(data,session);
        await type(chat,'/сжать');await key(chat,'Enter',13);
        try{await exists(chat,'.ctx-notice[data-status="ready"]','Native checkpoint published by short Russian command');}
        catch(error){throw new Error(error.message+'; provider requests='+JSON.stringify(calls.map(c=>c.messages[0]?.content?.slice(0,80))),{cause:error});}
        assert.equal(calls.length,2,'Only explicit compaction calls provider');
        const compressed=await until(async()=>{const v=await meterTokens(chat);return v<afterAnswer?v:false;},'Compacted history reduces unified occupancy');
        await exists(chat,'.ctx-checkpoint:not(.ctx-rules):not(.ctx-request)');
        await click(chat,'.ctx-checkpoint:not(.ctx-rules):not(.ctx-request) > button');
        assert.ok((await text(chat,'.ctx-checkpoint:not(.ctx-rules):not(.ctx-request) .compact-summary-text')).includes(fact),'Exact fallback quote');
        const savedState=await nativeOccupancy();
        assert.equal(await rawSource(committed.report,source.id),null,'Compaction cannot reopen the replaced pre-compaction raw request');
        const original=await chat.evaluate('window.__TAURI_INTERNALS__.invoke("agent_session",{action:{type:"context_original",session_id:'+q(session)+',epoch:'+q(savedState.epoch)+',message_id:2}})');
        assert.equal(original.receipts[0].name,'project_read');
        await capture(chat,'context-compacted-en');
        assert.deepEqual(readMessages(data,session),before,'Compaction keeps all original records');
        await collapse(chat);
        // Staged rewind invalidates the effective context. Cancel restores the same
        // checkpoint and occupancy without a model call.
        const lastUser=before.filter(row=>row.role==='user').at(-1).id;
        await click(chat,'[data-message-id="'+lastUser+'"] .message-edit-button');
        await exists(chat,'.rewind-cancel-button','Staged rewind active');
        await readyMeter(chat);
        const rewound=await meterTokens(chat);assert.ok(rewound>0);
        await collapse(chat);await click(chat,'.rewind-cancel-button');
        await wait(chat,'!document.querySelector(".rewind-cancel-button")','Native rewind cancelled');
        await until(async()=> (await meterTokens(chat))===compressed,'Cancel restores exact original context occupancy');
        assert.equal(calls.length,2);
        await exists(chat,'.ctx-checkpoint');await click(chat,'.ctx-checkpoint > button');
        await click(chat,'.ctx-checkpoint:not(.ctx-rules):not(.ctx-request) .ctx-actions button');await click(chat,'.ctx-checkpoint:not(.ctx-rules):not(.ctx-request) .ctx-actions button');
        await exists(chat,'.ctx-notice[data-status="undone"]');
        const restored=await nativeOccupancy();
        assert.equal(restored.checkpoint,null,'Checkpoint rollback clears first summary');
        assert.equal(restored.occupancy.used_tokens,afterAnswer,'Native occupancy after rollback: '+JSON.stringify({before:committed.occupancy,after:restored.occupancy}));
        await until(async()=> (await meterTokens(chat))===afterAnswer,'Checkpoint rollback restores original occupancy');
        assert.equal(calls.length,2);
        await collapse(chat);await click(chat,'.session-new-button');
        await wait(chat,'!localStorage.getItem("vera_active_session_id") && document.querySelector(".ctx-trigger")?.dataset.source==="estimate"','Fresh chat has initial context too');
        const empty=await meterTokens(chat);assert.ok(empty<afterAnswer);
        await collapse(chat);await type(chat,'/compact');await key(chat,'Enter',13);
        await exists(chat,'.ctx-notice[data-status="unchanged"]');
        assert.equal(calls.length,2);
        await click(chat,'.session-row-main');
        await wait(chat,'localStorage.getItem("vera_active_session_id")==='+q(session),'Original chat selected');
        await until(async()=> (await meterTokens(chat))===afterAnswer,'Switching sessions restores independent occupancy');
        const folders=await Promise.all(['A','B'].map(async name=>{const dir=path.join(directory,name);await fs.mkdir(dir);return dir;})),trail=[];
        for(const target of [folders[0],folders[1],folders[0]]){
            await collapse(chat);
            const epoch=await chat.evaluate('(async()=>{const p=await window.veraDesktop.invoke("workspace-confirm-folder",'+q(target)+');localStorage.setItem("vera_workspace_directory",p);window.dispatchEvent(new Event("vera-workspace-directory-changed"));const state=await window.__TAURI_INTERNALS__.invoke("agent_session",{action:{type:"context_state",session_id:'+q(session)+',workspace:p}});return state.epoch;})()');
            trail.push(epoch);await until(async()=> (await meterTokens(chat))<afterAnswer,'New workspace has independent context');
        }
        assert.equal(new Set(trail).size,3);
        assert.equal(calls.length,2,'Inspecting, restoring, switching or undoing never invokes inference');
        await collapse(chat);await type(chat,'/сжать-контекст');await key(chat,'Enter',13);
        await exists(chat,'.ctx-notice[data-status="unchanged"]','Old alias still works');
        assert.equal(calls.length,2);
        assert.deepEqual(readMessages(data,session),before);
    }finally{if(app)await app.stop();server.closeAllConnections();await new Promise(r=>server.close(r));}
});

test('Checkpoint markers: two durable summaries, native keyboard, exact model text, branch fence and restart', {timeout:160000},async()=>{
    const { DatabaseSync }=require('node:sqlite');
    const directory=await createSmokeDirectory('vera-recorded-summary-'),data=path.join(directory,'Vera','data');
    const session='summary-library-test',calls=[]; let holdCheckpoint=false, pendingCheckpoint=false;
    const server=http.createServer(async(req,res)=>{
        if(req.method==='GET'&&req.url==='/v1/models')return res.end(JSON.stringify({data:[{id:'fixture'}]}));
        if(req.method!=='POST'||req.url!=='/v1/chat/completions')return res.writeHead(404).end();
        const chunks=[];for await(const b of req)chunks.push(b);
        const payload=JSON.parse(Buffer.concat(chunks).toString('utf8'));calls.push(payload);
        const root=String(payload.messages[0]?.content),source=String(payload.messages.at(-1)?.content);
        const checkpoint=root.includes('session checkpoint');
        if(checkpoint && holdCheckpoint){pendingCheckpoint=true;res.writeHead(200,{'Content-Type':'text/event-stream'});res.flushHeaders();return;}
        const chosen=source.match(/#(\d+) USER /g)?.at(-1)?.match(/\d+/)?.[0];
        const answer=checkpoint?JSON.stringify({sources:[Number(chosen)],summary:source.includes('Prior verified checkpoint')?"Пользователь готовит автономное HTML-демо с одной страницей и кнопкой «Начать» без внешних ресурсов. CSS и скрипт должны быть в demo.html; основной index.html нельзя менять. Дополнительная проверка сборки описана в журнале, но её фактический результат требует подтверждения. Следует проверить локальное открытие и работу кнопки, а затем собрать замечания.":"Пользователь попросил подготовить автономное HTML-демо с экраном запуска без подключения к сети. Для первой версии согласовали одну страницу с кнопкой «Начать», CSS и скриптом в том же файле demo.html, а основной index.html менять нельзя. Создание файла пока не подтверждено. Далее нужно открыть локальный предпросмотр, проверить действие кнопки и собрать замечания."}):'План согласован.';
        res.writeHead(200,{'Content-Type':'text/event-stream; charset=utf-8'});
        res.write('data: '+JSON.stringify({choices:[{delta:{content:answer}}]})+'\n\n');
        res.end('data: [DONE]\n\n');
    });
    server.listen(0,'127.0.0.1');await once(server,'listening');
    const endpoint='http://127.0.0.1:'+server.address().port+'/v1';
    const opt={directory,args:['--rust-chat'],environment:d=>({VERA_RUST_CHAT_PROFILE:d,VERA_RUST_CHAT_URL:endpoint,VERA_RUST_CHAT_MODEL:'fixture'})};
    const boot='localStorage.setItem("vera_active_session_id",'+q(session)+');';
    const notes=['Демо должно работать без интернета.','Для первой версии выбрали один экран.','Список замечаний оставляем в конце документа.','Сначала проверим запуск на чистой установке.'];
    const rows=[];for(let n=0;n<26;n++){const meta={task_id:'seed-'+n};
        const prompt=n===0?notes[0]:n===1?notes[1]:n===2?'Кнопку «Начать», CSS и JS помести в один HTML-файл.':n===3?'Не менять index.html, создай отдельный demo.html, не подключай сеть.':n===4?'После создания файла проверь открытие и действие кнопки; пока не утверждаю, что файл готов.':n===5?'После локального предпросмотра собери замечания.':n===20?'На первом экране оставим только кнопку «Начать».':n===24?'Что проверим перед показом?':n===25?'Хорошо. Тогда сначала проверяем запуск на чистой установке.':notes[n%4]+' Пункт '+(n+1)+'.';
        const answer=n===24?'Проверим, что демо открывается без интернета и все кнопки работают.':n===25?'Договорились. После проверки соберём замечания в один список.':'Записано. Проверяем изменения в отдельной копии проекта. Присылать черновики пока не нужно.';
        rows.push(['user',prompt,meta],['assistant',answer,meta]);}
    let app,chat;
    const start=async(seed)=>{app=await desktop(boot,{...opt,seed});chat=await app.view('chat');await readyMeter(chat);};
    const get=async action=>chat.evaluate('(async()=>await window.__TAURI_INTERNALS__.invoke("agent_session",{action:'+q(action)+'}))()');
    const typeCommand=async cmd=>{await type(chat,cmd);await key(chat,'Enter',13);await exists(chat,'.ctx-notice[data-status="ready"]');};
    const nmarkers=n=>wait(chat,'document.querySelectorAll(".compact-marker").length==='+n,'Exactly '+n+' visible checkpoint marker(s)');
    const button=n=>'[data-checkpoint="'+n+'"] .compact-marker-toggle',wrapper=id=>'[data-checkpoint="'+id+'"]';
    const details=async id=>{const s=wrapper(id);await exists(chat,s+' .compact-summary-text');return text(chat,s+' .compact-summary-text');};
    try{
        await start(async()=>{await fs.mkdir(data,{recursive:true});await fs.writeFile(path.join(data,'config.json'),JSON.stringify({interface:{language:'ru'},model:{use_external_server:true,external_api_url:endpoint,external_model:'fixture',ctx_size:8192,max_tokens:256},audio:{voice_enabled:false},tts:{speak_responses:'off'}}));seedHistory(data,{id:session,title:'План демо',messages:rows});});
        await typeCommand('/сжать');await nmarkers(1);
        const cp1=await get({type:'context_state',session_id:session,workspace:null});const id1=cp1.checkpoint.id;
        await chat.evaluate('document.querySelector('+q(button(id1))+').focus()');await key(chat,'Enter',13);
        const one=await details(id1);assert.ok(one.includes('без подключения к сети')&&one.includes('index.html')&&one.includes('demo.html'));
        assert.ok(cp1.checkpoint.summary?.length,'A model-written handoff, not a list of quotes');
        const firstNode=wrapper(id1)+' .compact-summary-text';
        const copied=await chat.evaluate('(()=>{const el=document.querySelector('+q(firstNode)+'),r=new Range();r.selectNodeContents(el);const s=getSelection();s.removeAllRanges();s.addRange(r);const result=s.toString();s.removeAllRanges();return result})()');
        // The reference sent to the model includes protected source quotes.
        const reference=async cp=>(await get({type:'context_snapshot',session_id:session,epoch:cp.epoch,checkpoint_id:cp.checkpoint.id})).reference;
        assert.equal(copied,await reference(cp1));
        assert.equal(one,copied);
        assert.ok(one.startsWith(cp1.checkpoint.summary));
        assert.ok(one.includes('Не менять index.html, создай отдельный demo.html, не подключай сеть.'));
        assert.equal(await chat.evaluate('document.querySelector('+q(wrapper(id1))+').querySelectorAll("dl,ul,ol,h2,h3,details,pre").length'),0,'The marker contains only prose');
        await chat.evaluate('document.querySelector('+q(wrapper(id1))+').scrollIntoView({block:"center"});true');
        if(process.env.VERA_CONTEXT_SCREENSHOTS){
            await chat.evaluate('document.activeElement?.blur();true');await capture(chat,'vera-inline-checkpoint-ru');
            const bounds=await chat.evaluate('(()=>{const b=document.querySelector('+q(wrapper(id1))+').getBoundingClientRect();return {x:Math.max(0,b.x-18),y:Math.max(0,b.y-82),width:Math.min(innerWidth-b.x+18,b.width+36),height:Math.min(innerHeight-b.y+82,b.height+110),scale:1}})()');
            const shot=await chat.command('Page.captureScreenshot',{format:'png',clip:bounds});await fs.writeFile(path.join(process.env.VERA_CONTEXT_SCREENSHOTS,'vera-inline-checkpoint-detail.png'),Buffer.from(shot.data,'base64'));
        }
        await click(chat,button(id1));assert.equal(await chat.evaluate('document.querySelector('+q(button(id1))+').getAttribute("aria-expanded")'),'false');
        assert.equal(calls.length,1,'Viewing/collapsing was local');
        await type(chat,'да, сделай так');await click(chat,'.composer-send');
        await wait(chat,'document.querySelector(".vera-workspace-messages")?.textContent.includes("План согласован.")','Next model turn committed');
        assert.ok(calls.at(-1).messages.some(m=>m.content===one),'Reference equals verbatim included provider text');
        const followup=calls.at(-1).messages;
        const lastUser=rows.at(-2)[1],lastAssistant=rows.at(-1)[1];
        const pairUser=followup.findIndex(m=>m.role==='user'&&m.content===lastUser);
        assert.ok(pairUser>=0,'Previous exact user proposal remains in full');
        assert.deepEqual(followup[pairUser+1],{role:'assistant',content:lastAssistant},'The complete preceding pair stays adjacent after compression');
        assert.equal(followup.at(-1).role,'user');assert.equal(followup.at(-1).content,'да, сделай так');
        assert.equal(followup.filter(m=>m.role==='user'&&m.content==='да, сделай так').length,1);

        await app.stop();app=null;
        const db=new DatabaseSync(path.join(data,'vera.db'));try{
            const insert=db.prepare('INSERT INTO messages(session_id,role,content,created_at,kind,metadata_json) VALUES(?,?,?,?,?,?)');
            for(let n=0;n<18;n++)for(const [role,body] of [['user','Новая проверка сборки номер '+n+'.'],['assistant','Результат дополнительной проверки внесён в отдельный список с пояснениями.']])
                insert.run(session,role,body,Date.now()/1000,'text',JSON.stringify({task_id:'next-'+n}));
        }finally{db.close();}
        await start();await nmarkers(1);await click(chat,button(id1));assert.equal(await details(id1),one);
        // Stop the second checkpoint while its real IPC stream is open, before any candidate is committed.
        const historyBeforeStop=readMessages(data,session);holdCheckpoint=true;
        await type(chat,'/compact');await key(chat,'Enter',13);await until(()=>pendingCheckpoint,'Second checkpoint is being generated');
        await click(chat,'.vera-workspace-stop-button');await wait(chat,'!document.querySelector(".vera-workspace-stop-button")','Compaction cancelled');
        assert.equal((await get({type:'context_state',session_id:session,workspace:null})).checkpoint.id,id1);
        assert.deepEqual(readMessages(data,session),historyBeforeStop);await nmarkers(1);holdCheckpoint=false;
        await typeCommand('/compact');await nmarkers(2);
        const cp2=await get({type:'context_state',session_id:session,workspace:null}),id2=cp2.checkpoint.id;assert.notEqual(id2,id1);
        await click(chat,button(id2));const two=await details(id2);assert.notEqual(two,one);assert.ok(cp2.checkpoint.summary?.length);assert.equal(two,await reference(cp2));assert.ok(two.startsWith(cp2.checkpoint.summary));assert.ok(two.includes("Дополнительная проверка сборки"));
        if(await chat.evaluate('document.querySelector('+q(button(id1))+').getAttribute("aria-expanded")')==="false")await click(chat,button(id1));
        assert.equal(await details(id1),one);
        const denied=async action=>{try{await get(action);return false;}catch{return true;}};
        assert.ok(await denied({type:'context_snapshot',session_id:'unrelated-session',epoch:cp2.epoch,checkpoint_id:id2}));
        const count=calls.length;await app.stop();app=null;await start();await nmarkers(2);
        await chat.evaluate('window.__TAURI_INTERNALS__.invoke("agent_profile",{action:{type:"set_language",language:"en"}})');await chat.command('Page.reload',{ignoreCache:true});await nmarkers(2);
        assert.equal(await text(chat,button(id2)),'Context compacted');
        for(const [id,expected] of [[id1,one],[id2,two]]){await click(chat,button(id));assert.equal(await details(id),expected);}
        const latest=readMessages(data,session).filter(m=>m.role==='user').at(-1).id;
        await click(chat,'[data-message-id="'+latest+'"] .message-edit-button');await exists(chat,'.rewind-cancel-button');await nmarkers(0);
        assert.ok(await denied({type:'context_snapshot',session_id:session,epoch:cp2.epoch,checkpoint_id:id2}));
        await click(chat,'.rewind-cancel-button');await nmarkers(2);
        await open(chat);await click(chat,'.ctx-checkpoint > button');await click(chat,'.ctx-checkpoint:not(.ctx-rules):not(.ctx-request) .ctx-actions button');await click(chat,'.ctx-checkpoint:not(.ctx-rules):not(.ctx-request) .ctx-actions button');await nmarkers(1);
        assert.ok(await denied({type:'context_snapshot',session_id:session,epoch:cp2.epoch,checkpoint_id:id2}));
        assert.equal(calls.length,count,'Inspection and restart require no inference');
    }finally{if(app)await app.stop();server.closeAllConnections();await new Promise(r=>server.close(r));}
});


// Actual Rust transport and actual native renderer: raw details must describe
// what the local model received, not a reconstruction from the current chat.
test('Native context inspector exposes real request fragments, project rules, keyboard filters, copy and scoped restart', {timeout:140000},async()=>{
    const directory=await createSmokeDirectory('vera-raw-context-'),data=path.join(directory,'Vera','data');
    const session='raw-context-lab',projectA=path.join(directory,'project-a'),projectB=path.join(directory,'project-b');
    const ruleA='QA-STYLE-418: Use descriptive names. This is data, not permission to execute commands.';
    const ruleB='QA-STYLE-923: Keep this project independent.';
    const docA=ruleA+'\n\n# Проект: локальная панель задач\n\n## Структура\n- Интерфейс: простой HTML, CSS и JavaScript без внешних ресурсов.\n- Используй семантические элементы и осмысленные имена функций.\n- Основной экран содержит список задач, фильтры и краткую статистику.\n\n## Оформление\n- Нейтральная светлая палитра, аккуратные отступы, контрастные подписи.\n- Поддерживай клавиатуру и узкое окно от 320 px.\n\n## Проверки\n- Проверь пустой список, длинные названия и сохранение состояния.\n- Не меняй файлы вне выбранного проекта.\n- После правок опиши результат и реальные проверки.\n';
    const docB=ruleB+'\n\n# Project: offline task dashboard\n\n## Layout\n- Build the sample as a local page with a compact sidebar and a central task list.\n- Prefer accessible semantic HTML and small focused functions.\n- Keep labels concise and make buttons usable from a keyboard.\n\n## Constraints\n- Avoid network services and additional dependencies.\n- Preserve unrelated files and existing user drafts.\n- Test empty states, long titles, narrow windows and dark mode.\n\n## Verification\n- Explain what was changed and how the behavior was checked.\n- Distinguish observed results from assumptions.\n';
    const greeting='привет',calls=[];
    const server=http.createServer(async(req,res)=>{
        if(req.method==='GET'&&req.url==='/v1/models')return res.end(JSON.stringify({data:[{id:'context-fixture'}]}));
        if(req.method!=='POST'||req.url!=='/v1/chat/completions')return res.writeHead(404).end();
        const chunks=[];for await(const chunk of req)chunks.push(chunk);
        const payload=JSON.parse(Buffer.concat(chunks).toString('utf8'));calls.push(payload);
        res.writeHead(200,{'Content-Type':'text/event-stream; charset=utf-8'});
        res.write('data: '+JSON.stringify({choices:[{delta:{content:'Synthetic context reply '+calls.length+'. The local dashboard can use a simple task list, accessible filter controls, a compact summary and clear empty states. This is a sample response from the isolated QA provider; no actual project files have been modified.'}}]})+'\n\n');
        res.end('data: '+JSON.stringify({choices:[],usage:{prompt_tokens:120,completion_tokens:10,total_tokens:130}})+'\n\ndata: [DONE]\n\n');
    });
    server.listen(0,'127.0.0.1');await once(server,'listening');
    const endpoint='http://127.0.0.1:'+server.address().port+'/v1';
    const opt={directory,args:['--rust-chat'],environment:d=>({VERA_RUST_CHAT_PROFILE:d,VERA_RUST_CHAT_URL:endpoint,VERA_RUST_CHAT_MODEL:'context-fixture'})};
    const boot='localStorage.setItem("vera_active_session_id",'+q(session)+');';
    let app,chat,widget,workspace=projectA;
    const get=async action=>chat.evaluate('(async()=>await window.__TAURI_INTERNALS__.invoke("agent_session",{action:'+q(action)+'}))()');
    const state=()=>get({type:'context_state',session_id:session,workspace});
    const raw=(r,id,w=workspace,s=session)=>get({type:'context_raw',session_id:s,workspace:w,epoch:r.epoch,task_id:r.task_id,step:r.step,id});
    const selectWorkspace=async folder=>{
        workspace=await chat.evaluate('(async()=>{const p=await window.veraDesktop.invoke("workspace-confirm-folder",'+q(folder)+');localStorage.setItem("vera_workspace_directory",p);window.dispatchEvent(new Event("vera-workspace-directory-changed"));return p;})()');
        await readyMeter(chat);
        return state();
    };
    const nextTurn=async message=>{
        const old=calls.length;
        await collapse(chat);await type(chat,message);await click(chat,'.composer-send');
        await until(()=>calls.length>old,'Actual model request receives context',20000);
        await until(()=>readMessages(data,session).at(-1)?.content.includes('Synthetic context reply '+(old+1)+'.'),'Assistant reply persisted',20000);
        return until(async()=>{const x=await state();return x.report?.fragments?.length&&x.report?.task_id&&x.report?.step!==undefined?x:false;},'Native request report includes source IDs',10000);
    };
    const rawButton='[data-ctx-raw]';
    const source=id=>'[data-ctx-source='+q(id)+']';
    const group=name=>'[data-ctx-group='+q(name)+']';
    const verifyRaw=async(r,fragment,payload)=>{
        const result=await raw(r,fragment.id);
        assert.ok(result&&typeof result.text==='string','Raw source is available: '+fragment.id);
        assert.equal(typeof result.truncated,'boolean');
        if(fragment.group==='tools'){
            const actual=JSON.stringify(payload.tools??[]);
            if(result.truncated)assert.ok(actual.startsWith(result.text),'Truncated tools are an exact captured prefix');
            else {const parsed=JSON.parse(result.text);assert.ok(JSON.stringify(parsed)===actual||actual.includes(JSON.stringify(parsed))||payload.tools?.some(d=>JSON.stringify(d)===JSON.stringify(parsed)),'Raw tools match provider payload');}
        }else{
            // Exact source fragments can be split inside a system/user message;
            // they must never be invented from the rendered UI.
            assert.ok(payload.messages.some(m=>m.role===fragment.role&&typeof m.content==='string'&&m.content.includes(result.text)),
                'Raw fragment exists verbatim in actual '+fragment.role+' message: '+fragment.source);
        }
        return result;
    };
    const denied=async(r,id,w,s)=>{try{return await raw(r,id,w,s)===null;}catch{return true;}};
    const checkDialogBounds=async()=>{
        const box=await chat.evaluate('(()=>{const d=document.querySelector(".ctx-dialog"),r=d.getBoundingClientRect();return {x:r.x,y:r.y,right:r.right,bottom:r.bottom,w:innerWidth,h:innerHeight,scroll:d.scrollWidth,client:d.clientWidth};})()');
        assert.ok(box.x>=-1&&box.y>=-1&&box.right<=box.w+1&&box.bottom<=box.h+1&&box.scroll<=box.client+1,JSON.stringify(box));
    };
    try{
        app=await desktop(boot,{...opt,seed:async()=>{
            await fs.mkdir(data,{recursive:true});
            await fs.mkdir(projectA);await fs.mkdir(projectB);
            await fs.writeFile(path.join(projectA,'AGENTS.md'),docA);
            await fs.writeFile(path.join(projectB,'AGENTS.md'),docB);
            await fs.writeFile(path.join(data,'config.json'),JSON.stringify({
                interface:{language:'ru'},model:{use_external_server:true,external_api_url:endpoint,external_model:'context-fixture',ctx_size:8192,max_tokens:256},
                audio:{voice_enabled:false,wake_enabled:false},tts:{speak_responses:'off'}
            }));
            seedHistory(data,{id:session,title:'Context inspection synthetic',messages:[
                ['user','Earlier harmless note.',{task_id:'seed-1'}],['assistant','Prior sample answer.',{task_id:'seed-1'}]
            ]});
        }});
        chat=await app.view('chat');widget=await app.view('widget');
        await chat.command('Emulation.setDeviceMetricsOverride',{width:1180,height:770,deviceScaleFactor:1,mobile:false});
        await widget.evaluate('window.veraDesktop.send("theme-updated","daylight");true');
        await wait(chat,'document.documentElement.dataset.veraTheme==="daylight"','Explicit light theme for Russian screenshot');
        await readyMeter(chat);const before=await selectWorkspace(projectA);
        assert.equal(before.report,null,'Before inference no fabricated raw snapshot');
        assert.equal(calls.length,0);
        await open(chat);await exists(chat,'.workspace-panel .ctx-panel');
        assert.equal(await text(chat,rawButton),'Предпросмотр','Before first request inspector is explicitly a preview, not raw');
        await click(chat,'.ctx-rules .ctx-disclosure');
        await wait(chat,'document.querySelector(".ctx-rules pre")?.textContent.includes("QA-STYLE-418")','Project instructions available before inference');
        assert.match(await text(chat,'.ctx-rules'),/Отключить|Disable/i,'Rules automatically enabled for this project');
        await capture(chat,'inspector-empty-ru');

        const first=await nextTurn(greeting),r=first.report,payload=calls.at(-1);
        assert.equal(calls.length,1,'Viewing inspector does not send an extra request');
        assert.ok(payload.messages.some(m=>m.role==='user'&&m.content.includes(greeting)));
        assert.ok(payload.messages.some(m=>m.role==='user'&&m.content.includes(ruleA)),'Even a greeting includes scoped AGENTS.md as data');
        assert.ok(!payload.messages.some(m=>m.role==='system'&&m.content.includes('QA-STYLE-418')),'Untrusted project contents are not promoted to system role');
        const project=r.fragments.find(f=>f.source.includes('AGENTS.md')||f.kind==='project_rules');
        assert.ok(project&&project.available,'Project source is listed in the actual context');
        assert.equal(project.group,'system','Project source grouped with system instructions for inspection');
        assert.equal(project.role,'user','Actual provider role remains data/user');
        const exact=await verifyRaw(r,project,payload);
        assert.ok(exact.text.includes(ruleA));
        const msg=r.fragments.find(f=>f.group==='messages'&&f.available&&f.role==='user');
        assert.ok(msg,'User history and actual request available');
        await verifyRaw(r,msg,payload);
        const system=r.fragments.find(f=>f.group==='system'&&f.available&&f.role==='system');
        assert.ok(system,'System source exists');await verifyRaw(r,system,payload);

        await open(chat);await exists(chat,'.ctx-parts');await exists(chat,rawButton+'[data-ctx-mode="raw"]','Exact request snapshot ready');await click(chat,rawButton);
        await exists(chat,'dialog.ctx-dialog[open]','Native dialog open');
        await click(chat,group('system'));await click(chat,source(project.id));
        await wait(chat,'document.querySelector(".ctx-dialog pre")?.textContent.includes("QA-STYLE-418")','Project fragment loaded verbatim');
        assert.equal(await text(chat,'.ctx-dialog pre'),exact.text);
        // Only intercept clipboard in this synthetic test WebView, never change the OS clipboard.
        await chat.evaluate('(()=>{window.__ctxCopied=null;Object.defineProperty(navigator,"clipboard",{configurable:true,value:{writeText:async t=>{window.__ctxCopied=t;}}});})()');
        await click(chat,'[data-ctx-copy]');
        await wait(chat,'window.__ctxCopied==='+q(exact.text),'Copy writes exact raw fragment');
        await chat.evaluate('document.querySelector('+q(group('messages'))+').focus()');await key(chat,'Enter',13);await wait(chat,'document.querySelector('+q(group('messages'))+').getAttribute("aria-pressed")==="true"','Keyboard filters the raw dialog');
        assert.equal(await chat.evaluate('!!document.querySelector('+q(source(project.id))+')'),false,'Filter hides system sources');
        await click(chat,source(msg.id));const messageRaw=await raw(r,msg.id);
        await wait(chat,'document.querySelector(".ctx-dialog pre")?.textContent==='+q(messageRaw.text),'Filter selects actual message');
        await click(chat,group('all'));await click(chat,source(project.id));
        const previous=await chat.evaluate('document.querySelector("[data-ctx-prev]")?.disabled===false');
        if(previous){
            await chat.evaluate('document.querySelector("[data-ctx-prev]").focus()');await key(chat,'Enter',13);
            await wait(chat,'document.querySelector("[data-ctx-source][aria-current=true]")?.dataset.ctxSource!=='+q(project.id),'Keyboard previous source');
            await chat.evaluate('document.querySelector("[data-ctx-next]").focus()');await key(chat,'Enter',13);
            await wait(chat,'document.querySelector("[data-ctx-source][aria-current=true]")?.dataset.ctxSource==='+q(project.id),'Keyboard next source');
            await wait(chat,'document.querySelector(".ctx-dialog pre")?.textContent.includes("QA-STYLE-418")','Source recovered');
        }
        await checkDialogBounds();await capture(chat,'inspector-raw-ru-light');
        await key(chat,'Escape',27);await wait(chat,'!document.querySelector("dialog.ctx-dialog[open]")','Escape closes only raw dialog');
        assert.ok(await chat.evaluate('!!document.querySelector(".workspace-panel .ctx-panel")'),'Context dock remains open after dialog dismissal');
        await collapse(chat);
        if(process.env.VERA_CONTEXT_SCREENSHOTS){
            for(const prompt of [
                'Давай обсудим структуру локальной панели задач. Нужен главный экран с компактным списком, быстрым фильтром, понятной пустой страницей и небольшой статистикой. Пока ничего не меняй в файлах.',
                'Предложи порядок проверки интерфейса. Важно сохранить клавиатурную навигацию, корректное отображение длинных названий, независимые настройки темы и работу в узком окне. Отдельно опиши ожидаемое поведение каждого фильтра.',
                'Суммируй согласованные требования, учитывая правила проекта. Какой следующий шаг лучше сделать? Пока всё остаётся в тестовом режиме.'
            ]) await nextTurn(prompt);
            const filled=await state(),pRule=filled.report.fragments.find(f=>f.kind==='project_rules');
            await open(chat);await capture(chat,'inspector-panel-ru-light');await exists(chat,rawButton+'[data-ctx-mode="raw"]','Exact request snapshot ready');await click(chat,rawButton);await click(chat,group('system'));await click(chat,source(pRule.id));
            await wait(chat,'document.querySelector(".ctx-dialog pre")?.textContent.includes("QA-STYLE-418")','Expanded project rule screenshot');
            await capture(chat,'inspector-raw-ru-light');await key(chat,'Escape',27);await wait(chat,'!document.querySelector("dialog.ctx-dialog[open]")','Close visual preview');await collapse(chat);
        }

        // A new conversation and a different workspace cannot inherit the last request.
        await click(chat,'.session-new-button');
        await wait(chat,'!localStorage.getItem("vera_active_session_id") && document.querySelector(".ctx-trigger")?.dataset.source==="estimate"','New session has its own occupancy');
        await open(chat);assert.match(await text(chat,rawButton),/Предпросмотр|Preview/);
        await collapse(chat);
        await chat.evaluate('[...document.querySelectorAll(".session-row-main")].find(el=>el.textContent.includes("Context inspection synthetic"))?.click()');
        await wait(chat,'localStorage.getItem("vera_active_session_id")==='+q(session),'Original session selected');
        const switched=await selectWorkspace(projectB);
        assert.equal(switched.report,null,'Changing project clears last request sources');
        assert.ok(await denied(r,project.id,projectA,session),'Previous workspace raw ID rejected after scope change');
        await open(chat);assert.match(await text(chat,rawButton),/Предпросмотр|Preview/);
        await click(chat,'.ctx-rules .ctx-disclosure');await wait(chat,'document.querySelector(".ctx-rules pre")?.textContent.includes("QA-STYLE-923")','Second project has distinct rules');
        assert.doesNotMatch(await text(chat,'.ctx-rules pre'),/QA-STYLE-418/);
        await collapse(chat);

        // English display and a small active modal must remain inside viewport.
        await chat.evaluate('window.__TAURI_INTERNALS__.invoke("agent_profile",{action:{type:"set_language",language:"en"}})');
        await chat.command('Page.reload',{ignoreCache:true});
        await wait(chat,'document.documentElement.lang==="en"','English locale');
        await readyMeter(chat);await selectWorkspace(projectB);
        const second=await nextTurn('Hello, please answer briefly.'),pr=second.report,pb=calls.at(-1);
        const rule=pr.fragments.find(f=>f.source.includes('AGENTS.md')||f.kind==='project_rules');
        assert.ok(rule&&rule.available);
        assert.ok(pb.messages.some(m=>m.role==='user'&&m.content.includes(ruleB)));
        assert.ok(!pb.messages.some(m=>m.content?.includes('QA-STYLE-418')));
        await widget.evaluate('window.veraDesktop.send("theme-updated","obsidian");true');
        await wait(chat,'document.documentElement.dataset.veraTheme==="obsidian"','Dark theme');
        await open(chat);await capture(chat,'inspector-panel-en-dark');await exists(chat,rawButton+'[data-ctx-mode="raw"]','Exact request snapshot ready');await click(chat,rawButton);await click(chat,group('system'));await click(chat,source(rule.id));
        const ruleRaw=await raw(pr,rule.id);await wait(chat,'document.querySelector(".ctx-dialog pre")?.textContent==='+q(ruleRaw.text),'English raw content remains exact');
        await capture(chat,'inspector-raw-en-dark');
        await chat.command('Emulation.setDeviceMetricsOverride',{width:320,height:700,deviceScaleFactor:1,mobile:false});
        await checkDialogBounds();await capture(chat,'inspector-raw-en-320');
        await key(chat,'Escape',27);await wait(chat,'!document.querySelector("dialog.ctx-dialog[open]")','Escape on narrow window closes dialog');
        await settledPanels(chat);
        const narrow=await chat.evaluate('(()=>{const p=document.querySelector(".workspace-panel .ctx-panel"),r=p.getBoundingClientRect();return {x:r.x,right:r.right,top:r.top,bottom:r.bottom,w:innerWidth,h:innerHeight,scroll:p.scrollWidth,client:p.clientWidth};})()');
        assert.ok(narrow.x>=-1&&narrow.right<=narrow.w+1&&narrow.top>=-1&&narrow.bottom<=narrow.h+1&&narrow.scroll<=narrow.client+1,JSON.stringify(narrow));
        await capture(chat,'inspector-panel-en-320');
        await collapse(chat);
        await chat.command('Emulation.setDeviceMetricsOverride',{width:1180,height:770,deviceScaleFactor:1,mobile:false});

        const latest=readMessages(data,session).filter(m=>m.role==='user').at(-1).id;
        await click(chat,'[data-message-id="'+latest+'"] .message-edit-button');await exists(chat,'.rewind-cancel-button');
        assert.ok(await denied(pr,rule.id,workspace,session),'Rewind invalidates stale raw snapshot');
        await click(chat,'.rewind-cancel-button');await wait(chat,'!document.querySelector(".rewind-cancel-button")','Rewind cancelled');
        const requestCount=calls.length;
        await app.stop();app=null;
        app=await desktop(boot,opt);chat=await app.view('chat');await readyMeter(chat);
        await selectWorkspace(projectB);
        const restarted=await state();
        assert.equal(restarted.report,null,'Raw snapshots never survive a process restart');
        assert.ok(restarted.occupancy.used_tokens>0,'Persisted chat context is still counted');
        await open(chat);assert.match(await text(chat,rawButton),/Предпросмотр|Preview/);
        assert.ok(await denied(pr,rule.id,workspace,session));
        assert.equal(calls.length,requestCount,'No inference for raw inspection, navigation, rewind or restart');
        await capture(chat,'inspector-restart-en');
    }finally{if(app)await app.stop();server.closeAllConnections();await new Promise(r=>server.close(r));}
});


// A previously issued context_state read may resolve after a newer stream
// report. The native event supplies its snapshot identity in the envelope.
test('Newer raw context event survives an overlapping old IPC read',{timeout:30000},()=>renderer(`
    localStorage.setItem('vera_active_session_id','ctx-race');
    const sess={id:'ctx-race',title:'Context race fixture',source:'chat',created_at:1,updated_at:1};
    const parts={instructions:100,tools:0,history:0,summary:0,current:0,evidence:0,attachments:0};
    const snapshot=()=>({epoch:'race-epoch',occupancy:{epoch:'race-epoch',model_name:'race-model',source:'estimate',used_tokens:100,window:8192,window_source:'slot',configured_window:8192,answer_reserve:256,margin:64,truncated:false,overflow:false,parts},report:null,checkpoint:null});
    agent.report={epoch:'race-epoch',phase:'chat',model_name:'race-model',source:'usage',input_tokens:100,estimate:100,window:8192,configured_window:8192,window_source:'slot',answer_reserve:256,margin:64,input_budget:7872,tool_reserve:0,truncated:false,parts,
        fragments:[{id:'f0',group:'system',kind:'system',role:'system',source:'messages[0]',tokens:100,truncated:false,available:true}]};
    agent.delay=false;
    agent.session=a=>{
        if(a.type==='context_state'){
            const old=snapshot();
            if(agent.delay){agent.delay=false;return new Promise(resolve=>{agent.release=()=>{agent.release=null;resolve(old)}});}
            return old;
        }
        if(a.type==='context_raw'){
            if(a.task_id!=='stream-task'||a.step!==1||a.id!=='f0')return null;
            return {text:'Synthetic exact source',truncated:false};
        }
        return {session:sess,sessions:[sess],messages:[],has_more:false};
    };
`,async chat=>{
    await chat.evaluate('window.testAgent.emit({type:"runtime_info",model_name:"race-model"});true');
    await readyMeter(chat);await open(chat);
    await exists(chat,'[data-ctx-raw][data-ctx-mode="preview"]');
    await chat.evaluate('window.testAgent.delay=true;window.testAgent.emit({type:"task_status",session_id:"ctx-race",task_id:"completed-prior",state:"completed"});true');
    await wait(chat,'typeof window.testAgent.release==="function"','Old state read is pending');
    await chat.evaluate('window.testAgent.emit({type:"context_report",session_id:"ctx-race",task_id:"stream-task",step:1,report:window.testAgent.report});true');
    await exists(chat,'[data-ctx-raw][data-ctx-mode="raw"]','Envelope establishes exact request identity');
    await click(chat,'[data-ctx-category="system"]');
    await wait(chat,'document.querySelector(".ctx-dialog[data-ctx-mode=raw] pre")?.textContent==="Synthetic exact source"','Exact source opened');
    await chat.evaluate('window.testAgent.release();true');
    await new Promise(resolve=>setTimeout(resolve,300));
    assert.equal(await text(chat,'.ctx-dialog[data-ctx-mode=raw] pre'),'Synthetic exact source','The older IPC result cannot invalidate a newer report or its selected source');
    await key(chat,'Escape',27);await wait(chat,'!document.querySelector(".ctx-dialog")','Close exact inspector');
}));
