const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const path = require('node:path');
const { renderer, until } = require('./webview2.cjs');

const fixture = [
 'agent.settings = {model:{ctx_size:8192,use_external_server:false},audio:{},tts:{voice_name:"Lily",speed:1.15,total_steps:5},ui:{},interface:{language:"ru"}};',
 'agent.profile.config=()=>agent.settings;',
 'agent.profile.language=()=>agent.settings.interface.language;',
 'agent.profile.set_language=({language}) => agent.settings.interface.language=language;',
 'agent.profile.update_model=({patch,voice,image_mode})=>{Object.assign(agent.settings.model,patch||{});agent.lastModelSave=patch;Object.assign(agent.settings.tts,voice||{});return {config:agent.settings,restart_required:false};};',
 'agent.profile.update_audio_device=({device,output})=>{agent.settings.audio[output?"output_device":"input_device"]=device;agent.deviceSaved=device;return {active:device};};',
 'agent.tasks=[]; agent.profile.heartbeat=()=>agent.tasks; agent.profile.save_heartbeat=({tasks})=>{agent.tasks=tasks;return tasks;};',
 'let originalDispatcher = dispatchAgent; dispatchAgent=(command,args,opts)=> {if(command==="agent_task" && args?.action?.type === "voice_inspect") {agent.actions.push(args.action);return {inputs:[{name:"USB-преобразователь студийный – USB Professional Reference Studio Digital Audio Microphone №7 (Very long Windows device name)",index:1,direction:"input",channels:2,host_api:"WASAPI",default_samplerate:48000,is_default:true},{name:"Secondary Mic",index:2,direction:"input",channels:1,host_api:"WASAPI",default_samplerate:44100}, ...Array.from({length:10},(_,i)=>({name:"Audio Input "+(i+3),index:i+3,direction:"input",channels:1,host_api:"WASAPI",default_samplerate:48000}))],outputs:[{name:"Headphones – Digital audio (High Definition Audio Device)",index:1,direction:"output",channels:2,host_api:"WASAPI",default_samplerate:48000,is_default:true}]};} return originalDispatcher(command,args,opts);};',
].join('\n');

