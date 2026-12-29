const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const path = require('node:path');
const { renderer, until } = require('./webview2.cjs');
const q = JSON.stringify;
const field = '.vera-workspace-composer-input';
const toggle = '.composer-expand';

const fixture = locale => [
    "agent.profile.language = () => "+q(locale)+";",
    "localStorage.setItem('vera.interface.language',"+q(locale)+");",
    "const chatSession = {id:'composer-fixture',title:'Composer',source:'chat',created_at:1,updated_at:1};",
    "let created=false; agent.session=action=>{ if(action.type==='create')created=true;return {session:chatSession,sessions:created?[chatSession]:[],messages:[],has_more:false}; };",
    "window.qaUploads=[];",
    "agent.upload=(bytes,headers)=>{ const name=new TextDecoder().decode(Uint8Array.from(atob(headers.get('x-vera-name')),c=>c.charCodeAt(0)));window.qaUploads.push(name);return {kind:'file',attachment_id:'sample-doc'}; };"
].join('\n');

async function click(chat, selector) {
    const point = await chat.evaluate('(()=>{const e=document.querySelector('+q(selector)+');const b=e.getBoundingClientRect();const x=b.x+b.width/2,y=b.y+b.height/2;return {x,y,hit:e.contains(document.elementFromPoint(x,y))};})()');
    assert.ok(point.hit, 'Can click '+selector);
    for(const type of ['mousePressed','mouseReleased']) await chat.command('Input.dispatchMouseEvent',{type,button:'left',clickCount:1,x:point.x,y:point.y});
}
async function key(chat, name, code, modifiers=0, text) {
    for(const type of ['keyDown','keyUp']) await chat.command('Input.dispatchKeyEvent',{type,key:name,code:name,windowsVirtualKeyCode:code,modifiers,...(type==='keyDown'&&text?{text,unmodifiedText:text}:{})});
}
async function snap(chat,name) {
    if(!process.env.VERA_COMPOSER_QA_DIR)return;
    const result=await chat.command('Page.captureScreenshot',{format:'png',captureBeyondViewport:false});
    await fs.mkdir(process.env.VERA_COMPOSER_QA_DIR,{recursive:true});
    await fs.writeFile(path.join(process.env.VERA_COMPOSER_QA_DIR,name+'.png'),Buffer.from(result.data,'base64'));
}

