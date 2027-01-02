const test = require('node:test');
const assert = require('node:assert/strict');
const { renderer } = require('./webview2.cjs');

test('tool results in the desktop chat', { timeout: 75000 }, () => renderer(`
    agent.status = null;
  `, async ({ evaluate }) => {
  async function until(code) {
    for (let n = 0; n < 300; n++) {
      if (await evaluate(code)) return;
      await new Promise(resolve => setTimeout(resolve, 20));
    }
    throw new Error(`Renderer condition failed: ${code}`);
  }
  await until('!!window.testAgent.output');
  await evaluate('window.testAgent.emit({type:"agent_status",ready:true,mode:"text_only"})');
  await until(`Boolean(document.querySelector('.vera-workspace-composer-wrap'))`);
  await evaluate(`document.querySelector('.vera-workspace-log-toggle').click()`);
  await until(`Boolean(document.querySelector('.vera-workspace-log-empty, .vera-workspace-log-entry'))`);
  await evaluate(`window.testAgent.emit({type:'tool_call',name:'memory_save',args:{items:[{value:'PRIVATE_STATION'}],fields:'PRIVATE_FIELD'}});
    window.testAgent.emit({type:'tool_result',name:'memory_save',outcome:'ok',result:'PRIVATE_RESULT'});true`);
  const cases = [
    ['legacy', 'ok', null, 'готово', 'success'],
    ['partial', 'error', 'partial', 'выполнено частично', 'info'],
    ['clarify', 'error', 'needs_input', 'нужно уточнение', 'info'],
    ['cancelled', 'error', 'cancelled', 'отменено', 'info'],
    ['failed', 'error', 'error', 'ошибка', 'error'],
  ];
  for (const [name, status, outcome] of cases) {
    const event = { type: 'tool_result', name, status, result: 'Текст для пользователя', ...(outcome ? { outcome } : {}) };
    await evaluate(`window.testAgent.emit(${JSON.stringify(event)})`);
  }
  await until(`document.querySelectorAll('.vera-workspace-log-entry').length >= 7`);
  const entries = await evaluate(`Array.from(document.querySelectorAll('.vera-workspace-log-entry')).map(e => ({ text: e.textContent, classes: e.className }))`);
  assert.doesNotMatch(JSON.stringify(entries), /PRIVATE_STATION|PRIVATE_FIELD|PRIVATE_RESULT/);
  for (const [name, , , label, level] of cases) {
    const entry = entries.find(e => e.text.includes(name + ': ' + label));
    assert.ok(entry, `${name}: correct label`);
    assert.ok(entry.classes.split(' ').includes(level), `${name}: correct severity`);
  }
}));

