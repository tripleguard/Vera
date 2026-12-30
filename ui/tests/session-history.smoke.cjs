const test = require('node:test');
const assert = require('node:assert/strict');
const { renderer } = require('./webview2.cjs');

test('startup, draft sessions, stop and stale history in WebView2', { timeout: 75000 }, () => renderer(`
    if (!localStorage.getItem('vera_test_history_seeded')) {
      localStorage.setItem('vera_test_history_seeded', 'true');
      localStorage.removeItem('vera_active_session_id');
    }
    window.__history = { lists: 0, creates: 0, pending: [], sent: agent.actions };
    const bootObserver = new MutationObserver(() => {
      const boot = document.querySelector('.vera-boot');
      if (!boot) return;
      const dots = getComputedStyle(boot.querySelector('.agent-connection-dots'), '::after');
      window.__history.boot = { text: boot.textContent.trim(), display: getComputedStyle(boot).display, dots: dots.content };
      bootObserver.disconnect();
    });
    bootObserver.observe(document, { childList: true, subtree: true });
    agent.status = null;
    const sessions = ['A', 'B', 'C'].map(id => ({id, title: 'Сессия ' + id, source: 'chat', created_at: 1, updated_at: 1}));
    agent.profile.skills = () => ({skills: [
        {name:'browser', title:'Браузер', description:'Работа со страницами'},
        {name:'documents', title:'Документы', description:'Создание документов'},
    ]});
    agent.session = ({type, session_id}) => {
        if (type === 'create') {
            window.__history.creates++;
            const session = { ...sessions[0], id: 'NEW', title: 'Новая сессия' };
            sessions.unshift(session);
            return {session};
        }
        if (type === 'list') {
            window.__history.lists++;
            return {sessions};
        }
        if (type === 'messages') return new Promise((resolve,reject) => window.__history.pending.push({id:session_id,resolve,reject}));
        return {session: sessions.find(s => s.id === session_id)};
    };
    window.__resolveHistory = (id, content, status=200) => {
      const index = window.__history.pending.findIndex(item => item.id === id);
      if (index < 0) throw new Error('Missing pending history ' + id);
      const request = window.__history.pending.splice(index, 1)[0];
      if (status !== 200) request.reject('History unavailable');
      else request.resolve({messages: [{id:1, session_id:id, role:'assistant', content, kind:'text', created_at:1}], has_more:false});
    };
    window.__selectHistory = id => {
      localStorage.setItem('vera_active_session_id', id);
      window.dispatchEvent(new CustomEvent('vera-active-session-change', {detail:id}));
    };
  `, async ({ evaluate: run, command }) => {
  async function until(code) {
    for (let attempt = 0; attempt < 250; attempt++) {
      if (await run(code)) return;
      await new Promise(resolve => setTimeout(resolve, 20));
    }
    throw new Error(`Condition failed: ${code} ${await run('document.body.innerText.slice(-250)')}`);
  }
  const stop = "document.querySelector('.vera-workspace-stop-button')";
  const composer = "document.querySelector('.vera-workspace-composer-input')";
  const emit = message => run(`window.testAgent.emit(${JSON.stringify(message)}); true`);
  const setInput = text => run(`(() => { const input=${composer};
    Object.getOwnPropertyDescriptor(Object.getPrototypeOf(input),'value').set.call(input,${JSON.stringify(text)});
    input.dispatchEvent(new Event('input',{bubbles:true})); return true; })()`);
  const submit = "document.querySelector('.vera-workspace-composer').dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}))";

  await until('window.testAgent.output && window.__history.lists > 0');
  const boot = await run('window.__history.boot');
  assert.equal(boot?.text, 'Соединение');
  assert.equal(boot.display, 'grid');
  assert.match(boot.dots, /\.{1,3}/);
  await until(`document.querySelector('.agent-connection-overlay')?.textContent.includes('Соединение')`);
  await command('Emulation.setEmulatedMedia', { features: [{ name:'prefers-reduced-motion', value:'no-preference' }] });
  await until(`document.getAnimations().some(animation => animation.animationName === 'vera-connection-dots')`);
  const dotFrames = await run(`(() => {
    const dots = document.querySelector('.agent-connection-overlay .agent-connection-dots');
    const animation = document.getAnimations().find(item => item.animationName === 'vera-connection-dots');
    animation.pause();
    return [100, 500, 900, 1300].map(time => {
      animation.currentTime = time;
      return JSON.parse(getComputedStyle(dots, '::after').content);
    });
  })()`);
  assert.deepEqual(dotFrames, ['.', '..', '...', '.']);
  const voice = {tts:{status:'disabled'}, stt:{status:'ready'}, audio:{status:'ready'}};
  await emit({type:'agent_status', ready:false, mode:'starting', components:{...voice, llm:{status:'starting'}}});
  await until(`${composer} && document.body.textContent.includes('Загрузка модели')`);

  const error = 'Не удалось загрузить модель';
  await emit({type:'agent_status', ready:false, mode:'starting', components:{...voice, llm:{status:'error', error}}});
  await until(`document.querySelector('.agent-connection-error [role="alert"]')?.textContent === ${JSON.stringify(error)}`);
  assert(await run(`!${composer} && !document.querySelector('.agent-connection-label')`));
  await run(`document.querySelector('.agent-connection-error button').click(); true`);
  await until(`Boolean(document.querySelector('#settings-model.active'))`);
  await run(`document.querySelector('.settings-close-button').click(); true`);
  await until(`!document.querySelector('.settings-close-button')`);

  await emit({type:'agent_status', ready:true, mode:'text_only', components:{
    llm:{status:'ready'}, tts:{status:'starting'}, stt:{status:'starting'}, audio:{status:'starting'},
  }});
  await until(`Boolean(${composer}) && !document.querySelector('.agent-connection-overlay')`);
  assert.equal(await run(`localStorage.getItem('vera_active_session_id')`), null);
  assert.equal(await run(`window.__history.pending.length`), 0);
  await run(composer + '.focus(); true');
  await command('Input.insertText', {text: '@'});
  await until("document.querySelectorAll('[role=listbox] [role=option]').length === 2");
  const menuLayout = await run(`(() => {
    const menu = document.querySelector('.composer-skill-menu');
    const option = menu.querySelector('[role=option]');
    return {
      width: menu.getBoundingClientRect().width,
      composerWidth: menu.closest('form').getBoundingClientRect().width,
      optionHeight: option.getBoundingClientRect().height,
      fits: menu.scrollWidth <= menu.clientWidth,
    };
  })()`);
  assert(menuLayout.width <= 361 && menuLayout.width < menuLayout.composerWidth);
  assert(menuLayout.optionHeight <= 44 && menuLayout.fits);
  assert.equal(await run(`(() => {
    const option = document.querySelector('[role=listbox] [role=option]');
    const bounds = option.getBoundingClientRect();
    return option.contains(document.elementFromPoint(bounds.left + bounds.width / 2, bounds.top + bounds.height / 2));
  })()`), true, 'the bare @ menu is visible and clickable above the composer');
  await command('Input.insertText', {text: 'br'});
  await until("document.querySelector('[role=listbox] [role=option]')?.textContent.includes('@browser')");
  assert.equal(await run("document.querySelectorAll('[role=option]').length"), 1);
  await run("document.querySelector('[role=option]').click(); true");
  assert.equal(await run(composer + '.value'), '@browser ');
  assert.equal(await run("window.__history.sent.filter(item=>item.type==='submit').length"), 0);
  await emit({type:'agent_status', ready:true, mode:'text_only', components:{...voice, llm:{status:'ready'}}});
  await setInput('Черновик');
  await run(`document.querySelector('.session-new-button').click(); document.querySelector('.session-new-button').click(); true`);
  assert.equal(await run(`${composer}.value`), 'Черновик');
  assert.equal(await run(`window.__history.creates`), 0);
  await run(`${submit}; ${submit}; true`);
  await until(`window.__history.sent.some(item=>item.type==='submit') && Boolean(${stop})`);
  const task = await run(`window.__history.sent.find(item=>item.type==='submit')`);
  assert.equal(task.session_id, 'NEW');
  assert.equal(await run(`window.__history.creates`), 1);
  assert.equal(await run(`window.__history.sent.filter(item=>item.type==='submit').length`), 1);

  await run(`${stop}.click(); true`);
  assert.deepEqual(await run(`window.__history.sent.find(item=>item.type==='cancel')`),
    {type:'cancel', task_id:task.task_id});
  await until(`${stop}.disabled && document.body.innerText.includes('Останавливаю ответ')`);
  await emit({type:'task_status', state:'running', task_id:task.task_id, session_id:'NEW'});
  await emit({type:'chat_chunk', text:'LATE CHUNK', task_id:task.task_id, session_id:'NEW'});
  await emit({type:'task_status', state:'cancelled', task_id:task.task_id, session_id:'NEW'});
  await until(`!${stop} && !document.body.innerText.includes('Останавливаю ответ')`);
  assert.equal(await run(`document.body.innerText.includes('LATE CHUNK')`), false);

  await run(`document.querySelector('.session-new-button').click(); true`);
  await until(`localStorage.getItem('vera_active_session_id') === null && !document.body.innerText.includes('Черновик')`);
  assert.equal(await run(`window.__history.creates`), 1);
  await run(`window.__selectHistory('A'); true`);
  await until(`window.__history.pending.some(p=>p.id==='A') && Boolean(${composer})`);
  assert(await run(`${composer}.disabled`));
  await run(`window.__resolveHistory('A','INITIAL A HISTORY'); true`);
  await until(`document.body.innerText.includes('INITIAL A HISTORY') && !document.querySelector('.vera-workspace-composer-input').disabled`);

  await setInput('Продолжи диалог');
  await until(`document.querySelector('.vera-workspace-composer-input').value==='Продолжи диалог'`);
  await run(`${submit}; true`);
  await until(`window.__history.sent.some(item=>item.type==='submit' && item.session_id==='A')`);
  assert.equal(await run(`window.__history.sent.filter(item=>item.type==='submit').length`), 2);

  const active = await run("window.__history.sent.find(item=>item.type==='submit' && item.session_id==='A')");
  await emit({type:'task_status', state:'running', task_id:active.task_id, session_id:'A'});
  await emit({type:'chat_chunk', text:'STREAM A START', task_id:active.task_id, session_id:'A'});
  await until("document.body.innerText.includes('STREAM A START')");
  await run(`window.__selectHistory('B'); true`);
  await until(`window.__history.pending.some(p=>p.id==='B')`);
  assert(await run(`document.querySelector('.vera-workspace-composer-input').disabled`));
  await emit({type:'chat_chunk', text:' AND BACKGROUND', task_id:active.task_id, session_id:'A'});
  assert.equal(await run("document.body.innerText.includes('AND BACKGROUND')"), false);
  await run(`window.__selectHistory('A'); true`);
  await until(`window.__history.pending.some(p=>p.id==='A')`);
  await run(`window.__resolveHistory('A','CURRENT A HISTORY'); true`);
  await until(`document.body.innerText.includes('CURRENT A HISTORY') && !document.querySelector('.vera-workspace-composer-input').disabled`);
  await until("document.body.innerText.includes('STREAM A START AND BACKGROUND')");
  await run(`window.__resolveHistory('B','STALE B HISTORY'); true`);
  await run(`new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))`);
  assert(await run(`document.body.innerText.includes('CURRENT A HISTORY') && !document.body.innerText.includes('STALE B HISTORY')`));

  await run("window.__selectHistory('B'); true");
  await until("window.__history.pending.some(p=>p.id==='B')");
  await run("window.__resolveHistory('B','OTHER SESSION'); true");
  await until("document.body.innerText.includes('OTHER SESSION')");
  await run("window.__selectHistory('A'); true");
  await until("window.__history.pending.some(p=>p.id==='A')");
  await emit({type:'chat', role:'assistant', text:'STREAM A FINAL', task_id:active.task_id, session_id:'A', message_id:2});
  await emit({type:'task_status', state:'completed', task_id:active.task_id, session_id:'A'});
  await run("window.__resolveHistory('A','HISTORY BEFORE FINAL'); true");
  await until("document.body.innerText.includes('HISTORY BEFORE FINAL') && document.body.innerText.includes('STREAM A FINAL')");
  assert.equal(await run("document.body.innerText.split('STREAM A FINAL').length"), 2);
  assert.equal(await run("document.body.innerText.includes('AND BACKGROUND')"), false);

  await run(`window.__selectHistory('C'); true`);
  await until(`window.__history.pending.some(p=>p.id==='C')`);
  await run(`window.__resolveHistory('C','not a successful history',503); true`);
  await until(`document.body.innerText.includes('Ошибка переключения сессии')`);
  assert(await run(`document.querySelector('.vera-workspace-composer-input').disabled`));
  assert.equal(await run(`window.__history.sent.filter(item=>item.type==='submit').length`), 2);

  await run('window.testAgent.reconnect(); true');
  await until("window.testAgent.watches > 1 && window.__history.pending.some(p=>p.id==='C')");
  await emit({type:'agent_status', ready:true, mode:'text_only'});
  await run(`window.__resolveHistory('C','HISTORY AFTER RECONNECT'); true`);
  await until(`document.body.innerText.includes('HISTORY AFTER RECONNECT') && !${composer}.disabled`);
  assert.equal(await run(`localStorage.getItem('vera_active_session_id')`), 'C');
}));

