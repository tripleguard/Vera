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
