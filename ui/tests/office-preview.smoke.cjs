const test = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');
const fs = require('node:fs/promises');
const { renderer, until, createSmokeDirectory } = require('./webview2.cjs');
const { seed, word: revisedWord } = require('./office-preview-fixtures.cjs');
const q = JSON.stringify;
async function workingSet(pid) {
    if (!process.env.VERA_OFFICE_METRICS || process.platform !== 'win32') return undefined;
    const {execFile} = require('node:child_process');
    const call = require('node:util').promisify(execFile);
    // Query only our launcher-created test instance, not the user's Vera or other processes.
    const key = Number(pid); if (!Number.isSafeInteger(key) || key < 1) throw Error('Missing test PID');
    const {stdout} = await call('powershell.exe',['-NoProfile','-NonInteractive','-Command',
        '$p=Get-Process -Id '+key+'; [string]$p.WorkingSet64 + " " + [string]$p.PeakWorkingSet64'],{windowsHide:true});
    const [current,peak] = stdout.trim().split(/\s+/).map(Number);
    return {current,peak};
}
const ds = '.office-document', ss = '.office-sheet table';
function script(locale, root, size) {
    return `
    localStorage.setItem('vera_workspace_directory',${q(root)});
    localStorage.setItem('vera_active_session_id','office-qa');
    localStorage.setItem('vera_workspace_panel_width',${q(locale==='ru'?'480':'320')});
    const now=Math.floor(Date.now()/1000);
    agent.profile.language = () => ${q(locale)};
    const file={name:'Field notes.docx',path:${q(path.join(root,'Field notes.docx'))},size:${size}};
    const session={id:'office-qa',title:${q(locale==='ru'?'Сводка погоды':'Weather report')},source:'chat',created_at:now,updated_at:now};
    agent.session = a => a.type==='list'?{sessions:[session]}:a.type==='messages'?{messages:[{id:1,session_id:session.id,role:'assistant',content:${q(locale==='ru'?'Подготовила сводку погоды.':'The weather report is ready.')},kind:'text',created_at:now,metadata:{generated_file:file}}],has_more:false}:{session};
    `;
}
for(const locale of ['ru','en']) test('Office files open inside the workspace (native WebView2): '+locale,{timeout:85000},async()=>{
    const directory=await createSmokeDirectory('office-');
    const root=path.join(directory,'Weather desk'), docs=await seed(root);
    const outside=path.join(directory,'outside.docx');
    await fs.writeFile(outside,docs['Field notes.docx']);
    const stats={locale,xlsxBytes:docs['Weather.xlsx'].length,workbookRows:7501,workbookColumns:4};
    await renderer(script(locale,root,docs['Field notes.docx'].length),async(chat,app,widget)=>{
        const run=chat.evaluate;
        const wait=(js,msg)=>until(()=>run(js),msg,9000);
        const sel=x=>'document.querySelector('+q(x)+')';
        const text=(x,s)=>wait(sel(x)+'?.textContent.includes('+q(s)+')',x+' contains '+s);
        const visible=x=>wait('!!'+sel(x),x+' present');
        const click=async (x,count=1)=>{
            const pos=await run('(()=>{const e='+sel(x)+'; if(!e)throw new Error('+q('missing ' + x)+');e.scrollIntoView({block:"nearest",inline:"nearest"});const r=e.getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2};})()');
            for(let c=1;c<=count;c++) for(const type of ['mousePressed','mouseReleased']) await chat.command('Input.dispatchMouseEvent',{type,button:'left',clickCount:c,...pos});
        };
        const keyboard=async(x,key)=>{
            await run(sel(x)+'.focus()');
            for(const type of ['keyDown','keyUp']) await chat.command('Input.dispatchKeyEvent',{type,key,code:key,windowsVirtualKeyCode:13});
        };
        const row=n=>'.workspace-tree button[title='+q(path.join(root,n))+']';
        const back=async()=>{await click('.office-preview-back');await visible(row('Field notes.docx'));};
        const metrics=async()=>{const {metrics}=await chat.command('Performance.getMetrics');return Object.fromEntries(metrics.filter(m=>['JSHeapUsedSize','Nodes','LayoutDuration'].includes(m.name)).map(m=>[m.name,m.value]));};
        const photo=async(name)=>{
            const dir=process.env.VERA_OFFICE_SCREENSHOTS;
            if(!dir)return;
            await fs.mkdir(dir,{recursive:true});
            const data=await chat.command('Page.captureScreenshot',{format:'png',captureBeyondViewport:false});
            await fs.writeFile(path.join(dir,name+'-'+locale+'.png'),Buffer.from(data.data,'base64'));
        };
        await chat.command('Emulation.setDeviceMetricsOverride',{width:locale==='en'?980:1280,height:locale==='en'?640:800,deviceScaleFactor:1,mobile:false});
        await visible('.vera-workspace-window-actions button[aria-expanded]');
        await wait('document.documentElement.lang === '+q(locale),'locale');
        const theme=locale==='en'?'obsidian':'sakura';
        await widget.evaluate('window.veraDesktop.send("theme-updated",'+q(theme)+');true');
        await wait('document.documentElement.dataset.veraTheme==='+q(theme),'preview theme');
        await run('window.__officeTest={external:[],reads:[],elsewhere:[]}; const api=window.veraDesktop, orig=api.invoke.bind(api);api.invoke=async (a,v)=>{if(["workspace-open-file","open-external-url","workspace-reveal-item"].includes(a)){window.__officeTest.elsewhere.push(a);throw new Error("unexpected external viewer in test");}if(a!=="workspace-office-preview")return orig(a,v); const start=performance.now();try{const data=await orig(a,v);window.__officeTest.reads.push({durationMs:Math.round(performance.now()-start),jsonBytes:new TextEncoder().encode(JSON.stringify(data)).length,sheet:v.sheet||0,page:v.page||0});return data;}catch(err){throw err;}}; true');
        await chat.command('Network.enable');
        await chat.command('Network.setBlockedURLs',{urls:['*://example.invalid/*']});
        await chat.command('Performance.enable');
        await run('performance.clearResourceTimings(); true');
        await click('.vera-workspace-window-actions button[aria-expanded]');
        await visible(row('Field notes.docx'));
        assert.equal(await run('window.__officeTest.reads.length'),0,'listing must not eagerly parse Office files');
        stats.before=await metrics(); stats.nativeBaseline=await workingSet(app.child.pid);
        await click(row('Field notes.docx'),2);
        await text(ds,'Northern lights');
        const word=await run('('+sel(ds)+' && (()=>{const el='+sel(ds)+';return {heading:el.querySelector("h1,h2,h3,h4,h5,h6")?.textContent,rows:[...el.querySelectorAll("tr")].map(r=>[...r.cells].map(c=>c.textContent)),links:el.querySelectorAll("a[href],iframe,embed,object").length,parent:!!el.closest(".workspace-panel")};})())');
        assert.equal(word.heading,'Field notes / Полевые заметки'); assert.deepEqual(word.rows,[['Station','Температура'],['Рига','−7 °C']]); assert.equal(word.links,0); assert.ok(word.parent);
        await text(ds,'Reference note');
        await photo('word');
        await back();
        await run('(()=>{const row='+sel(row('Weather.xlsx'))+';row.addEventListener("keydown",()=>{const t=performance.now();const mo=new MutationObserver(()=>{if(!document.querySelector(".office-sheet table"))return;mo.disconnect();requestAnimationFrame(()=>requestAnimationFrame(()=>{window.__officePaint=Math.round(performance.now()-t)}));});mo.observe(document.body,{childList:true,subtree:true});},{once:true});})()');
        await keyboard(row('Weather.xlsx'),'Enter');
        await text(ss,'Sector 2'); await text(ss,'Temperature');
        const tabs='.office-workbook [role=tab]';
        assert.deepEqual(await run('[...document.querySelectorAll('+q(tabs)+')].map(e=>e.textContent.trim())'),['Weather','Сводка']);
        await wait('Number.isFinite(window.__officePaint)','sheet rendered');stats.keyToTwoAnimationFramesMs=await run('window.__officePaint');
        stats.sheetDOMRows=await run(sel(ss)+'.rows.length');
        assert.ok(stats.sheetDOMRows<=49 && stats.sheetDOMRows>2,'large sheet displayed in a bounded window');
        stats.sheetDOMCells=await run(sel(ss)+'.querySelectorAll("td,th").length');
        stats.firstOpen=await run('window.__officeTest.reads.slice()');
        assert.ok(stats.firstOpen.at(-1).jsonBytes<250000,'bounded sheet payload, not the original workbook');
        assert.ok(await run('(()=>{const e=document.querySelector(".office-preview"),r=e.getBoundingClientRect(),scroll=e.querySelector(".office-scroll");return r.left>=0 && r.right<=innerWidth+1 && r.height>180 && scroll.clientWidth>150 && e.scrollWidth<=e.clientWidth+1 && e.scrollHeight<=e.clientHeight+1})()'),'sheet scrolling stays inside the panel');
        await photo('excel');
        await click('.office-next');
        await wait('!!'+sel(ss)+' && !Array.from('+sel(ss)+'?.querySelectorAll("td")||[]).some(e=>e.textContent==="Sector 2")','next chunk replaces old rows');
        const beforeCached=await run('window.__officeTest.reads.length');await click('.office-prev');await text(ss,'Sector 2');assert.equal(await run('window.__officeTest.reads.length'),beforeCached,'recent page reused without extra IPC');
        await click(tabs+':last-of-type');await text(ss,'Итог');await text(ss,'42');await text(ss,'17');
        assert.ok(await run(sel(ss)+'.textContent.includes("November")'));
        assert.equal(await run(sel(ss)+'.querySelectorAll("iframe,embed,object,a[href]").length'),0);
        stats.after=await metrics(); stats.nativeAfterBrowse=await workingSet(app.child.pid);
        await back();
        await click(row('Incomplete.docx'),2);
        await text('.office-notice[role=alert]',locale==='en'?'damaged':'поврежд');assert.ok(await run('!'+sel(ds)));
        await back();
        await click(row('Oversize.docx'),2);
        await text('.office-notice[role=alert]',locale==='en'?'limit':'лимит');
        await back();
        await click(row('Legacy.xls'),2);
        await wait(sel('.office-preview')+'?.textContent.toLowerCase().includes("xlsx")','legacy files have conversion guidance');
        await back();
        // Reopening via the chat attachment reads the current file, not a stale page from the closed viewer.
        await fs.writeFile(path.join(root,'Field notes.docx'),revisedWord('Updated field report'));
        await visible('.message-generated-file');await click('.message-generated-file');await text(ds,'Updated field report');
        stats.outsideRejected=await run('window.veraDesktop.invoke("workspace-office-preview",'+q({root,path:outside,page:0,sheet:0})+').then(()=>false,()=>true)');
        assert.ok(stats.outsideRejected);
        assert.equal(await widget.evaluate('window.veraDesktop.invoke("workspace-office-preview",'+q({root,path:path.join(root,'Field notes.docx'),page:0,sheet:0})+').then(()=>false,()=>true)'),true,'widget cannot read documents');
        assert.deepEqual(await run('window.__officeTest.elsewhere'),[]);
        assert.ok(await run('!window.testAgent.actions.some(a=>a.type==="submit")'),'preview never adds document contents to the model context');
        assert.deepEqual(await run('performance.getEntriesByType("resource").map(e=>e.name).filter(s=>/^https?:/.test(s)&&!["tauri.localhost","ipc.localhost","localhost","127.0.0.1"].includes(new URL(s).hostname))'),[]);
        stats.reads=await run('window.__officeTest.reads');
        console.log('office-performance '+JSON.stringify(stats));
    },{directory});
});

