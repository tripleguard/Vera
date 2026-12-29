const test=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs/promises');
const path=require('node:path');
const {renderer,until}=require('./webview2.cjs');
const {setTimeout:delay}=require('node:timers/promises');

// Isolated renderer fixture. No live profile, microphone, cloud API, or model.
const fixture=[
'agent.settings={model:{path:"D:/fixture/Qwen3.5-4B-Q4_K_M.gguf",ctx_size:8192,temperature:0.3,top_p:0.9,top_k:32,min_p:0.02,repeat_penalty:1.1,max_tokens:0,use_external_server:false},audio:{voice_enabled:true,wake_enabled:false},tts:{voice_name:"Lily",speed:1.15,total_steps:5},ui:{},interface:{language:"ru"}};',
'agent.profile.config=()=>agent.settings;',
'agent.profile.memory=()=>({profile:{имя:42,город:"Пермь",interests:["музыка","наука"],extra:{count:3}},facts:[{id:"sample",text:"Любит музыку",category:"preference"}],categories:["preference"]});',
'agent.profile.language=()=>agent.settings.interface.language;',
'agent.profile.set_language=({language}) => agent.settings.interface.language=language;',
'agent.profile.update_model=({patch,voice,image_mode})=>{Object.assign(agent.settings.model,patch||{});Object.assign(agent.settings.tts,voice||{});return {config:agent.settings,restart_required:false};};',
'agent.profile.update_audio_device=({device,output})=>{agent.settings.audio[output?"output_device":"input_device"]=device;return {active:device};};',
'agent.profile.heartbeat=()=>[];',
'let originalDispatcher=dispatchAgent;dispatchAgent=(command,args,opts)=>{if(command==="agent_task" && args?.action?.type==="voice_inspect")return {inputs:[{name:"USB-преобразователь студийный – Reference Studio Digital Microphone №7 (Very long Windows device name)",host_api:"WASAPI",default_samplerate:48000,is_default:true},{name:"Secondary Mic",host_api:"WASAPI",default_samplerate:44100}],outputs:[{name:"Headphones – Digital audio (High Definition Audio Device)",host_api:"WASAPI",default_samplerate:48000,is_default:true}]};return originalDispatcher(command,args,opts);};',
].join('\n');