test('session drawer ignores stale lists after switching, hiding and deleting', {timeout:30000},()=>renderer(`
  agent.status=null;
  window.lists=[];
  agent.session=({type,archived})=>type==='list'
    ? new Promise(resolve=>lists.push({archived,resolve})) : {ok:true};
  window.answer=(i,title)=>lists[i].resolve({sessions:title?[{id:title,title,updated_at:1,created_at:1}]:[]});
`,async({evaluate:run})=>{
  async function wait(code){
    for(let i=0;i<200;i++){if(await run(code))return;await new Promise(r=>setTimeout(r,20))}
    throw Error(code+' '+await run('JSON.stringify(lists.map(l=>l.archived))'));
  }
  const toggle='document.querySelectorAll(".session-nav-item")[document.querySelectorAll(".session-nav-item").length-2].click()';
  const rows='document.querySelector("#sessions-drawer").textContent';
  await wait('lists.length===1');
  await run(toggle);
  await wait('lists.length===2 && lists[1].archived');
  await run('answer(1,"archive-row")');
  await wait(rows+'.includes("archive-row")');
  await run('answer(0,"obsolete")');
  await new Promise(r=>setTimeout(r,150));
  assert.equal(await run(rows+'.includes("obsolete")'),false);
  await run(toggle);
  await wait('lists.length===3');
  await run('document.querySelector("#hide-sessions-drawer").click()');
  await wait('!!document.querySelector("#open-sessions-drawer")');
  await run('document.querySelector("#open-sessions-drawer").click()');
  await wait('lists.length===4');
  await run('answer(3,"current");answer(2,"obsolete")');
  await wait(rows+'.includes("current")');
  await run('dispatchEvent(new Event("vera-sessions-revision"))');
  await wait('lists.length===5');
  for(const selector of ['.session-row-menu','.session-context-menu .danger','#sessions-drawer .session-delete-confirm .danger']){
    await wait('!!document.querySelector("'+selector+'")');
    await run('document.querySelector("'+selector+'").click()');
  }
  await wait('!document.querySelector("#sessions-drawer .session-delete-confirm")');
  await run('answer(4,"current")');
  await wait('lists.length===6');
  await run('answer(5,null)');
  await new Promise(r=>setTimeout(r,250));
  assert.equal(await run(rows+'.includes("current")'),false);
}));