test('Choose workspace folder returns from Office preview to the live tree',{timeout:45000},async()=>{
    const directory=await createSmokeDirectory('office-choose-');
    const root=path.join(directory,'Workspace');await fs.mkdir(root);
    await fs.writeFile(path.join(root,'Example.docx'),revisedWord());
    await renderer('localStorage.setItem("vera_workspace_directory",'+q(root)+');',async(chat)=>{
        const run=chat.evaluate, wait=(s,m)=>until(()=>run(s),m,10000);
        const button='.welcome-directory', file='.workspace-tree button[title='+q(path.join(root,'Example.docx'))+']';
        const visible=(s)=>wait('!!document.querySelector('+q(s)+')',s+' present');
        const click=async(s,count=1)=>{
            const p=await run('(()=>{const e=document.querySelector('+q(s)+');e.scrollIntoView({block:"nearest"});const r=e.getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2};})()');
            for(let c=1;c<=count;c++) for(const type of ['mousePressed','mouseReleased']) await chat.command('Input.dispatchMouseEvent',{type,button:'left',clickCount:c,...p});
        };
        await visible(button);await click(button);await visible(file);await click(file,2);await visible('.office-document');
        await click(button);await visible(file);
        assert.equal(await run('!!document.querySelector(".office-preview")'),false);
        assert.equal(await run('localStorage.getItem("vera_workspace_directory")'),root);
    },{directory});
});
