const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const path = require('node:path');
const { renderer, until } = require('./webview2.cjs');

const fixture = `
    agent.settings = { model: { ctx_size: 8192, temperature: 0.3, top_p: 0.8, top_k: 20,
      min_p: 0, repeat_penalty: 1.1, max_tokens: 0, use_external_server: false },
      audio: {}, tts: {}, ui: {}, interface: { language: 'ru' } };
    agent.tasks = []; agent.saves=[];
    agent.profile.config = () => agent.settings;
    agent.language = 'ru';
    agent.profile.language = () => agent.language;
    agent.profile.set_language = action => { agent.language=action.language; return agent.language; };
    agent.profile.update_model = async action => {
      agent.saves.push(JSON.parse(JSON.stringify(action.patch)));
      await new Promise(resolve=>setTimeout(resolve,220));
      Object.assign(agent.settings.model, action.patch);
      return { restart_required: agent.settings.model.ctx_size!==8192, config: agent.settings };
    };
    agent.profile.heartbeat = () => agent.tasks;
    agent.profile.save_heartbeat = action => { agent.tasks=action.tasks; return {status:'success',tasks:agent.tasks}; };
`;
function settingsApi(chat) {
    const run=chat.evaluate;
    const wait=(probe,message)=>until(()=>run(probe),message);
    const click=selector=>run(`(() => {const e=document.querySelector(${JSON.stringify(selector)}); if(!e)throw new Error('Missing '+${JSON.stringify(selector)}); e.scrollIntoView({block:'nearest'}); e.click();return true})()`);
    const page=async id=>{
        if(!await run(`Boolean(document.querySelector('.settings-home-row[data-section="${id}"]'))`)) {
            await click('.settings-home-button');
            await wait(`Boolean(document.querySelector('.settings-home-row[data-section="${id}"]'))`,'overview');
        }
        await click(`.settings-home-row[data-section="${id}"]`);
        await wait(`Boolean(document.querySelector('#settings-${id}.active'))`,id+' page');
    };
    const number=async(selector,value,blur=true)=>run(`(() => {
        const node=document.querySelector(${JSON.stringify(selector)});
        node.focus();
        Object.getOwnPropertyDescriptor(Object.getPrototypeOf(node),'value').set.call(node,${JSON.stringify(String(value))});
        node.dispatchEvent(new Event('input',{bubbles:true}));
        if(${blur})node.blur(); return true;
    })()`);
    const choose=async(selector,value)=>{
        await run(`new Promise(resolve=>{document.querySelector(${JSON.stringify(selector)}).scrollIntoView({block:'nearest'});requestAnimationFrame(()=>requestAnimationFrame(()=>resolve(true)))})`);
        await click(selector);
        await wait(`Boolean(document.querySelector('.settings-control-popup [data-value=' + ${JSON.stringify(JSON.stringify(String(value)))} + ']'))`,'option opened');
        await click(`.settings-control-popup [data-value="${String(value)}"]`);
    };
    return {run,wait,click,page,number,choose};
}