test('custom settings comboboxes and switches: keyboard, close semantics, theme, clipping, language, real values', {timeout:80000}, ()=>
    renderer(fixture, async (chat, app, widget) => {
        const run=chat.evaluate;
        const wait=(expression,msg)=>until(()=>run(expression),msg,15000);
        const click=selector=>run('document.querySelector('+JSON.stringify(selector)+').click()');
        const section=async id=>{
            const selector='.settings-nav-item[data-section="'+id+'"]';
            if(!await run('!!document.querySelector('+JSON.stringify(selector)+')')) {
                await click('.settings-home-button');
                await wait('!!document.querySelector('+JSON.stringify(selector)+')','settings home');
            }
            await click(selector);
            await wait('!!document.querySelector("#settings-'+id+'.active")','open '+id);
        };
        const key=async key=>{
            const aliases={ArrowDown:40,ArrowUp:38,PageDown:34,PageUp:33,Home:36,End:35,Escape:27,Enter:13,Tab:9,' ':32};
            const code=key===' '?'Space':key;
            await chat.command('Input.dispatchKeyEvent',{type:'keyDown',key,code,windowsVirtualKeyCode:aliases[key]||0});
            await chat.command('Input.dispatchKeyEvent',{type:'keyUp',key,code,windowsVirtualKeyCode:aliases[key]||0});
        };
        const focus=selector=>run('document.querySelector('+JSON.stringify(selector)+').focus({preventScroll:true})');
        const screenshot=async name=>{
            if (process.env.VERA_SETTINGS_PREVIEW !== '1') return;
            await new Promise(resolve=>setTimeout(resolve,200));
            const pic=await chat.command('Page.captureScreenshot',{format:'png',captureBeyondViewport:false});
            const dest=path.join(app.directory,name+'.png');
            await fs.writeFile(dest,Buffer.from(pic.data,'base64'));
            console.log('PREVIEW '+dest);
        };
        const bounds=()=>run('(()=>{const p=document.querySelector(".settings-control-popup"),t=document.querySelector("[role=combobox][aria-expanded=true]");'+
          'if(!p||!t)return null;const pr=p.getBoundingClientRect(),tr=t.getBoundingClientRect();return {'+
          'inViewport:pr.top>=0&&pr.left>=0&&pr.right<=innerWidth+.5&&pr.bottom<=innerHeight+.5,'+
          'insideDialog:!!p.closest(".vera-settings"),notClipped:p.scrollWidth<=p.clientWidth+1,'+
          'position:getComputedStyle(p).position,above:pr.bottom<=tr.top+.5,below:pr.top>=tr.bottom-.5,'+
          'height:pr.height,active:document.activeElement===t,optionCount:p.querySelectorAll("[role=option]").length};})()');
        const open=async selector=>{
            await run('document.querySelector('+JSON.stringify(selector)+').scrollIntoView({block:"nearest",inline:"nearest",behavior:"instant"})');
            await new Promise(resolve=>setTimeout(resolve,80));
            await focus(selector);
            await click(selector);
            await wait('!!document.querySelector(".settings-control-popup [role=option]")','custom popup');
            const b=await bounds();
            assert.ok(b.inViewport && b.insideDialog && b.notClipped && (b.above || b.below) && b.height<=290,JSON.stringify(b));
            assert.equal(b.position,'fixed');
            return b;
        };
        const choose=async value=>{
            await click('.settings-control-popup [role=option][data-value='+JSON.stringify(value)+']');
            await wait('!document.querySelector(".settings-control-popup")','closed after choose');
        };
        await chat.command('Emulation.setDeviceMetricsOverride',{width:1240,height:850,deviceScaleFactor:1,mobile:false});
        await wait('!!document.querySelector(\'button[title="Настройки"]\')','settings trigger');
        await click('button[title="Настройки"]');
        await wait('!!document.querySelector(".settings-nav-item[data-section=appearance]")','settings index');
        await section('appearance');
        await wait('!!document.querySelector(".vera-settings #settings-language [role=combobox]")','styled language selector');
        const ru='#settings-language [role=combobox]';
        await focus(ru);
        await key('ArrowDown');
        await wait('!!document.querySelector(".settings-control-popup")','keyboard open');
        assert.equal(await run('document.activeElement.getAttribute("role")'),'combobox');
        assert.equal((await bounds()).optionCount,2);
        await key('End');
        await key('Enter');
        await wait('document.documentElement.lang==="en"','keyboard language selected and saved');
        assert.equal(await run('window.testAgent.settings.interface.language'),'en');
        const language='#settings-language [role=combobox]';
        await open(language);
        await key('Escape');
        await wait('!!document.querySelector(".vera-settings")&&!document.querySelector(".settings-control-popup")','one Escape only dismisses popup');
        assert.equal(await run('document.activeElement.getAttribute("role")'),'combobox');
        await open(language);
        await choose('ru');
        await wait('document.documentElement.lang==="ru"','Russian restored');
        await section('chat');
        await wait('!!document.querySelector("#settings-chat.active #settings-chat-density [role=combobox]")','chat settings');
        const density='#settings-chat-density [role=combobox]';
        await open(density);
        await screenshot('custom-select-dark');
        await key('Home');
        await key('Enter');
        await wait('document.documentElement.dataset.veraChatDensity==="compact"','density saved');
        assert.equal(await run('document.querySelector("#settings-chat-density [role=combobox]").dataset.value'),'compact');
        await open(density);
        await run('document.querySelector("#settings-chat-logs [role=switch]").dispatchEvent(new PointerEvent("pointerdown",{bubbles:true}))');
        await wait('!document.querySelector(".settings-control-popup")','outside pointer dismisses');
        await focus('#settings-chat-logs [role=switch]');
        await key(' ');
        await wait('document.querySelector("#settings-chat-logs [role=switch]").getAttribute("aria-checked")==="true"','keyboard switch toggles');
        await wait('(()=>{const s=document.querySelector("#settings-chat-logs .settings-control-track"),p=document.createElement("i");p.style.background="var(--vera-accent)";s.after(p);const ok=getComputedStyle(s).backgroundColor===getComputedStyle(p).backgroundColor;p.remove();return ok;})()','switch animates to theme accent');
        await widget.evaluate('window.veraDesktop.send("theme-updated","sakura");true');
        await wait('document.documentElement.dataset.veraTheme==="sakura"','theme applied');
        await section('voice');
        await wait('document.querySelectorAll("#settings-voice.active .audio-device-menu [role=combobox]").length>=2','device selectors');
        const audio='#settings-voice .audio-device-menu [role=combobox]';
        await focus(audio);
        await click(audio);
        await wait('!!document.querySelector(".settings-control-popup [role=option]")','device popup');
        const long=await run('Array.from(document.querySelectorAll(".settings-control-popup [role=option]")).find(x=>x.textContent.includes("Very long Windows"))?.getAttribute("data-value")');
        assert.ok(long,'long device label offered');
        const b=await bounds();
        assert.ok(b.inViewport && b.notClipped && (b.above||b.below),JSON.stringify(b));
        await screenshot('custom-device-dropdown-light');
        await run('document.querySelector(".settings-control-popup").scrollTop=160');
        await wait('!!document.querySelector(".settings-control-popup") && document.querySelector(".settings-control-popup").scrollTop>0','menu scroll independent of settings pane');
        await key('Home');
        await run('Array.from(document.querySelectorAll(".settings-control-popup [role=option]")).find(x=>x.dataset.value==='+JSON.stringify(long)+').click()');
        await wait('window.testAgent.deviceSaved?.name?.includes("Very long Windows")','selection is passed to native audio device action');
        await chat.command('Emulation.setDeviceMetricsOverride',{width:600,height:560,deviceScaleFactor:1,mobile:false});
        await run('document.querySelector('+JSON.stringify(audio)+').scrollIntoView({block:"center",behavior:"instant"})');
        await new Promise(resolve=>setTimeout(resolve,150));
        await open(audio);
        await screenshot('custom-device-dropdown-compact');
        await key('Tab');
        await wait('!document.querySelector(".settings-control-popup") && !!document.querySelector(".vera-settings")','Tab closes menu without closing settings');
        await click('.settings-close-button');
        await wait('!document.querySelector(".settings-window-layer:modal")','settings closed before scheduling');
        await click('.sidebar-schedule');
        await wait('!!document.querySelector("#schedule-page .settings-add-button:enabled")','schedule opens');
        await click('#schedule-page .settings-add-button');
        await wait('!!document.querySelector("#schedule-page .schedule-drawer")','draft task');
        const taskMode='#schedule-page .settings-task-mode [role=combobox]';
        await open(taskMode);
        await choose('action');
        const repeat='#schedule-page [role=combobox][aria-label="Повтор"]';
        await open(repeat);
        await choose('weekdays');
        assert.equal(await run('window.testAgent.tasks.length'),0,'draft task never auto-created');
        await run('(()=>{const n=document.querySelector("#schedule-page .settings-task-text");Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype,"value").set.call(n,"Синтетическая задача");n.dispatchEvent(new Event("input",{bubbles:true}));})()');
        await wait('!!document.querySelector("[data-task-create]:enabled")','valid draft');
        await click('[data-task-pause]');
        await wait('!!document.querySelector(".schedule-edit")','task added');
        await click('.schedule-edit');
        await wait('window.testAgent.tasks.length===1 && document.querySelector("#schedule-page .settings-task-mode [role=combobox]")?.disabled','explicit created task');
        assert.equal(await run('window.testAgent.tasks[0].notify_only'),false);
        assert.equal(await run('window.testAgent.tasks[0].recurring'),'weekdays');
        assert.equal(await run('window.testAgent.tasks[0].enabled'),false);
        await click(taskMode);
        assert.equal(await run('!!document.querySelector(".settings-control-popup")'),false,'disabled mode cannot open');
        await screenshot('custom-scheduled-task-compact');
        await click('.schedule-drawer header button');
        await click('.sidebar-settings');
        await wait('!!document.querySelector(".settings-home-row")','settings reopened');
        for(const id of ['appearance','chat','model','voice','memory']){
            await section(id);
            await wait('!!document.querySelector("#settings-'+id+'.active")','section loaded '+id);
            assert.equal(await run('document.querySelectorAll("#settings-'+id+'.active select").length'),0,'No OS-native selects in '+id);
        }
    })
);
