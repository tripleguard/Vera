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
