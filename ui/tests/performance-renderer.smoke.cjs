const test = require('node:test');
const assert = require('node:assert/strict');
const { renderer } = require('./webview2.cjs');

const fs = require('node:fs');
const path = require('node:path');
const ts = require('typescript');
function moduleSource(name, globalName) {
  const source = fs.readFileSync(path.join(__dirname, '../src/services', name), 'utf8');
  const js = ts.transpileModule(source, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS } }).outputText;
  return `(() => { const exports = {}; const require = name => { if (name === './i18n') return {tr: source => source}; throw new Error('Unexpected isolated module dependency: '+name); }; ${js}; window.${globalName} = exports; })()`;
}

test('notes, canvas and keyboard behavior in WebView2', { timeout: 75000 }, () => renderer(`
    agent.status = null;
  `, async ({ evaluate: run, command }) => {
  await run(moduleSource('tiledDrawing.ts', '__tiles'));
  const tiles = await run(`(async () => {
    const { TiledDrawing } = window.__tiles;
    const drawing = new TiledDrawing(6000, 3600);
    const empty = drawing.allocatedPixels;
    drawing.stroke({x: 500, y: 30}, {x: 530, y: 30}, 10, '#ff0000', false);
    const allocated = drawing.allocatedPixels;
    const stored = await drawing.serialize();
    const restored = new TiledDrawing(6000, 3600); await restored.load(stored);
    const canvas = document.createElement('canvas'); canvas.width = 600; canvas.height = 100;
    const ctx = canvas.getContext('2d'); restored.render(ctx, 600, 100, 600, 100);
    const seam = Array.from(ctx.getImageData(512, 30, 1, 1).data);
    restored.stroke({x: 512, y: 30}, {x: 512, y: 30}, 20, '#000000', true);
    ctx.clearRect(0, 0, 600, 100); restored.render(ctx, 600, 100, 600, 100);
    const erased = ctx.getImageData(512, 30, 1, 1).data[3];
    const legacy = document.createElement('canvas'); legacy.width = 1600; legacy.height = 900;
    const old = legacy.getContext('2d'); old.fillStyle = 'white'; old.fillRect(0, 0, 1600, 900);
    old.fillStyle = 'blue'; old.fillRect(1450, 700, 10, 10);
    const migrated = new TiledDrawing(6000, 3600); await migrated.load(legacy.toDataURL('image/png'));
    const legacyPixels = migrated.allocatedPixels;
    const target = document.createElement('canvas'); target.width = 1600; target.height = 900;
    migrated.render(target.getContext('2d'), 1600, 900, 1600, 900);
    const oldColor = Array.from(target.getContext('2d').getImageData(1455, 705, 1, 1).data);
    const loading = restored.load(stored); restored.clear(); await loading;
    return { empty, allocated, seam, erased, legacyPixels, oldColor, cleared: restored.allocatedPixels, loading: restored.loading };
  })()`);
  assert.equal(tiles.empty, 0);
  assert.equal(tiles.allocated, 2 * 512 * 512);
  assert.deepEqual(tiles.seam, [255, 0, 0, 255]);
  assert.equal(tiles.erased, 0);
  assert.equal(tiles.legacyPixels, 512 * 512);
  assert.deepEqual(tiles.oldColor, [0, 0, 255, 255]);
  assert.equal(tiles.cleared, 0); assert.equal(tiles.loading, false);
  await run(`new Promise((resolve, reject) => { const r = indexedDB.open('vera-notes', 1); r.onupgradeneeded = () => r.result.createObjectStore('workspace'); r.onsuccess = () => { const db = r.result; const tx = db.transaction('workspace','readwrite'); tx.objectStore('workspace').put([{id:'a',title:'Старая заметка'}, {id:'b',title:'Вторая'}], 'notes'); tx.oncomplete = () => {db.close();resolve()}; tx.onerror = reject; }; r.onerror = reject; })`);
  await run(moduleSource('noteStorage.ts', '__notes'));
  const storage = await run(`(async () => {
    const notes = await window.__notes.loadWorkspaceNotes();
    const legacyTitle = notes[0].title;
    await window.__notes.saveWorkspaceNotes(notes);
    let puts = 0; const original = IDBObjectStore.prototype.put;
    IDBObjectStore.prototype.put = function(...args) { if (this.name === 'notes-v2') puts++; return original.apply(this,args); };
    const changed = [{...notes[0],title:'Изменено'},notes[1]];
    await window.__notes.saveWorkspaceNotes(changed);
    IDBObjectStore.prototype.put = original;
    return {legacyTitle, puts};
  })()`);
  assert.equal(storage.legacyTitle, 'Старая заметка'); assert.equal(storage.puts, 1);
  // Reload service state to catch deletions incorrectly depending on an in-memory cache.
  await run(moduleSource('noteStorage.ts', '__notesReloaded'));
  const remaining = await run(`(async () => { const notes = await window.__notesReloaded.loadWorkspaceNotes(); await window.__notesReloaded.saveWorkspaceNotes([notes[0]]); return (await window.__notesReloaded.loadWorkspaceNotes()).map(n=>n.id); })()`);
  assert.deepEqual(remaining, ['a']);
  // A synchronous structured-clone failure must roll back earlier writes too.
  const atomic = await run(`(async () => { try { await window.__notesReloaded.saveWorkspaceNotes([{id:'x',title:'Нельзя сохранить частично'},{id:'bad',body:()=>{}}]); } catch {} return (await window.__notesReloaded.loadWorkspaceNotes()).map(n=>n.id); })()`);
  assert.deepEqual(atomic, ['a']);
  async function until(code) { for (let n = 0; n < 200; n++) { if (await run(code)) return; await new Promise(r => setTimeout(r, 20)); } throw new Error(code); }
  async function openCombo(label){
    const sel=JSON.stringify('[aria-label="'+label+'"]');
    await run(`(()=>{const field=document.querySelector(${sel});field.closest('details').open=true;return true})()`);
    await until(`document.querySelector(${sel})?.checkVisibility()`);
    await run(`(()=>{const field=document.querySelector(${sel});field.scrollIntoView({block:'center',behavior:'instant'});field.focus({preventScroll:true});return new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(()=>resolve(true))))})()`);
    await command('Input.dispatchKeyEvent',{type:'keyDown',key:'Enter',code:'Enter',windowsVirtualKeyCode:13});
    await command('Input.dispatchKeyEvent',{type:'keyUp',key:'Enter',code:'Enter',windowsVirtualKeyCode:13});
    await until(`document.querySelector(${sel})?.getAttribute('aria-expanded')==='true' && Boolean(document.querySelector('[role="option"]'))`);
  }
  await until('!!window.testAgent.output');
  await run('window.testAgent.emit({type:"agent_status",ready:true,mode:"text_only"})');
  await until(`Boolean(document.querySelector('button[title="Настройки"]'))`);
  await run(`document.querySelector('button[title="Настройки"]').click()`);
  await until(`Boolean(document.querySelector('.settings-nav'))`);
  await run(`document.querySelector('.settings-home-row[data-section="model"]').click()`);
  await until(`Boolean(document.querySelector('[aria-label="Поддержка изображений моделью"]'))`);
  await openCombo('Поддержка изображений моделью');
  await until(`document.activeElement?.getAttribute('role') === 'combobox' && Boolean(document.activeElement?.getAttribute('aria-activedescendant'))`);
  assert.ok(await run(`document.body.textContent.includes('Текстовая модель') && document.body.textContent.includes('Модель поддерживает изображения')`));
  await run(`document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}))`);
  assert.equal(await run(`document.querySelector('[aria-label="Поддержка изображений моделью"]').getAttribute('aria-expanded')`), 'false');
  assert.ok(await run(`Boolean(document.querySelector('[aria-label="Закрыть настройки"]'))`));
  await until(`getComputedStyle(document.querySelector('.vera-settings')).opacity === '1'`);
  await run(`new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))`);
  await command('Emulation.setDeviceMetricsOverride', { width: 900, height: 950, deviceScaleFactor: 1, mobile: false });
  await run(`document.querySelector('.settings-home-button').click(); true`);
  await until(`Boolean(document.querySelector('.settings-home-row[data-section="schemes"]'))`);
  await run(`document.querySelector('.settings-home-row[data-section="schemes"]').click()`);
  await run(`document.querySelector('.palette-modes [data-mode="light"]').click()`);
  await until(`Boolean(document.querySelector('.palette-choice[data-theme-id="daylight"]'))`);
  await run(`document.querySelector('.palette-choice[data-theme-id="daylight"]').click()`);
  await until(`document.documentElement.dataset.veraTheme === 'daylight'`);
  await run(`document.querySelector('.settings-home-button').click(); true`);
  await until(`Boolean(document.querySelector('.settings-home-row[data-section="model"]'))`);
  await run(`document.querySelector('.settings-home-row[data-section="model"]').click(); new Promise(requestAnimationFrame)`);
  await until(`getComputedStyle(document.querySelector('#settings-model')).display !== 'none'`);
  await openCombo('Обработка изображений по умолчанию');
  await until(`document.activeElement?.getAttribute('role') === 'combobox' && Boolean(document.activeElement?.getAttribute('aria-activedescendant'))`);
  await run(`document.activeElement.dispatchEvent(new KeyboardEvent('keydown',{key:'ArrowDown',bubbles:true}))`);
  await until(`document.getElementById(document.activeElement?.getAttribute('aria-activedescendant'))?.textContent.includes('Только текст')`);
  await run(`document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}))`);
  await run(`new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))`);
  assert.ok(await run(`document.querySelector('.vera-settings').scrollWidth <= document.querySelector('.vera-settings').clientWidth + 1`));
  await run(`document.querySelector('[aria-label="Закрыть настройки"]').click()`);
  await until(`!document.querySelector('.settings-overlay')`);
  await run(`Array.from(document.querySelectorAll('button')).find(b=>b.textContent.trim()==='Заметки').click()`);
  await until(`Boolean(document.querySelector('.note-canvas')?.width > 1)`);
  const zoomControl = `document.querySelector('[aria-label="Масштаб полотна"]')`;
  await run(`${zoomControl}.focus(); true`);
  await command('Input.dispatchKeyEvent', { type: 'keyDown', key: 'End', code: 'End', windowsVirtualKeyCode: 35 });
  await command('Input.dispatchKeyEvent', { type: 'keyUp', key: 'End', code: 'End', windowsVirtualKeyCode: 35 });
  await until(`Number(${zoomControl}.value) > 100 && document.querySelector('.note-canvas-zoom').textContent === ${zoomControl}.value + '%'`);
  await run(`window.__nativeToBlob = HTMLCanvasElement.prototype.toBlob; HTMLCanvasElement.prototype.toBlob = function(callback,...args) { return window.__nativeToBlob.call(this, blob => setTimeout(()=>callback(blob),80),...args); }; true;`);
  async function stroke() {
    const point = await run(`(() => { const r=document.querySelector('.note-canvas').getBoundingClientRect(); return {x:r.left+40,y:r.top+40}; })()`);
    await command('Input.dispatchMouseEvent', { type: 'mousePressed', ...point, button: 'left', clickCount: 1 });
    await command('Input.dispatchMouseEvent', { type: 'mouseMoved', x: point.x+30, y: point.y+5, button: 'left', buttons: 1 });
    await command('Input.dispatchMouseEvent', { type: 'mouseReleased', x: point.x+30, y: point.y+5, button: 'left', clickCount: 1 });
  }
  await stroke();
  const pixelsAtZoom = await run(`document.querySelector('.note-canvas').toDataURL()`);
  await run(`${zoomControl}.focus(); true`);
  await command('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Home', code: 'Home', windowsVirtualKeyCode: 36 });
  await command('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Home', code: 'Home', windowsVirtualKeyCode: 36 });
  await until(`Number(${zoomControl}.value) < 100 && document.querySelector('.note-canvas-zoom').textContent === ${zoomControl}.value + '%'`);
  assert.notEqual(await run(`document.querySelector('.note-canvas').toDataURL()`), pixelsAtZoom);
  // Hold PNG completions across multiple edits and release newest first.
  await run(`window.pendingPng=[];
    const originalSet=Map.prototype.set;
    Map.prototype.set=function(key,value){
      if(typeof value==='symbol' && value.description==='drawing-save')window.saves=this;
      return originalSet.call(this,key,value);
    };
    HTMLCanvasElement.prototype.toBlob=function(cb,...args){
      return __nativeToBlob.call(this,blob=>pendingPng.push(()=>cb(blob)),...args);
    };true`);
  await stroke();
  await until('pendingPng.length===1');
  await stroke();
  await until('pendingPng.length===2');
  await run('pendingPng.pop()();true');
  await until('window.saves?.size===0');
  await stroke();
  await until('pendingPng.length===2');
  await run('pendingPng.shift()();true');
  assert.equal(await run('window.saves.size'),1);
  await run('pendingPng.pop()();true');
  await until('window.saves.size===0');
  await run('HTMLCanvasElement.prototype.toBlob=function(cb,...args){return __nativeToBlob.call(this,b=>setTimeout(()=>cb(b),80),...args)};true');
  // Leave Notes while its asynchronous PNG encoder is deliberately delayed.
  await run(`Array.from(document.querySelectorAll('button')).find(b=>b.textContent.trim()==='Проекты').click()`);
  await until(`(async()=> (await window.__notesReloaded.loadWorkspaceNotes()).some(n=>n.drawing?.startsWith('vera-tiles:1:')))()`);
  await run(`Array.from(document.querySelectorAll('button')).find(b=>b.textContent.trim()==='Заметки').click()`);
  await until(`Boolean(document.querySelector('.note-canvas')?.width > 1)`);
  await run(`new Promise(resolve=>setTimeout(resolve,100))`);
  await stroke();
  await run(`document.querySelector('.note-clear-canvas').click()`);
  await until(`(async()=> (await window.__notesReloaded.loadWorkspaceNotes()).every(n=>!n.drawing))()`);
  for(let i=0;i<20;i++){
    await run('document.querySelector(".notes-list-add").click();true');
    await until('document.querySelectorAll(".note-list-item").length===2');
    await stroke();
    await until('window.saves.size===1');
    await run('document.querySelector(".note-list-delete").click();true');
    await until('document.querySelectorAll(".note-list-item").length===1 && window.saves.size===0');
  }
  await run('new Promise(resolve=>setTimeout(resolve,500))');
  assert.deepEqual(await run('(async()=> (await window.__notesReloaded.loadWorkspaceNotes()).map(n=>n.id))()'),['a']);
}));