// The command goes through the actual submit form and native channel. Delay and failures are deterministic.
for (const locale of ['ru', 'en']) test('Inline tool activity follows the submitted turn: ' + locale, {timeout: 75000}, () => renderer(`
    localStorage.setItem('vera.interface.language', '${locale}');
    agent.profile.language = () => '${locale}';
    const session={id:'tools-fixture',title:'Fixture',source:'chat',created_at:1,updated_at:1};
    const other={...session,id:'elsewhere',title:'Other'}; window.qaToolHistory=[];
    let created=false; agent.session=a=>{if(a.type==='create')created=true;
        return {session:a.session_id===other.id?other:session,sessions:created?[session,other]:[],
            messages:a.type==='messages'&&a.session_id===session.id?window.qaToolHistory:[],has_more:false}};
    window.qaSelectToolSession=id=>{localStorage.setItem('vera_active_session_id',id);
        window.dispatchEvent(new CustomEvent('vera-active-session-change',{detail:id}));};
`, async chat => {
    const run=chat.evaluate;
    const wait=(probe,label)=>require('./webview2.cjs').until(()=>run(probe),label,12000);
    const q=JSON.stringify, sel='.vera-tool-step', group='.vera-tool-group', ru=locale==='ru';
    const expandAll=()=>run(`for(const g of document.querySelectorAll('${group}')) g.open=true;true`);
    const submit=async text=>{
        await wait('!!document.querySelector(".vera-workspace-composer-input:enabled")','composer ready');
        await run(`(()=>{const e=document.querySelector('.vera-workspace-composer-input');
            Object.getOwnPropertyDescriptor(Object.getPrototypeOf(e),'value').set.call(e,${q(text)});
            e.dispatchEvent(new Event('input',{bubbles:true}));})()`);
        await wait(`document.querySelector('.vera-workspace-composer-input').value===${q(text)}`,'draft ready');
        await run("document.querySelector('.vera-workspace-composer-input').form.requestSubmit()");
        await wait(`window.testAgent.actions.some(a=>a.type==='submit' && a.text===${q(text)})`,'submitted');
        return run(`window.testAgent.actions.find(a=>a.type==='submit'&&a.text===${q(text)}).task_id`);
    };
    const emit=(task,data)=>run(`window.testAgent.emit(${q({...data,task_id:task,session_id:'tools-fixture'})});true`);
    const id=await submit('что вообще написано в этом файле?');
    await wait("!!document.querySelector('[data-turn-status]')", 'early status without tool events or model tokens');
    await emit(id,{type:'task_status',state:'queued'});
    await wait(`document.querySelector('[data-turn-status]')?.textContent===${q(ru?'В очереди':'Queued')}`,'queued');
    await emit(id,{type:'task_status',state:'running'});
    await emit(id,{type:'chat',role:'user',text:'что вообще написано в этом файле?',message_id:1});
    const command='Get-Content -LiteralPath "AGENTS.md" -TotalCount 50';
    await emit(id,{type:'thought_chunk',text:'fixture observation'});
    await emit(id,{type:'tool_call',name:'shell',args:{command},step:1});
    await wait(`document.querySelector('${group} > summary')?.textContent.includes(${q(ru?'1 команда':'1 command')})`,'one compact summary');
    assert.equal(await run(`document.querySelector('${group}').open`),false);
    assert.equal(await run(`document.querySelectorAll('${sel}').length`),0);
    await run(`document.querySelector('${group} > summary').focus()`);
    for(const type of ['keyDown','keyUp']) await chat.command('Input.dispatchKeyEvent',{type,key:'Enter',code:'Enter',windowsVirtualKeyCode:13,...(type==='keyDown'?{text:'\r',unmodifiedText:'\r'}:{})});
    await wait(`document.querySelector('${group}').open`, 'native Enter expands summary');
    await wait(`document.querySelector('.vera-tool-thought')?.textContent===${q(ru?'Мысль':'Thought')}`, 'actual thought marker in timeline');
    await wait(`document.querySelector('${sel}')?.dataset.outcome==='running'`, 'running before result');
    assert.equal(await run(`document.querySelectorAll('${sel} pre').length`),0);
    const point=await require('./webview2.cjs').clickPoint(chat,sel+' summary');
    for (const type of ['mousePressed','mouseReleased']) {
        await chat.command('Input.dispatchMouseEvent',{type,button:'left',clickCount:1,...point});
    }
    await wait(`document.querySelector('${sel} pre')?.textContent===${q(command)}`,'verbatim command');
    const sourceOutput='<sample>\n  padded line\nСостояние вкладки подтверждено.'; // Literal command output, not a built-in status.
    await emit(id,{type:'tool_result',name:'shell',step:1,outcome:'ok',result:'exit=0\n'+sourceOutput, output_truncated:true});
    await wait(`document.querySelector('${sel}')?.textContent.includes('  padded line')`,'expanded card updates');
    assert.equal(await run(`document.querySelector('${sel} sample')`),null);
    assert.equal(await run(`document.querySelector('${sel} .is-output pre').textContent`),sourceOutput);
    assert.doesNotMatch(await run(`document.querySelector('${sel}').textContent`),/exit=0|fields|\\"command\\"/);
    await run(`Object.defineProperty(navigator,'clipboard',{configurable:true,value:{writeText:async t=>window.qaToolCopied=t}});document.querySelector('${sel} .is-input button').click()`);
    assert.equal(await run('window.qaToolCopied'),command);
    assert.ok(await run(`document.querySelector('${sel}').textContent.includes(${q(ru?'часть вывода':'part of the output')})`));
    await emit(id,{type:'tool_call',name:'shell',step:2,args:{command:'Get-Content missing.txt'}});
    await emit(id,{type:'tool_result',name:'shell',step:2,outcome:'error',error_code:'file_missing',result:'exit=1\nNo such file'});
    await emit(id,{type:'tool_call',name:'browser',args:{fields:4},chat_args:{action:'scroll',direction:'down',url:'PRIVATE_MUST_NOT_LEAK'}});
    const browserStatus=ru?'Состояние вкладки подтверждено.':'Tab state verified.';
    await emit(id,{type:'tool_result',name:'browser',outcome:'ok',result:browserStatus});
    await emit(id,{type:'tool_call',name:'browser',args:{fields:2},chat_args:{action:'back'}});
    await emit(id,{type:'tool_result',name:'browser',outcome:'ok',result:'Previous page.'});
    await wait(`document.querySelector('${sel}[data-action="back"]')?.dataset.outcome==='ok'`,'separate browser actions in same group');
    assert.match(await run(`document.querySelector('${sel}[data-action="scroll"]').textContent`),ru?/Прокрутить вниз/:/Scroll down/);
    await run(`document.querySelector('${sel}[data-action="scroll"] summary').click()`);
    await wait(`document.querySelector('${sel}[data-action="scroll"] .is-output pre')?.textContent === ${q(browserStatus)}`, 'localized browser result in expanded card');
    assert.doesNotMatch(await run(`document.querySelector('${group}').textContent`),/PRIVATE_MUST_NOT_LEAK|\{"fields"/);
    await emit(id,{type:'chat_chunk',text:'A partial answer'});
    await emit(id,{type:'chat',role:'assistant',message_id:2,text:'Final answer.'});
    await emit(id,{type:'task_status',state:'completed'});
    await wait(`document.querySelectorAll('${sel}').length===4 && !document.querySelector('[data-turn-status]')`, 'completed; cards remain');
    await run(`document.querySelectorAll('${sel} summary')[1].click()`);
    await wait(`document.querySelectorAll('${sel}')[1].textContent.includes('file_missing')`,'open error after final');
    assert.match(await run(`document.querySelectorAll('${sel} summary')[1].textContent`),ru?/Код выхода 1/:/Exit code 1/);
    assert.equal(await run(`document.querySelectorAll('${group}').length`),1);
    if(ru && process.env.VERA_TOOL_TIMELINE_SCREENSHOT){
        // Only this synthetic fixture's timeline, never desktop/account content.
        const capture=async (file,folded)=>{
            const clip=await run(`(async()=>{const e=document.querySelector('${group}');
                if(${folded})e.open=false;e.scrollIntoView({block:'center',behavior:'instant'});
                await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
                const r=e.getBoundingClientRect(),x=Math.max(0,Math.floor(r.x)-12),y=Math.max(0,Math.floor(r.y)-10);
                return {x,y,width:Math.min(innerWidth-x,Math.ceil(r.width)+24),height:Math.min(innerHeight-y,Math.ceil(r.height)+20),scale:1}})()`);
            const png=await chat.command('Page.captureScreenshot',{format:'png',clip,captureBeyondViewport:false});
            await require('node:fs/promises').writeFile(file,Buffer.from(png.data,'base64'));
        };
        await capture(process.env.VERA_TOOL_TIMELINE_SCREENSHOT,false);
        await capture(process.env.VERA_TOOL_TIMELINE_SCREENSHOT.replace(/\.png$/i,'-collapsed.png'),true);
    }
    const id2=await submit('Проверь другой файл');
    await emit(id2,{type:'task_status',state:'running'});
    await emit(id2,{type:'tool_call',name:'sample',args:{script:'first();\nsecond();'}});
    await run(`window.qaToolHistory=${q([id,id2].map((task,i)=>({id:i?3:1,session_id:'tools-fixture', role:'user',
        content:i?'Проверь другой файл':'что вообще написано в этом файле?',kind:'text',created_at:i+1,metadata:{task_id:task}})))};window.qaSelectToolSession('elsewhere')`);
    await wait(`!document.querySelector('${sel}') && !document.querySelector('.vera-workspace-composer-input').disabled`,'other session hides previous tools');
    await emit(id2,{type:'task_status',state:'cancelled'});
    await run("window.qaSelectToolSession('tools-fixture')");
    await wait(`document.querySelectorAll('${group}').length===2`,'two separate turn groups');
    await expandAll();
    await wait(`document.querySelectorAll('${sel}')[4]?.dataset.outcome==='cancelled'`,'cancelled while tool was pending');
    assert.deepEqual(await run(`Array.from(document.querySelectorAll('${sel}'),s=>s.dataset.outcome)`), ['ok','error','ok','ok','cancelled']);
    await run("document.querySelector('.vera-workspace-log-toggle').click()");
    await wait("!!document.querySelector('.vera-workspace-log-actions button:last-child')",'log clear available');
    await run("document.querySelector('.vera-workspace-log-actions button:last-child').click()");
    await wait(`!document.querySelector('${sel}')`,'clearing volatile log also clears its in-chat details');
}));

// Exercise user input in the actual desktop WebView2, not just a programmatic DOM Range.
// The clipboard boundary is stubbed so running this test never reads or replaces a user's clipboard.
test('logs support mouse selection, scoped shortcuts and copying all entries', { timeout: 75000 }, () =>
  renderer(`
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: {
      writeText: async text => {
        if (window.denyTestCopy) throw new DOMException('Denied', 'NotAllowedError');
        window.testLogCopy = text;
      }
    }});
  `, async ({ evaluate, command }) => {
    const wait = async (probe, label) => {
      for (let i = 0; i < 250; i++) {
        if (await evaluate(probe)) return;
        await new Promise(resolve => setTimeout(resolve, 25));
      }
      throw new Error(label);
    };
    const list = '.vera-workspace-log-list';
    const copy = '.vera-workspace-log-actions [aria-label="Скопировать все логи"]';
    const clear = '.vera-workspace-log-actions button:last-child';
    const click = selector => evaluate(`document.querySelector(${JSON.stringify(selector)}).click()`);
    const key = async (letter, code) => {
      for (const type of ['keyDown', 'keyUp']) {
        await command('Input.dispatchKeyEvent', {
          type, key: letter, code: 'Key' + letter.toUpperCase(), modifiers: 2, windowsVirtualKeyCode: code,
        });
      }
    };

    await wait('Boolean(window.testAgent.output && document.querySelector(".vera-workspace-log-toggle"))', 'chat ready');
    await click('.vera-workspace-log-toggle');
    await wait(`document.querySelector("${list}")?.clientHeight > 130`, 'log panel expanded');
    // The entrance animates both the panel and its pointer coordinates. Wait for the
    // actual final height/transform before resolving glyph coordinates for a drag.
    await wait(`(() => {const e=document.querySelector('.vera-workspace-log-panel'); return e &&
      Math.abs(e.getBoundingClientRect().height-210) < .05 && getComputedStyle(e).transform === 'none'})()`,
      'panel stopped moving');
    await click(clear);
    await wait(`document.querySelector('${copy}').disabled`, 'empty logs do not offer a copy');
    await evaluate(`window.testAgent.emit({type:'tool_call',name:'bash',args:{command:'ls relative'}})`);
    await evaluate(`window.testAgent.emit({type:'tool_result',name:'bash',status:'error',result:'Проверь каталог.\\nСледующая строка.'})`);
    await wait(`document.querySelectorAll('.vera-workspace-log-entry').length === 2`, 'both entries rendered');

    const expected = await evaluate(`Array.from(document.querySelectorAll('.vera-workspace-log-entry'), row =>
      row.querySelector('time').textContent + ' ' + row.querySelector('.vera-workspace-log-message').textContent
      + '\\n' + row.querySelector('pre').textContent).join('\\n')`);
    const [start, end] = await evaluate(`(() => {
      const first = document.querySelector('.vera-workspace-log-message').firstChild;
      const last = document.querySelector('.vera-workspace-log-entry.error pre').firstChild;
      return [[first, 0, 'left'], [last, last.length - 1, 'right']].map(([n, i, edge]) => {
        const r = document.createRange();
        r.setStart(n, i); r.setEnd(n, i + 1);
        const b = r.getBoundingClientRect();
        return {x: b[edge] + (edge === 'left' ? .2 : -.2), y: (b.top+b.bottom)/2};
      });
    })()`);
    await command('Input.dispatchMouseEvent', {type:'mousePressed', button:'left', buttons:1, clickCount:1, ...start});
    for (let i = 1; i <= 8; i++) {
      await command('Input.dispatchMouseEvent', {type:'mouseMoved', button:'left', buttons:1,
        x: start.x + (end.x-start.x)*i/8, y: start.y + (end.y-start.y)*i/8});
    }
    await command('Input.dispatchMouseEvent', {type:'mouseReleased', button:'left', clickCount:1, ...end});
    const selected = await evaluate('window.getSelection().toString()');
    assert.match(selected, /Запуск инструмента: bash/);
    assert.doesNotMatch(selected, /ls relative/);
    assert.match(selected, /fields/);
    assert.match(selected, /bash: ошибка/);
    assert.doesNotMatch(selected, /Проверь каталог|Следующая строка/);
    assert.match(selected, /output_chars/);
    assert.equal(await evaluate(`document.queryCommandEnabled('copy')`), true);
    // Let the real shortcut reach the focused log panel, intercept immediately before the OS writes.
    await evaluate(`window.addEventListener('keydown', function handle(e) {
      if (!e.ctrlKey || e.code !== 'KeyC') return;
      window.testLogShortcut = {blocked: e.defaultPrevented, text: window.getSelection().toString()};
      e.preventDefault(); window.removeEventListener('keydown', handle);
    })`);
    await key('c', 67);
    assert.deepEqual(await evaluate('window.testLogShortcut'), {blocked:false, text:selected});
    await key('a', 65);
    assert.equal(await evaluate(`document.querySelector('${list}').contains(window.getSelection().getRangeAt(0).commonAncestorContainer)`), true);
    assert.match(await evaluate('window.getSelection().toString()'), /^\d\d:\d\d:\d\d/);
    await click(copy);
    await wait(`document.querySelector('.vera-workspace-log-actions [role=status]').textContent === 'Скопировано'`, 'copy acknowledged');
    assert.equal(await evaluate('window.testLogCopy'), expected);
    await evaluate('window.denyTestCopy=true; window.getSelection().removeAllRanges()');
    await click(copy);
    await wait(`document.querySelector('.vera-workspace-log-actions [role=status]').textContent.includes('Ctrl+C')`, 'fallback invites native copy');
    assert.match(await evaluate('window.getSelection().toString()'), /output_chars/);
    await click(clear);
    await wait(`Boolean(document.querySelector('.vera-workspace-log-empty')) && document.querySelector('${copy}').disabled`, 'clear still works');

    // Looking at older rows must not jump to the bottom when a new event arrives.
    await evaluate(`for (let i=0; i<35; i++) window.testAgent.emit({type:'tool_result',name:'test'+i,status:'ok',result:'Строка'})`);
    await wait(`document.querySelectorAll('.vera-workspace-log-entry').length === 35`, 'scrollable log ready');
    await evaluate(`document.querySelector('${list}').scrollTop=5;
      new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))`);
    const oldTop = await evaluate(`document.querySelector('${list}').scrollTop`);
    await evaluate(`window.testAgent.emit({type:'tool_result',name:'extra',status:'ok',result:'Новая запись'})`);
    await wait(`document.querySelectorAll('.vera-workspace-log-entry').length === 36`, 'live entry appended');
    assert.equal(await evaluate(`document.querySelector('${list}').scrollTop`), oldTop);
    await evaluate(`const log=document.querySelector('${list}'); log.scrollTop=log.scrollHeight;
      new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))`);
    await evaluate(`window.testAgent.emit({type:'tool_result',name:'again',status:'ok',result:'Ещё запись'})`);
    await wait(`document.querySelectorAll('.vera-workspace-log-entry').length === 37`, 'live tail updated');
    assert.equal(await evaluate(`(() => {const e=document.querySelector('${list}'); return e.scrollHeight-e.clientHeight-e.scrollTop < 3})()`), true);
  })
);