for(const locale of ['ru','en'])test('Welcome and persistent expanding composer '+locale, {timeout:80000},()=>renderer(fixture(locale),async(chat,_app,widget)=>{
    const run=chat.evaluate;
    const wait=async(probe,label)=>{try{return await until(()=>run(probe),label,18000);}catch(error){const state=await run('(()=>{const sel=s=>document.querySelector(s), box=s=>sel(s)?.getBoundingClientRect().toJSON();return {left:sel("#sessions-drawer")?.dataset.open,inert:sel("#sessions-drawer")?.inert,layout:box(".vera-workspace-layout"),main:box(".vera-workspace-main"),edit:box(".vera-workspace-composer-input"),focus:document.activeElement?.outerHTML?.slice(0,200),expand:sel(".composer-expand")?.getAttribute("aria-expanded")};})()').catch(()=>({}));throw Error(label+": "+JSON.stringify(state),{cause:error});}};
    const resize=(width,height)=>chat.command('Emulation.setDeviceMetricsOverride',{width,height,deviceScaleFactor:1,mobile:false});
    await resize(1280,800);
    await wait('document.documentElement.lang === '+q(locale)+' && !!document.querySelector(".is-welcome '+field+':enabled")','Empty welcome ready');
    await run('window.testAgent.emit({type:"runtime_info",model_name:"Local-model-Q4_K_M.gguf"});true');
    await wait('document.querySelector(".vera-workspace-runtime-model")?.textContent === "Local-model-Q4_K_M"','Real model selector remains');
    if(await run('document.querySelector(".vera-workspace-layout")?.dataset.sessionsOpen === "true"')) {
        await click(chat,'#hide-sessions-drawer');
        await wait('(()=>{const layout=document.querySelector(".vera-workspace-layout"), drawer=document.querySelector("#sessions-drawer"), main=document.querySelector(".vera-workspace-main");return layout?.dataset.sessionsOpen === "false" && drawer?.inert && !!document.querySelector("#open-sessions-drawer") && !drawer.getAnimations().length && Math.abs(main.getBoundingClientRect().left-layout.getBoundingClientRect().left)<=2;})()','Sidebar closes without resetting composer');
    }
    const geom=()=>run('(()=>{const q=s=>document.querySelector(s).getBoundingClientRect(), main=q(".vera-workspace-main"), form=q(".vera-workspace-composer"), edit=q("'+field+'"), send=q(".composer-send");return {left:form.left,right:form.right,width:form.width,top:form.top,bottom:form.bottom,center:Math.abs((form.left+form.right-main.left-main.right)/2),height:edit.height,sendTop:send.top,sendBottom:send.bottom,sendRight:send.right,hh:innerHeight,ww:innerWidth};})()');
    assert.equal(await run('document.querySelector(".conversation-welcome h1").textContent'),locale==='ru'?'Чем помочь?':'How can I help?');
    await wait('(()=>{const img=document.querySelector(".conversation-welcome img");return img?.complete && img.naturalWidth>300 && img.currentSrc.includes("vera-welcome");})()','Original anime portrait rendered');
    assert.equal(await run('document.querySelector("'+toggle+'").getAttribute("aria-label")'),locale==='ru'?'Развернуть поле ввода':'Expand input');
    const compact=await geom();
    assert.ok(compact.width<=620 && compact.center<=2 && compact.sendBottom<compact.hh && compact.height<110,JSON.stringify(compact));
    await snap(chat,'welcome-'+locale);
    const draft='Alpha beta gamma';
    await run('(()=>{const e=document.querySelector("'+field+'");window.qaComposer=e;e.focus();return true;})()');
    await chat.command('Input.insertText',{text:draft});
    await wait('document.querySelector("'+field+'").value === '+q(draft),'Native inserted draft');
    await run('document.querySelector("'+field+'").setSelectionRange(6,10);true');
    await wait('Number(getComputedStyle(document.querySelector("'+toggle+'")).opacity) > .9','Focus exposes expand button');
    await click(chat,toggle);
    await wait('document.querySelector("'+toggle+'").getAttribute("aria-expanded")==="true"','Pointer expanded');
    assert.deepEqual(await run('(()=>{const e=document.querySelector("'+field+'");return [e===window.qaComposer,e===document.activeElement,e.value,e.selectionStart,e.selectionEnd,e.value.slice(e.selectionStart,e.selectionEnd)];})()'),[true,true,draft,6,10,'beta']);
    const expanded=await geom();
    assert.ok(expanded.height>=compact.height+170 && expanded.sendBottom<expanded.hh,JSON.stringify(expanded));
    await snap(chat,'expanded-'+locale);
    await run('document.querySelector("'+field+'").setSelectionRange('+draft.length+','+draft.length+');true');
    await key(chat,'Enter',13,8,'\r');
    await chat.command('Input.insertText',{text:'Second line'});
    const multiline=draft+'\nSecond line';
    await wait('document.querySelector("'+field+'").value === '+q(multiline),'Shift+Enter inserts a newline, not a submit');
    assert.equal(await run('window.testAgent.actions.filter(a=>a.type==="submit").length'),0);
    // Attach a fixture through the actual file-input handler, not the OS clipboard.
    await run('(()=>{const d=new DataTransfer();d.items.add(new File(["fixture"],"sample.txt",{type:"text/plain"}));const f=document.querySelector(".vera-workspace-composer-wrap input[type=file]");f.files=d.files;f.dispatchEvent(new Event("change",{bubbles:true}));return true;})()');
    await wait('document.querySelector(".attachment-name")?.textContent === "sample.txt"','Attachment visible');
    await resize(490,410);
    await wait('innerHeight===410 && innerWidth===490','Compact viewport');
    const constrained=await geom();
    assert.ok(constrained.top>=0 && constrained.sendBottom<=constrained.hh && constrained.sendRight<=constrained.ww,JSON.stringify(constrained));
    await click(chat,toggle);
    await wait('document.querySelector("'+toggle+'").getAttribute("aria-expanded")==="false"','Pointer collapsed');
    assert.equal(await run('document.querySelector("'+field+'").value'),multiline);
    assert.equal(await run('document.querySelector(".attachment-name")?.textContent'),'sample.txt');
    assert.equal(await run('document.querySelector("'+field+'") === window.qaComposer'),true);
    // Tab can reach the expansion control; Enter activates it without submitting.
    await run('document.querySelector("'+field+'").focus();true');
    await key(chat,'Tab',9);
    await wait('document.activeElement?.matches("'+toggle+'")','Tab reaches expansion control');
    await key(chat,'Enter',13,0,'\r');
    await wait('document.querySelector("'+toggle+'").getAttribute("aria-expanded")==="true"','Keyboard expanded');
    await run('document.querySelector("'+field+'").focus();true');
    await key(chat,'Escape',27);
    await wait('document.querySelector("'+toggle+'").getAttribute("aria-expanded")==="false"','Escape collapses without clearing draft');
    await resize(1280,800);
    await run('document.querySelector("'+field+'").focus();true');
    await key(chat,'Enter',13,0,'\r');
    await wait('window.testAgent.actions.some(a=>a.type==="submit"&&a.text==='+q(multiline)+'&&a.attachment_id==="sample-doc")','Enter sends exact multiline and attachment');
    assert.deepEqual(await run('window.qaUploads'),['sample.txt']);
    await wait('!document.querySelector(".conversation-welcome") && !!document.querySelector(".vera-workspace-stop-button")','Active chat uses same composer + stop');
    await click(chat,'.vera-workspace-stop-button');
    await wait('window.testAgent.actions.some(a=>a.type==="cancel")','Stop still works');
}));