// Exercise the real Notes view's recovery path after an IndexedDB outage.
// A legacy localStorage copy is the latest full snapshot, not an additive import.
test('Notes fallback migration replaces deleted stale IndexedDB rows on reopen', {timeout:30000}, () => renderer('agent.status = null;', async ({evaluate:run,command})=>{
  await run(`new Promise((resolve,reject)=>{
    const req=indexedDB.open('vera-notes',2);
    req.onupgradeneeded=()=>{req.result.createObjectStore('workspace');req.result.createObjectStore('notes-v2')};
    req.onsuccess=()=>{
      const db=req.result,tx=db.transaction('notes-v2','readwrite'),store=tx.objectStore('notes-v2');
      store.put({note:{id:'keep',title:'Old retained note',body:'text',tasks:[],updatedAt:1},order:0},'keep');
      store.put({note:{id:'deleted',title:'Stale deleted note',body:'old',tasks:[],updatedAt:1},order:1},'deleted');
      tx.oncomplete=()=>{db.close();resolve(true)};tx.onerror=()=>reject(tx.error);
    };req.onerror=()=>reject(req.error);
  })`);
  await run(`localStorage.setItem('vera_notes_workspace_v1',JSON.stringify([{id:'keep',title:'Recovered latest note',body:'new text',tasks:[],updatedAt:2}]));true`);
  async function wait(code){for(let n=0;n<200;n++){if(await run(code))return;await new Promise(r=>setTimeout(r,20))}throw Error(code)}
  await wait('!!window.testAgent.output');
  await run('window.testAgent.emit({type:"agent_status",ready:true,mode:"text_only"})');
  const openNotes='Array.from(document.querySelectorAll("button")).find(b=>b.textContent.trim()==="Заметки")';
  await wait('!!('+openNotes+')');
  await run(`localStorage.removeItem("vera_notes_workspace_v1");
    window.realGetAll=IDBObjectStore.prototype.getAll;
    IDBObjectStore.prototype.getAll=function(...args){
      if(this.name==="notes-v2"){
        const request=realGetAll.apply(this,args);
        request.addEventListener("success",()=>request.transaction.abort());
        return request;
      }
      return realGetAll.apply(this,args);
    };true`);
  await run(openNotes+'.click();true');
  await wait('!!document.querySelector(".notes-view [role=alert]")');
  await new Promise(resolve=>setTimeout(resolve,1000));
  assert.equal(await run('localStorage.getItem("vera_notes_workspace_v1")'),null);
  await run('IDBObjectStore.prototype.getAll=realGetAll;document.querySelector(".notes-view button").click();true');
  await wait('document.body.innerText.includes("Old retained note") && document.body.innerText.includes("Stale deleted note")');
  await command('Page.reload',{ignoreCache:true});
  await wait('!!window.testAgent.output');
  await run('window.testAgent.emit({type:"agent_status",ready:true,mode:"text_only"})');
  await wait('!!('+openNotes+')');
  await run(`localStorage.setItem('vera_notes_workspace_v1',JSON.stringify([{id:'keep',title:'Recovered latest note',body:'new text',tasks:[],updatedAt:2}]));true`);
  await run(openNotes+'.click();true');
  await wait('localStorage.getItem("vera_notes_workspace_v1")===null');
  const entries=await run(`new Promise((resolve,reject)=>{
    const req=indexedDB.open('vera-notes',2);
    req.onsuccess=()=>{const db=req.result, tx=db.transaction('notes-v2','readonly');const rows=tx.objectStore('notes-v2').getAll();
      rows.onsuccess=()=>{db.close();resolve(rows.result.map(({note})=>({id:note.id,title:note.title,body:note.body})))};rows.onerror=()=>reject(rows.error)};
    req.onerror=()=>reject(req.error)
  })`);
  assert.deepEqual(entries,[{id:'keep',title:'Recovered latest note',body:'new text'}]);
  await command('Page.reload',{ignoreCache:true});
  await wait('!!window.testAgent.output');
  await run('window.testAgent.emit({type:"agent_status",ready:true,mode:"text_only"})');
  await wait('!!('+openNotes+')'); await run(openNotes+'.click();true');
  await wait('document.body.innerText.includes("Recovered latest note")');
  assert.equal(await run('document.body.innerText.includes("Stale deleted note")'),false);
  // A damaged emergency copy must never replace a readable notes database.
  await run('localStorage.setItem("vera_notes_workspace_v1","{broken backup");true');
  await command('Page.reload',{ignoreCache:true});
  await wait('!!window.testAgent.output');
  await run('window.testAgent.emit({type:"agent_status",ready:true,mode:"text_only"})');
  await wait('!!('+openNotes+')'); await run(openNotes+'.click();true');
  await wait('document.body.innerText.includes("Recovered latest note")');
  assert.equal(await run('localStorage.getItem("vera_notes_workspace_v1")'),'{broken backup');
}));
test('Notes first launch, cancelled read and backup quota', {timeout:30000}, () => renderer('agent.status = null;', async ({evaluate:run})=>{
  async function wait(code){
    for(let n=0;n<200;n++){if(await run(code))return;await new Promise(r=>setTimeout(r,20))}
    throw Error(code);
  }
  await wait('!!window.testAgent.output');
  await run('window.testAgent.emit({type:"agent_status",ready:true,mode:"text_only"})');
  const tab = name => 'Array.from(document.querySelectorAll("button")).find(b=>b.textContent.trim()==="'+name+'")';
  await wait('!!('+tab('Заметки')+')');
  await run(`window.nativeOpen=IDBFactory.prototype.open;
    IDBFactory.prototype.open=function(...args){
      if(args[0]!=='vera-notes')return nativeOpen.apply(this,args);
      return window.pendingOpen={};
    };true`);
  await run(tab('Заметки')+'.click();true');
  await wait('!!window.pendingOpen');
  await run(tab('Проекты')+'.click();true');
  await wait('!document.querySelector(".notes-view")');
  await run('IDBFactory.prototype.open=nativeOpen;pendingOpen.onerror();true');
  await new Promise(resolve=>setTimeout(resolve,500));
  assert.equal(await run('localStorage.getItem("vera_notes_workspace_v1")'),null);
  await run(tab('Заметки')+'.click();true');
  await wait('!!document.querySelector(".note-body-input")');
  assert.equal(await run('document.querySelector(".note-body-input").value'),'');
  await run(`IDBObjectStore.prototype.put=function(){throw new Error('write failed')};
    Storage.prototype.setItem=function(){throw new DOMException('full','QuotaExceededError')};
    const body=document.querySelector('.note-body-input');
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype,'value').set.call(body,'draft');
    body.dispatchEvent(new Event('input',{bubbles:true}));true`);
  await wait('document.querySelector(".notes-view [role=alert]")?.textContent.includes("свободное место")');
  assert.equal(await run('document.querySelector(".note-body-input").value'),'draft');
}));