test('session drawer coalesces events and cancels idle checks when hidden', {timeout:30000},()=>renderer(`
  agent.status=null;
  window.calls=0;
  window.idleChecks=new Map();
  const arm=window.setTimeout, cancel=window.clearTimeout;
  window.setTimeout=(fn,ms,...args)=>{
    const id=arm(fn,ms,...args);
    if(ms===60000)idleChecks.set(id,fn);
    return id;
  };
  window.clearTimeout=id=>{idleChecks.delete(id);cancel(id)};
  agent.session=({type})=>{
    if(type!=='list')return {};
    calls++;
    if(calls===2)return new Promise(resolve=>window.finish=()=>resolve({sessions:[]}));
    return {sessions:[{id:'one',title:'row'+calls,updated_at:1}]};
  };
`,async({evaluate:run})=>{
  async function wait(code){
    for(let i=0;i<200;i++){if(await run(code))return;await new Promise(r=>setTimeout(r,20))}
    throw Error(code+' '+await run('[calls,idleChecks.size]'));
  }
  await wait('calls===1 && idleChecks.size===1');
  await run('dispatchEvent(new Event("focus"))');
  await wait('calls===2');
  await run('for(let i=0;i<10;i++)dispatchEvent(new Event("vera-sessions-revision"));true');
  await new Promise(r=>setTimeout(r,300));
  assert.equal(await run('calls'),2);
  await run('finish()');
  await wait('calls===3 && idleChecks.size===1');
  await run('const [id,fn]=idleChecks.entries().next().value;clearTimeout(id);fn();true');
  await wait('calls===4 && idleChecks.size===1 && document.body.textContent.includes("row4")');
  await run('document.querySelector("#hide-sessions-drawer").click()');
  await wait('idleChecks.size===0');
  await run('dispatchEvent(new Event("focus"));dispatchEvent(new Event("vera-sessions-revision"))');
  await new Promise(r=>setTimeout(r,300));
  assert.equal(await run('calls'),4);
}));