test('visual settings QA: every section, light/dark, narrow view and dropdown', {timeout:140000},()=>renderer(fixture,async(chat,app,widget)=>{
    const run=chat.evaluate;
    const wait=(probe,message)=>until(()=>run(probe),message);
    const click=selector=>run('document.querySelector('+JSON.stringify(selector)+').click()');
    const output=process.env.VERA_SETTINGS_QA_DIR;
    const defects=[];
    const stats=[];
    const size=async(width,height)=>{await chat.command('Emulation.setDeviceMetricsOverride',{width,height,deviceScaleFactor:1,mobile:false});await wait('innerWidth==='+width,'viewport resized');};
    // Wait for the scroll event before opening a menu which dismisses on scroll.
    const centerControl=selector=>run('new Promise(resolve=>{document.querySelector('+JSON.stringify(selector)+').scrollIntoView({block:"center"});requestAnimationFrame(()=>requestAnimationFrame(()=>resolve(true)))})');
    const shot=async(name)=>{if(!output)return;const png=await chat.command('Page.captureScreenshot',{format:'png',captureBeyondViewport:false});await fs.writeFile(path.join(output,name+'.png'),Buffer.from(png.data,'base64'));};
    const home=async()=>{await click('button.settings-home-button');await wait('!!document.querySelector("#settings-general.active")','general settings');await run('document.querySelector(".settings-content").scrollTop=0');};
    const select=async id=>{await home();await click('.settings-nav-item[data-section='+JSON.stringify(id)+']');await wait(`!!document.querySelector('#settings-${id}.active')`,'page '+id);await run('document.querySelector(".settings-content").scrollTop=0');await delay(100);};
    const geometry=()=>run(`(()=>{
        const panel=document.querySelector('.vera-settings'), c=document.querySelector('.settings-content');
        const visible=e=>!!e&&e.getClientRects().length&&getComputedStyle(e).visibility!=='hidden'&&getComputedStyle(e).display!=='none';
        const controls=[...panel.querySelectorAll('select,input[type="checkbox"]')].filter(visible).map(e=>e.tagName+':'+e.outerHTML.slice(0,100));
        const active=[...c.querySelectorAll('.settings-anchor.active')].map(e=>e.id);
        const footer=panel.querySelector('.settings-footer');
        const h=panel.querySelector('.settings-intro');
        const bounds=c.getBoundingClientRect(),topbar=panel.querySelector(".settings-header"),close=panel.querySelector(".settings-close-button");
        const closeBounds=close?.getBoundingClientRect();
        // Inspect only visible and enabled styled inputs. Text ellipsis is deliberate.
        const badControls=[...c.querySelectorAll('[role=combobox],[role=switch],input:not([type=hidden]),textarea')].filter(visible).filter(e=>{const r=e.getBoundingClientRect();return r.left<bounds.left-2||r.right>bounds.right+2}).map(e=>e.getAttribute('aria-label')||e.name||e.outerHTML.slice(0,100));
        return {active,overflow:c.scrollWidth-c.clientWidth,scroll:c.scrollHeight,viewport:c.clientHeight,header:h?.getBoundingClientRect().height||0,
            footer:!!footer&&visible(footer)&&footer.getBoundingClientRect().height>0, nativeControls:controls,badControls,
            nav:panel.querySelector('.settings-nav')?.getBoundingClientRect().width,available:bounds.width,topOverflow:topbar?topbar.scrollWidth-topbar.clientWidth:0,
            closeVisible:!!closeBounds&&closeBounds.width>0&&closeBounds.left>=-1&&closeBounds.right<=innerWidth+1&&closeBounds.top>=-1&&closeBounds.bottom<=innerHeight+1};
    })()`);
    const verify=(tag,g)=>{stats.push({tag,...g});if(g.overflow>2)defects.push(tag+' horizontal overflow '+g.overflow);if(g.topOverflow>2||!g.closeVisible)defects.push(tag+' header overflow / hidden close '+JSON.stringify({overflow:g.topOverflow,close:g.closeVisible}));if(g.footer)defects.push(tag+' permanent footer');if(g.nativeControls.length)defects.push(tag+' native controls '+g.nativeControls.join('; '));if(g.badControls.length)defects.push(tag+' control overflow '+g.badControls.join('; '));};
    const theme=async name=>{await widget.evaluate(`window.veraDesktop.send('theme-updated',${JSON.stringify(name)});true`);await wait('document.documentElement.dataset.veraTheme==='+JSON.stringify(name),'theme');};
    if(output)await fs.mkdir(output,{recursive:true});
    await size(1240,850);await wait('!!document.querySelector(\'button[title="Настройки"]\')','settings button');await click('button[title="Настройки"]');
    await wait('!!document.querySelector(".settings-content") && document.querySelectorAll(".settings-nav-item[data-section]").length===8','settings mounted');
    // The UTF-8 test string exercises both shipped subsets, not the Windows fallback.
    const faces=await run(`(async () => {
        await document.fonts.load('14px "Vera Inter"', 'Vera Вера');
        return [...document.fonts].filter(f=>f.family.replace(/["']/g,'')==='Vera Inter'&&f.status==='loaded').length;
    })()`);
    assert.equal(faces,2,'Latin and Cyrillic font subsets available locally');
    const ids=await run('[...document.querySelectorAll(".settings-nav-item[data-section]")].map(e=>e.dataset.section)');
    for(const mode of ['obsidian','sakura']){
        await theme(mode);await home();verify(mode+'-overview',await geometry());await shot(mode+'-overview');
        assert.ok(await run('document.querySelector(".settings-window-layer:modal")?.getBoundingClientRect().width<innerWidth-32 && !!document.querySelector(".settings-window-rail .settings-search")'),'independent modal with persistent search on the rail');
        const folded=await run('document.querySelector(".settings-window-layer").getBoundingClientRect().width');
        await click('.settings-window-expand');
        await wait('document.querySelector(".settings-window-layer").getBoundingClientRect().width>'+folded,'expand dialog');
        await click('.settings-window-expand');
        await wait('document.querySelector(".settings-window-layer").getBoundingClientRect().width==='+folded,'restore dialog');
        await click('.settings-close-button');
        await wait('!document.querySelector(".settings-window-layer:modal")','return to workspace');
        await click('.sidebar-schedule');
        await wait('!!document.querySelector(".settings-add-button:enabled")','schedule ready');
        await delay(250);await shot(mode+'-schedule');
        await click('.settings-add-button');
        await shot(mode+'-editor');
        await click('.schedule-options button:last-child');
        await shot(mode+'-templates');
        await size(430,650);
        assert.ok(await run('document.querySelector(".schedule-drawer").scrollWidth<=innerWidth+1'));
        await shot(mode+'-templates-narrow');
        await chat.command('Input.dispatchKeyEvent',{type:'keyDown',key:'Escape',code:'Escape',windowsVirtualKeyCode:27});
        await wait('!document.querySelector(".schedule-drawer") && !!document.querySelector(".schedule-page")','escape closes editor only');
        await size(1240,850);
        await click('.settings-add-button');
        await click('.schedule-drawer header button');
        await click('.sidebar-settings');
        await wait('!!document.querySelector(".settings-home-row")','overview');
        for(const id of ids){
            await select(id);
            if(id==='memory') await wait('document.querySelector(".memory-map-node.root")?.textContent.includes("42") && document.querySelector(".mg-profile-card")?.textContent.includes("музыка")','legacy numeric and structured profile renders');
            let g=await geometry();verify(mode+'-'+id,g);await shot(mode+'-'+id+'-top');
            if(id==='model'){
                // Advanced generation / runtime / system-prompt fields must be reviewed too.
                await run('[...document.querySelectorAll("#settings-model.active details")].forEach(e=>e.open=true)');
                await delay(120);g=await geometry();verify(mode+'-model-expanded',g);await shot(mode+'-model-expanded-top');
            }
            if(id==='voice'||id==='model'){
                const step=Math.max(100,g.viewport-155);
                let old=-1;
                for(let pos=step,index=1;index<=8;pos+=step,index++){
                    const current=await run(`(()=>{const e=document.querySelector(".settings-content");e.scrollTop=${pos};return e.scrollTop;})()`);
                    if(current===old||current===0)break;old=current;
                    await delay(80);await shot(mode+'-'+id+'-scroll'+index);
                    if(current+g.viewport>=g.scroll-1)break;
                }
            }
        }
        await select('voice');
        const audio=await run('!!document.querySelector("#settings-voice .audio-device-menu [role=combobox]")');
        if(audio){
            const menu='#settings-voice .audio-device-menu [role=combobox]';
            await centerControl(menu);
            await click(menu);await wait('!!document.querySelector(".settings-control-popup")','voice popup');
            await shot(mode+'-voice-popup');
            const b=await run('(()=>{const p=document.querySelector(".settings-control-popup"),r=p.getBoundingClientRect();return {x:r.x,y:r.y,right:r.right,bottom:r.bottom,scroll:p.scrollWidth,width:p.clientWidth}})()');
            if(b.x<0||b.y<0||b.right>1241||b.bottom>851||b.scroll>b.width+1)defects.push(mode+' popup clipped '+JSON.stringify(b));
            await chat.command('Input.dispatchKeyEvent',{type:'keyDown',key:'Escape',code:'Escape',windowsVirtualKeyCode:27});
            await wait('!document.querySelector(".settings-control-popup") && !!document.querySelector(".vera-settings")','escape closed dropdown, not settings');
        }else defects.push(mode+' no custom audio selector');
    }
    await select('voice');
    assert.equal(await run('document.querySelector("#settings-tts").open'),false,'advanced synthesis is deferred');
    await run('document.querySelector(".settings-search").focus()');
    await chat.command('Input.insertText',{text:'Supertonic'});
    await wait('!!document.querySelector(".settings-search-result")','find the advanced control without browsing');
    await click('.settings-search-result');
    await wait('document.querySelector("#settings-tts").open && !!document.querySelector("#settings-tts input")','search reveals advanced synthesis');
    await click('#settings-tts summary');
    for (const id of ['daylight','terminal','aurora','graphite']) {
        await theme(id);
        verify(id+'-voice',await geometry());
    }
    await size(1000,720);await theme('sakura');await select('voice');verify('typical-voice',await geometry());await shot('typical-voice');await select('model');verify('typical-model',await geometry());await shot('typical-model');
    await select('appearance');
    const setLanguage=async value=>{await click('#settings-language [role=combobox]');await wait('!!document.querySelector(".settings-control-popup")','language popup');await click('.settings-control-popup [role=option][data-value='+JSON.stringify(value)+']');await wait('document.documentElement.lang==='+JSON.stringify(value),'language applied');};
    await setLanguage('en');await home();verify('en-overview',await geometry());await shot('en-overview');await select('voice');verify('en-voice',await geometry());await shot('en-voice');await select('model');verify('en-model',await geometry());await shot('en-model');await select('appearance');await setLanguage('ru');
    await size(600,560);await theme('obsidian');await home();verify('narrow-overview',await geometry());await shot('narrow-overview');
    for(const id of ids){await select(id);verify('narrow-'+id,await geometry());await shot('narrow-'+id);}
    await size(430,650);
    await click('.settings-section-jump [role=combobox]');await wait('!!document.querySelector(".settings-control-popup")','compact navigation opens');
    await click('.settings-control-popup [data-value=voice]');await wait('!!document.querySelector("#settings-voice.active")','compact navigation selects voice');
    verify('xs-voice',await geometry());await shot('xs-voice');
    if(await run('!!document.querySelector("#settings-voice .audio-device-menu [role=combobox]")')){
        const selector='#settings-voice .audio-device-menu [role=combobox]';
        await centerControl(selector);
        await click(selector);await wait('!!document.querySelector(".settings-control-popup")','narrow device dropdown');
        await shot('xs-voice-popup');
        const b=await run('(()=>{const p=document.querySelector(".settings-control-popup"),r=p.getBoundingClientRect();return {x:r.x,y:r.y,right:r.right,bottom:r.bottom,scroll:p.scrollWidth,width:p.clientWidth}})()');
        if(b.x<0||b.y<0||b.right>431||b.bottom>651||b.scroll>b.width+1)defects.push('xs voice popup clipped '+JSON.stringify(b));
        await chat.command('Input.dispatchKeyEvent',{type:'keyDown',key:'Escape',code:'Escape',windowsVirtualKeyCode:27});
        await wait('!document.querySelector(".settings-control-popup") && !!document.querySelector(".vera-settings")','narrow escape closed popup');
    }
    if(output)await fs.writeFile(path.join(output,'geometry.json'),JSON.stringify({stats,defects},null,2));
    console.log(JSON.stringify({stats,defects}));
    assert.deepEqual(defects,[]);
}));