test('Notes blocked upgrade closes late connection and retries', {timeout:30000}, () => renderer('agent.status = null;', async ({evaluate:run})=>{
  await run(moduleSource('noteStorage.ts','__db'));
  assert.deepEqual(await run(`(async()=>{
    const frame=document.body.appendChild(document.createElement('iframe'));
    const old=await new Promise(resolve=>{
      const r=frame.contentWindow.indexedDB.open('vera-notes',1);
      r.onupgradeneeded=()=>r.result.createObjectStore('workspace').put([{id:'old',title:'old'}],'notes');
      r.onsuccess=()=>resolve(r.result);
    });
    let count=0,closed=0,current;
    const open=IDBFactory.prototype.open,close=IDBDatabase.prototype.close;
    IDBFactory.prototype.open=function(...args){
      count++;
      const r=open.apply(this,args);
      r.addEventListener('success',()=>current=r.result);
      return r;
    };
    IDBDatabase.prototype.close=function(){if(this!==old)closed++;return close.call(this)};
    const blocked=await __db.loadWorkspaceNotes().then(()=>false,()=>true);
    old.close();
    const rows=await __db.loadWorkspaceNotes();
    const first=current;
    first.dispatchEvent(new Event('close'));
    first.close();
    await __db.loadWorkspaceNotes();
    first.dispatchEvent(new Event('close'));
    await __db.loadWorkspaceNotes();
    const beforeUpgrade=[blocked,rows[0].title,count,closed];
    await new Promise((resolve,reject)=>{
      const r=open.call(indexedDB,'vera-notes',3);
      r.onblocked=()=>reject(Error('blocked by stale database'));
      r.onsuccess=()=>{r.result.close();resolve()};
    });
    return beforeUpgrade;
  })()`),[true,'old',3,2]);
}));
