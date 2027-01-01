// The WebView is real. Only GitHub/agent IPC is replaced here; native lifecycle
// and real models are covered separately in skills-local-model.smoke.cjs.
const test=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs/promises');
const path=require('node:path');
const {renderer,until}=require('./webview2.cjs');
const q=JSON.stringify;
const source='---\nname: sample\ndescription: A local checklist\n---\n\n  Keep  two spaces.\n<details>literal, not HTML</details>\n';
function fixture(locale){return [
    'localStorage.setItem("vera.interface.language",'+q(locale)+');localStorage.setItem("vera_active_session_id","skills-demo");',
    'agent.profile.language=()=>'+q(locale)+';const session={id:"skills-demo",title:"Test",source:"chat",created_at:1,updated_at:1};agent.session=()=>({session,sessions:[session],messages:[],has_more:false});',
    'const store=window.skillFixture={items:[],ops:[],token:0,expected:"",pending:new Set(),binding:null,global:null};agent.profile.skills=()=>({skills:store.items,warnings:[]});',
    'const source='+q(source)+';const item={name:"sample",title:"Sample",description:"A local checklist",license:"MIT",compatibility:"Windows",activation:"manual",model_profile:"",allowed_tools:[],argument_hint:"full | light",managed:true,enabled:true,source:"github",origin:{kind:"github",repository:"example/sample",revision:"a".repeat(40),reference:"main",path:""}};',
    'const normal=window.fetch;window.fetch=async (input,opts)=>{const u=new URL(input instanceof Request?input.url:input,location.href);if(u.hostname!=="ipc.localhost"||decodeURIComponent(u.pathname.slice(1))!=="agent_skill")return normal(input,opts);const a=JSON.parse(opts.body).action;store.ops.push(a);try{const result=(()=>{switch(a.type){',
    'case "discover":return {repository:"example/sample",revision:"a".repeat(40),reference:"main",paths:["","other"],recommended:""};',
    'case "preview":store.expected="review-"+(++store.token);store.pending.add(store.expected);store.last=a;return {operation:a.operation,previewToken:store.expected,skill:item,content:a.content??source,source:item.origin,files:[],warnings:[]};',
    'case "cancel":const cancelled=store.pending.delete(a.token);if(a.token===store.expected)store.expected="";return {ok:true,cancelled};',
    'case "commit":if(!store.pending.delete(a.token))throw Error("stale_preview");store.expected="";store.items=[{...item,enabled:store.last.operation!=="disable"}];return {ok:true,operation:store.last.operation,name:item.name};',
    'case "global":return store.global;case "set_global":store.global=a.name?{name:a.name,mode:a.mode||"full",revision:"1",scope:"global"}:null;return store.global;',
    'case "session":return store.binding!==undefined?store.binding:store.global;case "set_session":store.binding=a.name?{name:a.name,mode:a.mode||"full",revision:"1",scope:"session"}:null;return store.binding;',
    'case "inherit_session":store.binding=undefined;return store.global;',
    'default:throw Error(a.type);}})();if(a.type==="preview"&&store.pause){store.pause=false;await new Promise(r=>store.release=r);}return Response.json(result,{headers:{"Tauri-Response":"ok"}});}catch(e){return Response.json(String(e),{headers:{"Tauri-Response":"error"}});}};'
].join('\n');}

async function shot(chat,name){
    if(!process.env.VERA_SKILLS_UI_QA_DIR)return;
    const d=process.env.VERA_SKILLS_UI_QA_DIR;await fs.mkdir(d,{recursive:true});
    const result=await chat.command('Page.captureScreenshot',{format:'png',captureBeyondViewport:false});
    await fs.writeFile(path.join(d,name+'.png'),Buffer.from(result.data,'base64'));
}

