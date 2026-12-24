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
  await until(`document.querySelectorAll('.vera-workspace-log-entry').length >= 5`);
  const entries = await evaluate(`Array.from(document.querySelectorAll('.vera-workspace-log-entry')).map(e => ({ text: e.textContent, classes: e.className }))`);
  for (const [name, , , label, level] of cases) {
    const entry = entries.find(e => e.text.includes(name + ': ' + label));
    assert.ok(entry, `${name}: correct label`);
    assert.ok(entry.classes.split(' ').includes(level), `${name}: correct severity`);
  }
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
    assert.match(selected, /"command": "ls relative"/);
    assert.match(selected, /bash: ошибка/);
    assert.match(selected, /Проверь каталог\.\s+Следующая строка\./);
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
    assert.match(await evaluate('window.getSelection().toString()'), /Следующая строка\./);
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