test('session search sends debounced queries, rejects stale results and pages', {timeout:30000},()=>renderer(`
  agent.status=null;
  window.searchCalls=[];
  agent.session=({type,query,archived,cursor})=>{
    if(type==='messages')return {messages:[],has_more:false};
    if(type!=='list')return {};
    searchCalls.push({query,archived,cursor});
    const row=(id,title)=>({id,title,updated_at:1,created_at:1,preview:'',archived});
    if(query==='old')return new Promise(resolve=>window.finishOld=()=>resolve({sessions:[row('stale','stale-row')]}));
    if(query==='проект')return cursor?{sessions:[row('201','Проект 201')]}:
      {sessions:Array.from({length:200},(_,i)=>row(String(i),'Проект '+i)), next_cursor:[false,'1','199']};
    if(query)return {sessions:[]};
    return {sessions:[row('main','initial-row')]};
  };
`,async({evaluate:run})=>{
  async function wait(code){
    for(let i=0;i<250;i++){if(await run(code))return;await new Promise(r=>setTimeout(r,20))}
    throw Error(code+' '+await run('JSON.stringify(searchCalls.slice(-4))'));
  }
  const input = s=>run(`(()=>{const el=document.querySelector('.session-search input');
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(el,${JSON.stringify(s)});
    el.dispatchEvent(new Event('input',{bubbles:true}));return true})()`);
  const body='document.querySelector("#sessions-drawer").textContent';
  await wait(body+'.includes("initial-row")');
  await run('document.querySelector(".sidebar-search-button").click()');
  await wait('!!document.querySelector(".session-search input")');
  await input('old');
  await wait('!!window.finishOld');
  await input('пр');
  await input('проект');
  await wait('document.querySelectorAll(".session-row").length===200');
  await run('finishOld();true');
  await new Promise(r=>setTimeout(r,90));
  assert.equal(await run('searchCalls.some(x=>x.query==="пр")'),false);
  assert.equal(await run(body+'.includes("stale-row")'),false);
  await run('document.querySelector(".session-next").click()');
  await wait(body+'.includes("Проект 201")');
  assert.equal(await run('document.querySelectorAll(".session-row").length'),1);
  await run('document.querySelector(".session-row-main").click()');
  await wait('localStorage.getItem("vera_active_session_id")==="201"');
  await wait(body+'.includes("Проект 201")');
  await run('document.querySelector(".session-prev").click()');
  await wait('document.querySelectorAll(".session-row").length===200');
  await input('%_');
  await wait(body+'.includes("Сессии не найдены")');
  await input('');
  await wait(body+'.includes("initial-row")');
}));