test('overview, custom settings controls, autosave queue, restart, scheduling and responsive preferences',
    { timeout: 85000 }, () => renderer(fixture, async (chat, app, widget) => {
    const { run, wait, click, page, number, choose }=settingsApi(chat);
    const screenshot=async name=>{
      if(process.env.VERA_SETTINGS_PREVIEW!=='1') return;
      await new Promise(resolve=>setTimeout(resolve,240));
      const shot=await chat.command('Page.captureScreenshot',{format:'png',captureBeyondViewport:false});
      await fs.writeFile(path.join(app.directory,name+'.png'),Buffer.from(shot.data,'base64'));
    };
    await chat.command('Emulation.setDeviceMetricsOverride',{width:1240,height:850,deviceScaleFactor:1,mobile:false});
    await wait(`Boolean(document.querySelector('button[title="Настройки"]:enabled'))`,'settings ready');
    await run('document.querySelector(".sidebar-settings").focus()');
    await click('button[title="Настройки"]');
    await wait(`document.querySelectorAll('.settings-home-row').length===8`,'eight overview pages');
    assert.deepEqual(await run(`[...document.querySelectorAll('.settings-home-row')].map(e=>e.dataset.section).sort()`),["about","appearance","chat","general","memory","model","schemes","voice"]);
    assert.equal(await run(`new Set([...document.querySelectorAll('.settings-home-row')].map(row =>
        row.querySelector('.settings-home-icon svg[aria-hidden="true"] path')?.getAttribute('d')
    ).filter(Boolean)).size`), 8, 'each settings section has its own decorative glyph');
    assert.equal(await run(`document.querySelectorAll('.vera-settings select,.settings-footer').length`),0);
    await widget.evaluate(`window.veraDesktop.send('theme-updated','sakura');true`);
    await wait(`document.documentElement.dataset.veraTheme==='sakura'`,'light theme');
    assert.ok(await run('(()=>{const d=document.querySelector(".settings-window-layer:modal"),r=d?.getBoundingClientRect();return !!r&&r.left>16&&r.top>16&&r.right<innerWidth-16&&r.bottom<innerHeight-16;})()'), 'centered, non-fullscreen settings window');
    assert.ok(await run('document.activeElement.matches(".settings-search")'), 'search receives initial focus');
    await run('document.querySelector(".settings-search").focus()');
    await chat.command('Input.dispatchKeyEvent',{type:'keyDown',key:'Tab',code:'Tab',modifiers:8,windowsVirtualKeyCode:9});
    assert.ok(await run('!!document.activeElement.closest(".settings-window-layer:modal")'), 'Shift-Tab stays inside settings');
    await chat.command('Input.dispatchKeyEvent',{type:'keyDown',key:'k',code:'KeyK',modifiers:2,windowsVirtualKeyCode:75});
    await wait(`document.activeElement.matches('.settings-search')`, 'Ctrl+K focuses settings search');
    await chat.command('Input.dispatchKeyEvent',{type:'keyUp',key:'k',code:'KeyK',windowsVirtualKeyCode:75});
    await chat.command('Input.dispatchKeyEvent',{type:'keyDown',key:'Escape',code:'Escape',windowsVirtualKeyCode:27});
    await wait('!document.querySelector(".settings-overlay")','Escape returns focus to workspace');
    assert.ok(await run('document.activeElement.matches(".sidebar-settings")'),'Escape restores focus to the opener');
    await click('.session-new-button');
    await click('.sidebar-settings');
    await wait(`document.querySelectorAll('.settings-home-row').length===8`, 'sidebar reopens overview');
    await screenshot('home-light');
    await page('appearance');
    await screenshot('appearance-light');
    await choose('#settings-language button[role=combobox]','en');
    await wait(`document.documentElement.lang === 'en' && document.querySelector('.settings-intro h2').textContent === 'Appearance'`,'English applied');
    await screenshot('appearance-en-light');
    await choose('#settings-language button[role=combobox]','ru');
    await wait(`document.documentElement.lang === 'ru'`,'Russian restored');
    await page('chat');
    await choose('#settings-chat-font button[role=combobox]','19');
    await choose('#settings-chat-density button[role=combobox]','compact');
    await click('#settings-chat-logs button[role=switch]');
    await wait(`getComputedStyle(document.querySelector('.settings-preview-user')).fontSize === '19px'
        && document.documentElement.dataset.veraChatDensity==='compact'
        && document.querySelector('#settings-chat-logs button').getAttribute('aria-checked')==='true'`,'display applied');
    assert.deepEqual(await run(`JSON.parse(localStorage.getItem('vera_interface_preferences_v1'))`),{fontFamily:'inter',fontSize:19,density:'compact',logsOnStart:true});
    await screenshot('chat-light');

    await number('.settings-search','Top-k',false);
    await wait(`[...document.querySelectorAll('.settings-search-result')].some(x=>x.textContent.includes('Параметры генерации'))`,'search found generation');
    await screenshot('search-light');
    await click('.settings-search-result');
    await wait(`document.querySelector('#settings-generation').open && Boolean(document.querySelector('#settings-model.active'))`,'search opened exact group');
    const topK='#settings-generation input[max="1000"]';
    await number(topK,32);
    await wait(`window.testAgent.saves.length===1`,'committed blur triggers autosave');
    await number('#settings-generation input[max="3"]',1.25);
    await wait(`window.testAgent.settings.model.top_k===32 && window.testAgent.settings.model.repeat_penalty===1.25 &&
         document.querySelector('[data-settings-save-state]').dataset.settingsSaveState==='saved'`,'edit during IPC persists on next save');
    assert.equal(await run('window.testAgent.saves.length'),2);
    await screenshot('model-generation-light');

    await number('#settings-generation input[aria-label="Лимит токенов ответа"]',100000);
    await wait(`Boolean(document.querySelector('.settings-notice.error[role=alert]'))`,'invalid draft blocked');
    assert.equal(await run('window.testAgent.saves.length'),2,'invalid value never written');
    await number('#settings-generation input[aria-label="Лимит токенов ответа"]',256);
    await wait(`window.testAgent.settings.model.max_tokens===256`,'valid correction saved');
    await number('#settings-model input[max="262144"]',16384);
    await wait(`window.testAgent.settings.model.ctx_size===16384 && Boolean(document.querySelector('[data-settings-restart]'))`,'explicit restart action');
    assert.equal(await run(`Boolean(document.querySelector('.vera-settings'))`),true,'no silent restart');
    await screenshot('model-restart-light');
    await run(`window.restartCount=0;window.confirmCount=0;window.confirm=()=>{window.confirmCount++;return false};
        window.oldSend=window.veraDesktop.send;window.veraDesktop.send=type=>{if(type==='restart-app')window.restartCount++};true`);
    await click('[data-settings-restart]');
    await wait('window.restartCount===1 && !document.querySelector(".settings-overlay")','restart sent once');
    assert.equal(await run('window.confirmCount'),0);
    await run('window.veraDesktop.send=window.oldSend;delete window.confirm;true');
    await click('.sidebar-settings');
    await wait('!!document.querySelector(".settings-home-row")','return after mock restart');

    await page('voice');
    await screenshot('voice-input-light');
    await click('#settings-voice-output');
    await screenshot('voice-output-light');
    assert.equal(await run(`document.querySelectorAll('#settings-voice select').length`),0);
    await page('general');
    await screenshot('general-light');
    await page('memory');
    await screenshot('memory-light');
    await click('.settings-close-button');
    await wait('!document.querySelector(".settings-window-layer:modal")','settings closed before scheduling');
    await click('.sidebar-schedule');
    await wait('!!document.querySelector("#schedule-page .settings-add-button:enabled")','schedule ready');
    await click('#schedule-page .settings-add-button');
    await wait(`Boolean(document.querySelector('[data-task-create]'))`,'schedule draft');
    await click('.schedule-options button:last-child');
    assert.equal(await run('document.querySelectorAll(".schedule-templates button").length'),10);
    await click('.schedule-templates button');
    assert.ok(await run('document.querySelector(".settings-task-text").value.length>0'));
    await click('.schedule-drawer header button');
    await click('.settings-add-button');
    await choose('.settings-task-mode [role=combobox]','reminder');
    await number('.settings-task-text','Тестовое напоминание');
    assert.equal(await run('window.testAgent.tasks.length'),0,'draft is not scheduled');
    await click('[data-task-pause]');
    await wait(`window.testAgent.tasks.length===1 && window.testAgent.tasks[0].task_text==='Тестовое напоминание'`,'schedule autosaved after create');
    assert.equal(await run('window.testAgent.tasks[0].notify_only'),true);
    assert.equal(await run('window.testAgent.tasks[0].enabled'),false);
    await click('.settings-add-button');
    await click('.schedule-options button:last-child');
    await number('.schedule-drawer input[type=search]','разминка');
    assert.equal(await run('document.querySelectorAll(".schedule-templates button").length'),1);
    await click('.schedule-templates button');
    await click('[data-task-create]');
    await wait('window.testAgent.tasks.length===2','enabled template saved');
    assert.ok(await run('window.testAgent.tasks[1].agent_task && !window.testAgent.tasks[1].notify_only && window.testAgent.tasks[1].enabled && window.testAgent.tasks[1].interval_minutes===60'));
    await screenshot('schedule-light');

    await click('.settings-close-button');
    await wait(`!document.querySelector('.vera-settings') && Boolean(document.querySelector('.vera-workspace-log-panel'))`,'preferences active in chat');
    await chat.command('Page.reload');
    await wait(`Boolean(document.querySelector('.vera-workspace-log-panel')) && document.documentElement.dataset.veraChatDensity==='compact'`,'preferences survive reload');
    assert.equal(await run(`getComputedStyle(document.documentElement).getPropertyValue('--vera-chat-font-size').trim()`),'19px');
    await click('button[title="Настройки"]'); await wait(`Boolean(document.querySelector('.settings-home-row'))`,'overview reopened');
    await page('chat');
    assert.equal(await run(`document.querySelector('#settings-chat-font button[role=combobox]').dataset.value`),'19');
    await widget.evaluate(`window.veraDesktop.send('theme-updated','obsidian');true`);
    await wait(`document.documentElement.dataset.veraTheme==='obsidian'`,'dark theme');
    await page('voice'); await screenshot('voice-dark');
    await chat.command('Emulation.setDeviceMetricsOverride',{width:430,height:700,deviceScaleFactor:1,mobile:false});
    await wait('innerWidth===430','narrow viewport');
    assert.ok(await run(`(() => {const e=document.querySelector('.settings-content');return e.scrollWidth<=e.clientWidth+2 && document.querySelector('.settings-close-button').getBoundingClientRect().right<=innerWidth})()`));
    await screenshot('voice-dark-narrow');
    await page('appearance'); await screenshot('appearance-dark-narrow');
    await chat.command('Input.dispatchKeyEvent',{type:'keyDown',key:'Escape',code:'Escape',windowsVirtualKeyCode:27});
    await wait(`!document.querySelector('.vera-settings')`,'Escape closes settings');
}));