for(const locale of ['ru','en'])test('GitHub link → compact pinned preview → user commit → @ catalog ('+locale+')',{timeout:65000},()=>renderer(fixture(locale),async chat=>{
    const run=chat.evaluate;const msg=locale==='ru'?'Навыки':'Skills';
    const find=async(selector,label)=>until(()=>run('!!document.querySelector('+q(selector)+')'),label);
    const click=async selector=>run('document.querySelector('+q(selector)+').click()');
    const text=async(selector,value)=>run('(()=>{const e=document.querySelector('+q(selector)+'); e.focus();Object.getOwnPropertyDescriptor(Object.getPrototypeOf(e),"value").set.call(e,'+q(value)+'); e.setSelectionRange(e.value.length,e.value.length);e.dispatchEvent(new Event("input",{bubbles:true}));})()');
    await chat.command('Emulation.setDeviceMetricsOverride',{width:1200,height:800,deviceScaleFactor:1,mobile:false});
    await find('.vera-workspace-composer-input:enabled','Composer ready');
    const emit=async action=>run('testAgent.emit({type:"skill_review",session_id:"skills-demo",task_id:"item",action:'+q(action)+'})');
    await emit({type:'commit',token:'not-user-approved'});
    await emit({type:'discover',url:'https://github.com/example/sample'});
    await find('.sm-inline .skill-review','Review card in the chat');
    assert.equal(await run('skillFixture.ops.filter(a=>a.type==="commit").length'),0);
    assert.equal(await run('skillFixture.ops.find(a=>a.type==="preview").path'),'','Recommended root skill auto-previewed');
    const details='.skill-review details';assert.equal(await run('document.querySelector('+q(details)+').open'),false);
    await click(details+' summary');
    assert.equal(await run('document.querySelector(".skill-review pre").textContent'),source);
    assert.equal(await run('document.querySelectorAll(".skill-review pre details").length'),0);
    assert.ok(await run('document.querySelector(".skill-review dd") && document.querySelector(".skill-review").textContent.includes("a".repeat(40))'));
    await click(details+' summary');
    await shot(chat,'skills-review-'+locale);
    await click('.sm-inline .sm-confirm button:first-child');
    await until(()=>run('!document.querySelector(".sm-inline")'),'Review cancelled');
    assert.equal(await run('skillFixture.items.length'),0);
    assert.equal(await run('skillFixture.expected'),'');
    assert.equal(await run('skillFixture.ops.filter(a=>a.type==="cancel").length'),1);
    await emit({type:'discover',url:'https://github.com/example/sample'});
    await find('.sm-inline .sm-confirm button.sm-primary','Fresh confirmation');
    const discarded=await run('skillFixture.expected');
    await click('.sm-inline .sm-body button:not(.sm-primary):not(.sm-confirm button)');
    await find('.sm-inline .sm-path','Other skill selection');
    assert.equal(await run('skillFixture.expected'),'');
    assert.equal(await run('skillFixture.ops.filter(a=>a.type==="cancel").at(-1).token'),discarded);
    await click('.sm-inline .sm-path');
    await find('.sm-inline .sm-confirm button.sm-primary','Fresh selected preview');
    assert.notEqual(await run('skillFixture.expected'),discarded);
    await click('.sm-inline .sm-confirm button.sm-primary');
    await until(()=>run('skillFixture.items.length===1 && !document.querySelector(".sm-inline .sm-confirm")'),'One installation');
    assert.equal(await run('skillFixture.ops.filter(a=>a.type==="commit").length'),1);
    assert.equal(await run('skillFixture.ops.filter(a=>a.type==="cancel").length'),2);
    await click('.sm-inline .skills-header-actions button:last-child');
    await text('.vera-workspace-composer-input','@sam');
    await find('.composer-skill-menu [role=option]','Mention refreshed');
    assert.match(await run('document.querySelector(".composer-skill-menu").textContent'),/Sample/);
    await text('.vera-workspace-composer-input','');
    await run('[...document.querySelectorAll(".session-nav-item")].find(b=>b.textContent.includes('+q(msg)+')).click()');
    await find('[data-skill-id=sample]','Manager card');
    await click('[data-skill-id=sample] button');
    await text('.sm-session input','light');
    await click('.sm-session button');
    await until(()=>run('skillFixture.binding?.mode==="light"'),'Explicit session binding');
    await chat.command('Emulation.setDeviceMetricsOverride',{width:490,height:620,deviceScaleFactor:1,mobile:false});
    assert.ok(await run('(()=>{const b=document.querySelector(".sm-scroll");return b.scrollWidth<=b.clientWidth+1;})()'));
    await shot(chat,'skills-library-narrow-'+locale);
    await click('.skills-manager .skills-header-actions button:last-child');
    await find('.skill-session-chip','Visible binding in chat');
    assert.match(await run('document.querySelector(".skill-session-chip").textContent'),/@sample · light/);
    await click('.skill-session-chip button');await until(()=>run('!document.querySelector(".skill-session-chip")'),'Turned off without uninstall');
    assert.equal(await run('skillFixture.items.length'),1);
    // Global activation with an explicit chat override, inheritance and global Off.
    await run('[...document.querySelectorAll(".session-nav-item")].find(b=>b.textContent.includes('+q(msg)+')).click()');
    await find('[data-skill-id=sample]','Manager reopened for global scope');
    await click('[data-skill-id=sample] button');
    const setScope=async(value)=>run('(()=>{const e=document.querySelector(".sm-session select");e.value='+q(value)+';e.dispatchEvent(new Event("change",{bubbles:true}));})()');
    await setScope('global');
    await click('.sm-session button');
    await until(()=>run('skillFixture.global?.name==="sample"'),'Applied globally');
    await until(()=>run('document.querySelector(".sm-session button")?.textContent.includes('+q(locale==='ru'?'Выключить':'Turn off')+')'),'Global scope reflects updated binding');
    await click('.skills-manager .skills-header-actions button:last-child');
    assert.equal(await run('!!document.querySelector(".skill-session-chip")'),false,'Existing chat off overrides global');
    await run('[...document.querySelectorAll(".session-nav-item")].find(b=>b.textContent.includes('+q(msg)+')).click()');
    await find('[data-skill-id=sample]','Manager reopened for inheritance');
    await click('[data-skill-id=sample] button');
    await setScope('session');
    await find('.sm-session button:nth-of-type(2)','Inherit global scope control');
    await click('.sm-session button:nth-of-type(2)');
    await until(()=>run('skillFixture.binding===undefined'),'Override removed');
    await click('.skills-manager .skills-header-actions button:last-child');
    await find('.skill-session-chip','Global binding visible');
    assert.match(await run('document.querySelector(".skill-session-chip").textContent'),locale==='ru'?/Все чаты/:/All chats/);
    await run('skillFixture.global={...skillFixture.global,mode:"light"};testAgent.emit({type:"skill_session",session_id:"",state:skillFixture.global})');
    await until(()=>run('document.querySelector(".skill-session-chip")?.textContent.includes("light")'),'Global chat event updates effective scope');
    await click('.skill-session-chip button');await until(()=>run('!document.querySelector(".skill-session-chip")'),'Global Off');
    assert.equal(await run('skillFixture.global'),null);
    assert.equal(await run('skillFixture.ops.filter(a=>a.type==="set_global").length'),2);
    // A previous card's delayed reply must not revoke the newer review token.
    await run('skillFixture.pause=true');
    await emit({type:'discover',url:'https://github.com/example/sample'});
    await until(()=>run('typeof skillFixture.release==="function"'),'First preview response paused');
    const old=await run('skillFixture.expected');
    await emit({type:'discover',url:'https://github.com/example/sample'});
    await find('.sm-inline .sm-confirm button.sm-primary','Replacement preview visible');
    const fresh=await run('skillFixture.expected');
    assert.notEqual(fresh,old);
    await run('skillFixture.release()');
    await until(()=>run('!skillFixture.pending.has('+q(old)+')'),'Late token revoked');
    assert.equal(await run('skillFixture.pending.has('+q(fresh)+')'),true);
    await click('.sm-inline .skills-header-actions button:last-child');
    await until(()=>run('skillFixture.pending.size===0 && !document.querySelector(".sm-inline")'),'Closing replacement revokes only fresh preview');
}));