test('real SQLite session search across pages in WebView2', {timeout:120000},async()=>{
  const {createSmokeDirectory,until}=require('./webview2.cjs');
  const {DatabaseSync}=require('node:sqlite');
  const path=require('node:path');
  for(const size of [1000,10000]){
    const directory=await createSmokeDirectory('session-search-');
    await renderer('window.__veraTestRenderer=true;',async({evaluate:run})=>{
      const wait=code=>until(()=>run(code),code,15000);
      await wait('!!document.querySelector(".session-list[aria-busy=false]")');
      const db=new DatabaseSync(path.join(directory,'Vera','data','vera.db'));
      try{
        db.exec('BEGIN');
        const insert=db.prepare('INSERT INTO sessions(id,title,preview,created_at,updated_at,archived,pinned) VALUES(?,?,?,1,?,?,?)');
        for(let i=1;i<=size;i++)insert.run('history-'+i,i===1?'РЕДКОСТЬ 59023':i===2?'Archive only':'проект '+i,
          i===3?'Vera Настройка':'',Math.floor(i/2),i===2?1:0,i===4?1:0);
        db.exec('COMMIT');
      }finally{db.close()}
      await run('dispatchEvent(new Event("vera-sessions-revision"));true');
      await wait('document.querySelectorAll(".session-row").length===200');
      assert.equal(await run('document.querySelector(".session-list").textContent.includes("59023")'),false);
      await run('document.querySelector(".sidebar-search-button").click()');
      await wait('!!document.querySelector(".session-search input")');
      await run(`window.searchInput=q=>{
        const el=document.querySelector(".session-search input");
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value").set.call(el,q);
        el.dispatchEvent(new Event("input",{bubbles:true}));
      };window.searchNative=(query,archived=false,cursor)=>window.__TAURI_INTERNALS__.invoke("agent_session",{action:{type:"list",query,archived,cursor}});true`);
      await run('searchInput("редкость");true');
      await wait('document.querySelector(".session-list").textContent.includes("59023")');
      assert.equal(await run('searchNative("archive",true).then(x=>x.sessions[0].id)'),'history-2');
      assert.equal(await run('searchNative("НАСТРОЙКА").then(x=>x.sessions[0].id)'),'history-3');
      await run('searchInput("проект");true');
      await wait('!!document.querySelector(".session-next")');
      assert.equal(await run('document.querySelector(".session-row-title").textContent.trim()'),'проект 4');
      const first=await run('document.querySelector(".session-list").textContent');
      await run('document.querySelector(".session-next").click()');
      await wait('!!document.querySelector(".session-prev") && document.querySelectorAll(".session-row").length===200');
      assert.notEqual(await run('document.querySelector(".session-list").textContent'),first);
      const stats=await run(`(async()=>{
        const report={};
        const page=(await searchNative("проект")).next_cursor;
        for(const [name,q,cursor] of [["rare","59023"],["short","РЕ"],["missing","абвгд"],["common","проект"],["page","проект",page]]){
          const times=[];
          for(let i=0;i<101;i++){
            const start=performance.now();
            const r=await searchNative(q,false,cursor);
            if(i)times.push(performance.now()-start);
            if(r.sessions.length!==(name==="missing"?0:name==="page"||name==="common"?200:1))throw Error(name);
          }
          times.sort((a,b)=>a-b);
          report[name]=[times[49],times[94]];
        }
        return report;
      })()`);
      console.log("SESSION IPC",size,JSON.stringify(stats));
      await run(`window.measureSearch=(async()=>{
        const get=URLSearchParams.prototype.get;
        const json=Response.json;
        const measurements={delay:[],ipc:[],render:[],total:[]};
        let sent,received,expected;
        URLSearchParams.prototype.get=function(k){
          const value=get.call(this,k);
          if(k==="q"&&value===expected)sent=performance.now();
          return value;
        };
        Response.json=function(value,options){
          if(sent && value?.sessions?.[0]?.id==="history-1")received=performance.now();
          return json.call(this,value,options);
        };
        try {
          const list=document.querySelector(".session-list");
          for(let i=0;i<60;i++){
            expected=i%2?"59023":"РЕ";
            sent=received=0;
            const start=performance.now();
            searchInput(expected);
            await new Promise((resolve,reject)=>{
              const timer=setTimeout(()=>reject(Error("No search result")),3000);
              const observer=new MutationObserver(()=>{
                if(!received||!list.textContent.includes("59023"))return;
                observer.disconnect();clearTimeout(timer);resolve();
              });
              observer.observe(list,{childList:true,subtree:true,attributes:true});
            });
            const end=performance.now();
            measurements.delay.push(sent-start);
            measurements.ipc.push(received-sent);
            measurements.render.push(end-received);
            measurements.total.push(end-sent);
          }
          return Object.fromEntries(Object.entries(measurements).map(([k,a])=>{
            a.sort((x,y)=>x-y);return [k,[a[29],a[56]]];
          }));
        } finally {URLSearchParams.prototype.get=get;Response.json=json;}
      })().then(x=>window.searchStats=x,e=>window.searchStats=String(e));true`);
      await until(()=>run("!!window.searchStats"),"search timing",30000);
      const display=await run("window.searchStats");
      assert.equal(typeof display,"object",String(display));
      console.log("SESSION DOM",size,JSON.stringify(display));
    },{directory,args:['--rust-chat'],environment:root=>({VERA_RUST_CHAT_PROFILE:root,VERA_RUST_CHAT_URL:'http://127.0.0.1:1',VERA_RUST_CHAT_MODEL:'history-test'})});
  }
});
test('history window resets on return and preserves scroll on prepend', {timeout:30000},()=>renderer(`
    localStorage.setItem('vera_active_session_id','A');
    const sessions=['A','B'].map(id=>({id,title:id,created_at:1,updated_at:1,source:'chat'}));
    window.choose=id=>{
        localStorage.setItem('vera_active_session_id',id);
        dispatchEvent(new CustomEvent('vera-active-session-change',{detail:id}));
    };
    agent.session=({session_id,type,before_id})=>{
        if(type!=='messages')return {sessions,session:sessions.find(s=>s.id===session_id)};
        const more=session_id==='A'&&!before_id;
        const messages=Array.from({length:more?120:1},(_,i)=>{
            const id=more?i+2:1;
            return {id,session_id,role:'user',kind:'text',content:session_id+'-'+id+'!',created_at:1};
        });
        return {messages,has_more:more,next_before_id:more?2:1};
    };
    window.pane=()=>document.querySelector('.vera-workspace-messages');
`,async({evaluate:run})=>{
    async function wait(code){
        for(let i=0;i<200;i++){
            if(await run(code))return;
            await new Promise(r=>setTimeout(r,25));
        }
        assert.fail(code);
    }
    await wait('pane()?.textContent.includes("A-121!")');
    await wait('Math.abs(pane().scrollHeight-pane().scrollTop-pane().clientHeight)<4');
    await run('pane().scrollTo({top:0,behavior:"instant"});window.stats=()=>[pane().scrollHeight,pane().scrollTop,pane().clientHeight,pane().querySelectorAll(".vera-workspace-message-row").length];window.old=stats();window.offset=pane().scrollHeight-pane().scrollTop;[...pane().querySelectorAll("button")].find(b=>b.textContent.includes("ранние")).click()');
    await wait('pane().textContent.includes("A-1!")');
    await new Promise(r=>setTimeout(r,350));
    const delta=await run('pane().scrollHeight-pane().scrollTop-offset');
    assert.ok(Math.abs(delta)<3,JSON.stringify(await run("[old,stats()]")));
    await run('choose("B")');
    await wait('pane().textContent.includes("B-1!")');
    await run('choose("A")');
    await wait('pane().textContent.includes("A-121!")');
    assert.equal(await run('pane().textContent.includes("A-1!")'),false);
}));