test('real Rust profile autosaves model and disabled reminder, close flushes pending edit', {timeout: 65000}, async()=>{
    const http=require('node:http'), {once}=require('node:events');
    const server=http.createServer((req,res)=>{
        if(req.method==='GET' && req.url==='/v1/models') return res.writeHead(200,{'Content-Type':'application/json'}).end(JSON.stringify({data:[{id:'settings-fixture'}]}));
        res.writeHead(404).end();
    });
    server.listen(0,'127.0.0.1'); await once(server,'listening');
    try {
        await renderer('',async(chat,app)=>{
            const {run,wait,click,page,number}=settingsApi(chat);
            await wait(`Boolean(document.querySelector('button[title="Настройки"]:enabled'))`,'settings ready');
            await click('button[title="Настройки"]'); await wait(`Boolean(document.querySelector('.settings-home-row'))`,'overview');
            await page('model'); await click('#settings-generation summary');
            await number('#settings-generation input[aria-label="Лимит токенов ответа"]',256);
            await wait(`document.querySelector('[data-settings-save-state]').dataset.settingsSaveState==='saved'`,'confirmed native model save');
            const configFile=path.join(app.directory,'Vera','data','config.json');
            assert.equal(JSON.parse(await fs.readFile(configFile,'utf8')).model.max_tokens,256);
            const toggle='#settings-model [role=switch][aria-label="Автосжатие контекста"]';
            assert.equal(await run('document.querySelector('+JSON.stringify(toggle)+').getAttribute("aria-checked")'),'false');
            await click(toggle);
            await until(async()=>JSON.parse(await fs.readFile(configFile,'utf8')).model.auto_compact===true,'Auto-compaction toggle persisted enabled');
            assert.equal(await run('document.querySelector('+JSON.stringify(toggle)+').getAttribute("aria-checked")'),'true');
            await click(toggle);
            await until(async()=>JSON.parse(await fs.readFile(configFile,'utf8')).model.auto_compact===false,'Auto-compaction toggle persisted disabled');
            await click('.settings-close-button');
            await wait('!document.querySelector(".settings-window-layer:modal")','settings closed before scheduling');
            await click('.sidebar-schedule');
            await wait('!!document.querySelector("#schedule-page .settings-add-button:enabled")','schedule ready');
            await click('#schedule-page .settings-add-button');
            await number('.schedule-drawer input[type=text]','Тест');
            await number('.settings-task-text','Проверка сохранения');
            await click('[data-task-pause]');
            await wait(`document.querySelector('[data-settings-save-state]')?.textContent.includes('Расписание сохранено')`,'native schedule confirmed');
            const scheduleFile=path.join(app.directory,'Vera','data','heartbeat_tasks.json');
            const task=JSON.parse(await fs.readFile(scheduleFile,'utf8')).find(row=>row.task_text==='Проверка сохранения');
            assert.equal(task.name,'Тест'); assert.equal(task.agent_task,true); assert.ok(!task.notify_only); assert.equal(task.enabled,false);
            await click('.sidebar-settings');
            await wait('!!document.querySelector(".settings-home-row")','return to preferences');
            await page('model'); await click('#settings-generation summary');
            await number('#settings-generation input[aria-label="Лимит токенов ответа"]',384,false);
            await click('.settings-close-button'); await wait(`!document.querySelector('.vera-settings')`,'close flushes valid draft');
            assert.equal(JSON.parse(await fs.readFile(configFile,'utf8')).model.max_tokens,384);
        },{args:['--rust-chat'],environment:root=>({VERA_RUST_CHAT_PROFILE:root,
          VERA_RUST_CHAT_URL:`http://127.0.0.1:${server.address().port}/v1`,VERA_RUST_CHAT_MODEL:'settings-fixture'})});
    } finally {server.closeAllConnections();await new Promise(resolve=>server.close(resolve));}
});
