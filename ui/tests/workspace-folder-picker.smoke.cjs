const test = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');
const fs = require('node:fs/promises');
const { renderer, until, clickPoint } = require('./webview2.cjs');

const q = JSON.stringify;
const store = 'vera_workspace_directory';

for (const locale of ['ru', 'en']) test('Workspace navigation: ' + locale + ' inline tree, parent and disk navigation through native IPC', { timeout: 85000 }, () =>
  renderer('agent.profile.language = () => ' + q(locale) + '; const session = {id:"folder-test", title:"Demo", source:"chat", created_at:1, updated_at:1}; agent.session = a => ({session, sessions:a.type==="create"?[session]:[], messages:[], has_more:false});', async (chat, app, widget) => {
    const demo = path.join(app.directory, 'Demo');
    const project = path.join(demo, 'Project');
    const source = path.join(project, 'Sources');
    const absent = path.join(project, 'Gone');
    await fs.mkdir(source, {recursive:true});
    for (const sub of ['Design', 'References', 'Screenshots', 'Gone']) await fs.mkdir(path.join(project,sub));
    await fs.writeFile(path.join(project,'notes.txt'), 'synthetic');
    await fs.writeFile(path.join(source,'main.rs'), 'fn main() {}');

    const run = chat.evaluate;
    const wait = (code,msg) => until(() => run(code), msg, 12000);
    const click = async selector => {
      const p=await clickPoint(chat,selector);
      for(const type of ['mousePressed','mouseReleased']) await chat.command('Input.dispatchMouseEvent',{type,button:'left',clickCount:1,...p});
    };
    const enter = async selector => {
      await run('document.querySelector('+q(selector)+').focus()');
      assert.equal(await run('document.activeElement?.matches('+q(selector)+')'),true,'Keyboard focus reaches the row');
      for(const type of ['keyDown','keyUp']) await chat.command('Input.dispatchKeyEvent',{type,key:'Enter',code:'Enter',windowsVirtualKeyCode:13});
    };
    const change = (selector, value) => run('(()=>{const n=document.querySelector('+q(selector)+');Object.getOwnPropertyDescriptor(Object.getPrototypeOf(n),"value").set.call(n,'+q(value)+');n.dispatchEvent(new Event("input",{bubbles:true}));})()');
    const selected = () => run('localStorage.getItem('+q(store)+')');
    const isPage = p => wait('localStorage.getItem('+q(store)+') === '+q(p)+' && document.querySelector(".workspace-panel-heading strong")?.title === '+q(p)+' && !!document.querySelector(".workspace-parent-row:not(:disabled)")', 'Opened '+path.basename(p));
    const tree = '.workspace-tree';


    const here = p => '.workspace-tree [title="'+p.replaceAll('\\','\\\\')+'"]';
    const pick = async p => {
      const selector=here(p);
      await wait('!!document.querySelector('+q(selector)+')','Child available: '+path.basename(p));
      await click(selector); await isPage(p);
    };
    const up = async p => { await click('.workspace-parent-row'); await isPage(p); };
    const drive = path.parse(app.directory).root;
    // Drive enumeration, parent resolution and selection use real Rust IPC. For ancestors
    // above the synthetic test profile, show only the chain to that profile (no user data).
    const ancestors = [];
    for (let p = app.directory; p !== drive; p=path.dirname(p)) ancestors.unshift(p);
    const summaries = {};
    for(let i=0;i<ancestors.length;i++){
      const target = ancestors[i];
      summaries[path.dirname(target)] = [{name:path.basename(target), path:target, isDirectory:true, size:0}];
    }
    await wait('!!document.querySelector(".welcome-directory") && document.documentElement.lang === '+q(locale), 'Welcome with matching language');
    await run('(()=>{const api=window.veraDesktop;const invoke=api.invoke.bind(api);const ancestors='+q(summaries)+';api.invoke=(action,value)=>action==="workspace-directory-page"&&Object.hasOwn(ancestors,value.path)?Promise.resolve({entries:ancestors[value.path]}):invoke(action,value);})()');
    await chat.command('Emulation.setDeviceMetricsOverride',{width:locale==='ru'?1180:980,height:locale==='ru'?760:640,deviceScaleFactor:1,mobile:false});
    const theme=locale==='en'?'obsidian':'sakura';
    await widget.evaluate('window.veraDesktop.send("theme-updated",'+q(theme)+'); true');
    await wait('document.documentElement.dataset.veraTheme==='+q(theme),'Preview uses selected theme');
    await click('.welcome-directory');
    await wait('!!document.querySelector(".workspace-drive-row")','Drive list appears in the existing right panel');
    assert.equal(await selected(),null);
    assert.equal(await run('!!document.querySelector(".folder-picker")'),false);
    assert.equal(await run('!!document.querySelector(".workspace-parent-row")'),false);
    const heading=locale==='en'?'This PC':'Этот компьютер';
    assert.equal(await run('document.querySelector(".workspace-panel-heading strong").textContent'),heading);

    await pick(drive);
    for(const dir of ancestors) await pick(dir);
    await pick(demo); await pick(project);
    await wait('document.querySelector(".workspace-tree")?.textContent.includes("Sources")','Native file list');
    assert.equal(await run('document.querySelector(".workspace-tree").firstElementChild.textContent.trim()'),'../');
    assert.equal(await run('!!document.querySelector(".workspace-parent-row svg, .workspace-files-hint")'),false);
    assert.ok(await run('document.querySelector(".workspace-parent-row").getAttribute("aria-label")'));

    // The expand chevron is separate from changing the working root.
    const sourceSelector=here(source);

    const expand=tree+' .workspace-directory-line:has(>'+sourceSelector.slice(tree.length+1)+') > .workspace-tree-expand';
    await click(expand);
    await wait('document.querySelector(".workspace-tree")?.textContent.includes("main.rs")','Expanded folder reveals its file');
    assert.equal(await selected(),project);
    await click(expand);
    await wait('!document.querySelector(".workspace-tree")?.textContent.includes("main.rs")','Chevron collapses without changing path');
    if(locale==='ru'){
      for(let i=0;i<204;i++)await fs.writeFile(path.join(source,'zz-'+String(i).padStart(3,'0')+'.txt'),'');
      await click(expand);
      await wait('!!document.querySelector(".workspace-page-next")','Nested page available');
      await click('.workspace-page-next');
      await wait('document.querySelector(".workspace-tree").textContent.includes("zz-203.txt")','Last child reachable');
      await click(expand);
      await wait('!document.querySelector(".workspace-page-prev")','Nested page disposed on collapse');
      await run(`window.oldPageInvoke=window.veraDesktop.invoke;
        window.veraDesktop.invoke=(type,v)=>type==='workspace-directory-page' && v.path===${q(source)}
          ?new Promise(resolve=>window.finishChild=()=>resolve({entries:[{name:'STALE_ROW',path:'x'}]}))
          :oldPageInvoke(type,v);true`);
      await click(expand);
      await wait('!!window.finishChild','Pending child');
      await run('window.veraDesktop.invoke=oldPageInvoke;true');
    }
    await enter(sourceSelector); await isPage(source);
    if(locale==='ru'){
      await run('finishChild();true');
      await wait('!!document.querySelector(".workspace-page-next")','New root is paged');
      assert.equal(await run('document.querySelector(".workspace-tree").textContent.includes("STALE_ROW")'),false);
    }
    await wait('document.querySelector(".workspace-tree")?.textContent.includes("main.rs")','Native source directory');
    await enter('.workspace-parent-row'); await isPage(project);
    await wait('document.querySelector(".workspace-tree")?.textContent.includes("notes.txt")','Parent directory restored');

    // Do not commit missing folders or open a separate window.
    await fs.rmdir(absent);
    await click(here(absent));
    await wait('!!document.querySelector(".workspace-panel-error[role=alert]")','Stale folder rejected');
    assert.match(await run('document.querySelector(".workspace-panel-error").textContent'),locale==='en'?/Folder not found/:/Папка не найдена/);
    assert.equal(await selected(),project);
    const refresh=locale==='en'?'Refresh':'Обновить';
    await click('.workspace-heading-actions button[title='+q(refresh)+']');
    await wait('!document.querySelector('+q(here(absent))+')','Refresh removes stale entry');

    // File drag path and file tree stay unmodified.
    const data=await run('(()=>{const f=document.querySelector('+q(here(path.join(project,'notes.txt')))+');const dt=new DataTransfer();f.dispatchEvent(new DragEvent("dragstart",{dataTransfer:dt,bubbles:true,cancelable:true}));return {file:f.draggable,text:dt.getData("text/plain")};})()');
    assert.deepEqual(data,{file:true,text:path.join(project,'notes.txt')});

    assert.equal(await run('!!document.querySelector(".folder-picker")'),false);
    for (const theme of ['obsidian','daylight','terminal','sakura','graphite','aurora']) {
      await widget.evaluate('window.veraDesktop.send("theme-updated",'+q(theme)+'); true');
      await wait('document.documentElement.dataset.veraTheme==='+q(theme),'Theme active');
      assert.ok(await run('(()=>{const panel=document.querySelector(".workspace-panel"),r=panel.getBoundingClientRect(),up=document.querySelector(".workspace-parent-row").getBoundingClientRect();return r.left>=0 && r.right<=innerWidth+1 && r.height<=innerHeight+1 && up.left>=r.left && up.right<=r.right && getComputedStyle(panel).backgroundColor!=="rgba(0, 0, 0, 0)";})()'));
    }
    await widget.evaluate('window.veraDesktop.send("theme-updated",'+q(theme)+'); true');
    await wait('document.documentElement.dataset.veraTheme==='+q(theme),'Preview theme restored');
    if(process.env.VERA_FOLDER_SCREENSHOTS){
      await fs.mkdir(process.env.VERA_FOLDER_SCREENSHOTS,{recursive:true});
      const {data}=await chat.command('Page.captureScreenshot',{format:'png',captureBeyondViewport:false});
      await fs.writeFile(path.join(process.env.VERA_FOLDER_SCREENSHOTS,'navigation-'+locale+'.png'),Buffer.from(data,'base64'));
    }

    // Shortcut merely opens the virtual drives. It must not change the working root.
    await click('.workspace-drives-button');
    await wait('!!document.querySelector(".workspace-drive-row")','Drives visible from current workspace');
    assert.equal(await selected(),project);
    assert.equal(await run('!!document.querySelector(".workspace-files-hint")'),false);
    assert.equal(await run('document.querySelector(".welcome-directory")?.title'),project);
    assert.equal(await run('!!document.querySelector(".workspace-parent-row")'),false);
    assert.equal(await run('!!document.querySelector('+q('.workspace-heading-actions button[aria-label='+q(locale==='en'?'Create file':'Создать файл')+']')+')'),false);
    if(process.env.VERA_FOLDER_SCREENSHOTS){
      const {data}=await chat.command('Page.captureScreenshot',{format:'png',captureBeyondViewport:false});
      await fs.writeFile(path.join(process.env.VERA_FOLDER_SCREENSHOTS,'drives-'+locale+'.png'),Buffer.from(data,'base64'));
    }
    await click('.workspace-return-folder'); await isPage(project);
    await up(demo);
    for(let p=app.directory;;p=path.dirname(p)){await up(p); if(p===drive)break;}
    await click('.workspace-parent-row');
    await wait('!!document.querySelector(".workspace-drive-row")','Going above a drive reaches This PC');
    assert.equal(await selected(),drive, 'Virtual drive list creates no new workspace grant');
    await pick(drive);
    for(const dir of ancestors) await pick(dir);
    await pick(demo); await pick(project);
    assert.equal(await widget.evaluate('window.veraDesktop.invoke("workspace-list-drives").then(()=>false,()=>true)'),true);
    if(locale==='ru'){
      await run('const api=window.veraDesktop, orig=api.startTerminal;window.__fpCmd="";window.__fpStarts=0;api.startTerminal=(size,cb)=>{window.__fpStarts++;return orig(size,e=>{if(e.type==="output")window.__fpCmd+=e.value;cb(e);});};');
      await click('button[title="CMD"]');
      await wait('window.__fpCmd.includes(">")','New native CMD shows a prompt');
      await run('window.veraDesktop.send("terminal-input","if exist notes.txt echo FOLDER_OK_27\\r"); true');
      await wait('window.__fpCmd.split("FOLDER_OK_27").length>=3','Real CMD is in the confirmed folder');
      await click('button[title="Файлы"]'); await up(demo); await click('button[title="CMD"]');
      assert.equal(await run('window.__fpStarts'),1,'Folder changes never restart or inject input into a running terminal');
    }
    const expectedRoot=locale==='ru'?demo:project;
    await run('window.__fpBeforeReload=true'); await chat.command('Page.reload',{ignoreCache:true});
    await wait('!window.__fpBeforeReload && !!document.querySelector(".welcome-directory")','Window reloaded');
    assert.equal(await selected(),expectedRoot);
    await change('.vera-workspace-composer-input','test'); await click('.composer-send');
    await wait('window.testAgent.actions.some(a=>a.type==="submit" && a.workspace==='+q(expectedRoot)+')','Next chat request receives exactly the selected root');
}));