// Deliberately held saves and failures make the close/queue race reproducible.
test('settings close cannot drop a pending or failed autosave', {timeout:65000},()=>renderer(fixture+`
window.testAgent.savesStarted=0;
window.testAgent.saveGate=null;
window.testAgent.saveFailure=false;
window.testAgent.confirmations=[];
window.confirm=(text)=>{window.testAgent.confirmations.push(text);return false;};
agent.profile.update_model=async ({patch,voice})=>{
    agent.savesStarted++;
    if(agent.holdSave)await new Promise(resolve=>{agent.saveGate=resolve});
    if(agent.saveFailure)throw Error("QA synthetic save failure");
    Object.assign(agent.settings.model,patch||{});
    Object.assign(agent.settings.tts,voice?.tts||{});
    return {config:agent.settings,restart_required:false};
};
`,async(chat)=>{
    const run=chat.evaluate,wait=(expr,msg)=>until(()=>run(expr),msg);
    const click=selector=>run('document.querySelector('+JSON.stringify(selector)+').click()');
    const page=async()=>{if(!await run('!!document.querySelector("#settings-model.active")')){if(!await run('!!document.querySelector(\'.settings-nav-item[data-section="model"]\')'))await click('.settings-home-button');await click('.settings-nav-item[data-section="model"]');}
        await wait('!!document.querySelector("#settings-generation")','model generation');await run('document.querySelector("#settings-generation").open=true');};
    const field='#settings-generation input[max="1000"]';
    const edit=async value=>run(`(()=>{const n=document.querySelector(${JSON.stringify(field)});if(!n||n.disabled||n.closest("[inert]")||getComputedStyle(n).pointerEvents==="none")return false;n.focus();Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value").set.call(n,${JSON.stringify(String(value))});n.dispatchEvent(new Event("input",{bubbles:true}));n.blur();return true;})()`);
    const escape=()=>chat.command('Input.dispatchKeyEvent',{type:'keyDown',key:'Escape',code:'Escape',windowsVirtualKeyCode:27});
    await wait('!!document.querySelector(\'button[title="Настройки"]\')','settings trigger');
    await click('button[title="Настройки"]');await page();
    await run('window.testAgent.holdSave=true');
    assert.ok(await edit(39));
    await wait('!!window.testAgent.saveGate && !!document.querySelector("[data-settings-save-state=saving]")','first autosave held');
    assert.ok(await run('!!document.querySelector(".settings-close-button:disabled")'),'close visibly disabled while save pending');
    await click('.settings-close-button');await escape();
    assert.ok(await run('!!document.querySelector(".vera-settings")'),'pending save cannot close');
    const modifiedWhileSaving=await edit(41);
    await run('window.testAgent.holdSave=false;window.testAgent.saveGate();window.testAgent.saveGate=null');
    await wait('window.testAgent.settings.model.top_k==='+ (modifiedWhileSaving?41:39),'latest edit persisted');
    await wait('!document.querySelector(".settings-close-button:disabled")','close available');
    await run('window.testAgent.saveFailure=true');assert.ok(await edit(44));
    await wait('!!document.querySelector("[data-settings-save-state=error]") && document.querySelector(".settings-notice.error")?.textContent.includes("QA synthetic save failure")','save error stays visible');
    assert.equal(await run('window.testAgent.settings.model.top_k'),modifiedWhileSaving?41:39);
    await click('.settings-close-button');
    await wait('window.testAgent.confirmations.length>0','close asks about failed draft');
    assert.ok(await run('!!document.querySelector(".vera-settings")'),'cancel preserves dialog');
    assert.equal(await run('document.querySelector('+JSON.stringify(field)+').value'),'44','cancel keeps unsaved edit');
    await run('window.testAgent.saveFailure=false');
    await click('.settings-notice.error button');
    await wait('window.testAgent.settings.model.top_k===44 && !document.querySelector(".settings-close-button:disabled")','retry persisted latest edit');
    // Close itself initiates a flush before the debounce. During that flush,
    // a late edit must either be blocked or be kept, never silently lost.
    await run('window.testAgent.holdSave=true');
    assert.ok(await edit(46));
    await click('.settings-close-button');
    await wait('!!window.testAgent.saveGate && !!document.querySelector("[data-settings-save-state=saving]")','close flush held');
    const changedDuringClose=await edit(47);
    await run('window.testAgent.holdSave=false;window.testAgent.saveGate();window.testAgent.saveGate=null');
    if(changedDuringClose){
        await wait('window.testAgent.settings.model.top_k===47','late close-flush edit persisted');
        if(await run('!!document.querySelector(".vera-settings")')){
            await wait('!document.querySelector(".settings-close-button:disabled")','latest save settled');
            await click('.settings-close-button');
        }
    }
    await wait('!document.querySelector(".vera-settings")','closed after successful flush');
    assert.equal(await run('window.testAgent.settings.model.top_k'),changedDuringClose?47:46);
    await click('button[title="Настройки"]');await page();
    assert.equal(await run('document.querySelector('+JSON.stringify(field)+').value'),changedDuringClose?'47':'46');
}));

// Native storage, in a clean profile. Edit and close immediately instead of waiting for debounce.
test('settings native close flushes an edit before debounce', {timeout:65000},async()=>{
    const http=require('node:http'),{once}=require('node:events');
    const server=http.createServer((req,res)=>{
        if(req.method==='GET'&&req.url==='/v1/models')res.writeHead(200,{'Content-Type':'application/json'}).end(JSON.stringify({data:[{id:'settings-fixture'}]}));
        else res.writeHead(404).end();
    });
    server.listen(0,'127.0.0.1');await once(server,'listening');
    try{await renderer('',async(chat,app)=>{
        const run=chat.evaluate,wait=(expr,msg)=>until(()=>run(expr),msg);
        const click=selector=>run('document.querySelector('+JSON.stringify(selector)+').click()');
        const open=async()=>{await wait('!!document.querySelector(\'button[title="Настройки"]:enabled\')','native settings button');await click('button[title="Настройки"]');await wait('!!document.querySelector(\'.settings-nav-item[data-section="model"]\')','native overview');await click('.settings-nav-item[data-section="model"]');await wait('!!document.querySelector("#settings-generation")','native generation');await run('document.querySelector("#settings-generation").open=true');};
        await open();
        const field='#settings-generation input[max="1000"]';
        await run(`(()=>{const n=document.querySelector(${JSON.stringify(field)});n.focus();Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value").set.call(n,"43");n.dispatchEvent(new Event("input",{bubbles:true}));n.blur();})()`);
        await click('.settings-close-button');
        await wait('!document.querySelector(".vera-settings")','native close flushed pending edit');
        const config=JSON.parse(await fs.readFile(path.join(app.directory,'Vera','data','config.json'),'utf8'));
        assert.equal(config.model.top_k,43);
        await open();assert.equal(await run('document.querySelector('+JSON.stringify(field)+').value'),'43','native persistence on reopen');
    },{args:['--rust-chat'],environment:root=>({VERA_RUST_CHAT_PROFILE:root,VERA_RUST_CHAT_URL:'http://127.0.0.1:'+server.address().port+'/v1',VERA_RUST_CHAT_MODEL:'settings-fixture'})});}
    finally{server.closeAllConnections();await new Promise(resolve=>server.close(resolve));}
});
