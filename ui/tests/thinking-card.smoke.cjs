const test = require('node:test');
const assert = require('node:assert/strict');
const { desktop, renderer, until } = require('./webview2.cjs');

const toggle = `document.querySelector('.reasoning-toggle')`;
const content = `document.querySelector('.reasoning-content')`;
const chevron = `document.querySelector('.reasoning-chevron')`;
const thoughtParts = ['  ', 'Собираю подходящие варианты.', ' ', 'План:', '\n\n', '1. Проверить.', '\n', '2. Уточнить.', '\n', '3. Ответить.', '\n  '];
const metadata = { thoughts: thoughtParts.join(''), processing_duration_ms: 30_000, tokens_per_second: 6.22 };
const thinkingHeading = '**Thinking Process:**\r\n\r\n';
const durationLabel = 'Обработка заняла 30 сек';
const emptyBackend = 'agent.status = null;';

test('processing line reveals its chevron on hover and opens with mouse and keyboard in WebView2', { timeout: 65000 }, () => renderer(emptyBackend, async (chat, _app, widget) => {
    const run = chat.evaluate;
    const send = payload => run(`window.testAgent.emit(${JSON.stringify(payload)}); true`);
    await until(() => run('!!window.testAgent.output'), 'Agent channel connected');
    await send({ type: 'agent_status', ready: true, mode: 'text_only' });
    await until(() => run(`Boolean(document.querySelector('.vera-workspace-composer-wrap'))`), 'chat ready');

    await send({ type: 'task_status', state: 'running' });
    for (const text of ['**Thin', 'king Pro', 'cess:**\r', '\n\r\n']) await send({ type: 'thought_chunk', text });
    for (const text of thoughtParts.slice(0, 2)) await send({ type: 'thought_chunk', text });
    await until(() => run(`${toggle}?.textContent === 'Думает…'`), 'thought stream is active');
    assert.equal(await run(`${toggle}.getAttribute('aria-expanded')`), 'false');
    assert.equal(await run(`${content}.hidden && !${content}.textContent`), true);
    assert.equal(await run(`${toggle}.getAttribute('aria-controls') === ${content}.id`), true);

    await chat.command('Emulation.setFocusEmulationEnabled', { enabled: true });
    assert.equal(await run(`${toggle}.focus(); document.activeElement === ${toggle}`), true);
    const press = async (key, code, virtualKey) => {
        const event = { key, code, windowsVirtualKeyCode: virtualKey };
        await chat.command('Input.dispatchKeyEvent', { type: 'keyDown', text: key === 'Enter' ? '\r' : key, ...event });
        await chat.command('Input.dispatchKeyEvent', { type: 'keyUp', ...event });
    };
    await press('Enter', 'Enter', 13);
    await until(() => run(`!${content}.hidden && ${content}.textContent.includes('Собираю')`), 'keyboard opens the disclosure');
    assert.equal(await run(`${toggle}.matches(':focus-visible')`), true);
    const darkText = await run(`getComputedStyle(${content}).color`);

    for (const text of thoughtParts.slice(2)) await send({ type: 'thought_chunk', text });
    await until(() => run(`${content}.textContent === ${JSON.stringify(metadata.thoughts)}`),
        'list and its trailing whitespace have arrived');
    const linePositions = await run(`['1. Проверить.', '2. Уточнить.', '3. Ответить.'].map(item => {
        const text = ${content}.firstChild;
        const start = text.data.indexOf(item);
        const range = document.createRange();
        range.setStart(text, start);
        range.setEnd(text, start + 2);
        return range.getBoundingClientRect().top;
    })`);
    assert.ok(linePositions[0] < linePositions[1] && linePositions[1] < linePositions[2]);

    const extraThoughts = '\n\n' + 'Уточняю детали ответа.\n'.repeat(35) + 'ДлиннаяСтрока'.repeat(40);
    await send({ type: 'thought_chunk', text: extraThoughts });
    await until(() => run(`${content}.textContent.endsWith('ДлиннаяСтрока')`), 'expanded text updates during streaming');
    assert.equal(await run(`Boolean(document.querySelector('.assistant-speed-meter'))`), false);
    const finalThoughts = metadata.thoughts + extraThoughts + '\nФинальный фрагмент.\n  ';
    const finalized = { ...metadata, thoughts: thinkingHeading + finalThoughts };
    await send({ type: 'chat', role: 'assistant', text: 'Готовый ответ.', metadata: finalized });
    await until(() => run(`${toggle}?.textContent === ${JSON.stringify(durationLabel)} && document.body.innerText.includes('Готовый ответ.')`), 'processing time replaces the live status');
    assert.equal(await run(`${toggle}.getAttribute('aria-expanded')`), 'true');
    assert.equal(await run(`${content}.textContent`), finalThoughts);
    assert.equal(await run(`document.querySelector('.assistant-speed-meter')?.textContent.trim()`), '6.2 ток/с');

    await widget.evaluate(`window.veraDesktop.send('theme-updated', 'daylight'); true`);
    await until(() => run(`document.documentElement.dataset.veraTheme === 'daylight'`), 'light theme applied');
    assert.notEqual(await run(`getComputedStyle(${content}).color`), darkText);

    await run(`${toggle}.focus(); true`);
    await press(' ', 'Space', 32);
    await until(() => run(`${content}.hidden && !${content}.textContent`), 'Space collapses the disclosure');
    assert.equal(await run(`document.body.innerText.includes('Готовый ответ.')`), true);

    await run(`${toggle}.blur(); true`);
    await chat.command('Input.dispatchMouseEvent', { type: 'mouseMoved', x: 2, y: 2 });
    await until(() => run(`getComputedStyle(${chevron}).opacity === '0'`), 'closed row hides its arrow at rest');
    const point = await run(`(() => {
        const button = ${toggle};
        button.scrollIntoView({ block: 'center', behavior: 'instant' });
        const rect = button.getBoundingClientRect();
        const x = rect.x + rect.width / 2, y = rect.y + rect.height / 2;
        return { x, y, hit: button.contains(document.elementFromPoint(x, y)) };
    })()`);
    assert.equal(point.hit, true, 'processing row is under the mouse point');
    const { x, y } = point;
    await chat.command('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y });
    await until(() => run(`getComputedStyle(${chevron}).opacity === '1'`), 'hover reveals the arrow');
    for (const type of ['mousePressed', 'mouseReleased']) {
        await chat.command('Input.dispatchMouseEvent', { type, button: 'left', clickCount: 1, x, y });
    }
    await until(() => run(`!${content}.hidden`), 'the whole processing row opens with a click');
    await chat.command('Emulation.setDeviceMetricsOverride', { width: 700, height: 640, deviceScaleFactor: 1, mobile: false });
    assert.equal(await run(`${content}.scrollHeight > ${content}.clientHeight && ${content}.scrollWidth <= ${content}.clientWidth + 1`), true);
    assert.equal(await run(`getComputedStyle(${content}).fontStyle`), 'normal');
}));

test('a restarted Vera renders reasoning from session history without replaying the stream', { timeout: 75000 }, async () => {
    const historyBackend = `
        const session = { id: 'history-check', title: 'Сохранённая история', source: 'chat', preview: '', updated_at: 1 };
        const empty = { ...session, id: 'other-session', title: 'Другой чат' };
        agent.session = action => {
            return action.type === 'messages' ? {
                messages: action.session_id === 'history-check' ? [
                    { id: 1, role: 'assistant', content: 'Ответ из истории.', metadata: ${JSON.stringify({ ...metadata, thoughts: 'Thinking Process:\n\n' + metadata.thoughts })} },
                    { id: 2, role: 'assistant', content: 'Старый ответ с размышлениями.', metadata: { thoughts: 'Сохранённый текст без времени.' } },
                    { id: 3, role: 'assistant', content: 'Ответ без размышлений.' },
                ] : [],
            } : { sessions: [empty, session], session };
        };
    `;
    const first = await desktop(historyBackend);
    try {
        const chat = await first.view('chat');
        await until(() => chat.evaluate(`Boolean(document.querySelector('.session-row-main'))`), 'session sidebar loaded');
        assert.equal(await chat.evaluate(`localStorage.getItem('vera_active_session_id')`), null);
        await chat.evaluate(`Array.from(document.querySelectorAll('.session-row-main')).find(el => el.textContent.includes('Сохранённая история')).click(); true`);
        await until(() => chat.evaluate(`localStorage.getItem('vera_active_session_id') === 'history-check' && Boolean(${toggle})`), 'selected session loaded and stored');
        await chat.evaluate(`window.veraDesktop.send('quit-app'); true`);
        await until(() => first.child.exitCode === 0, 'first desktop process exited');
    } finally {
        await first.stop();
    }

    const restarted = await desktop(historyBackend, { directory: first.directory });
    try {
        const chat = await restarted.view('chat');
        await until(() => chat.evaluate(`Boolean(document.querySelector('.session-row-main'))`), 'session sidebar loaded after restart');
        await until(() => chat.evaluate(`${toggle}?.textContent === ${JSON.stringify(durationLabel)}`), 'saved processing time is rendered');
        assert.equal(await chat.evaluate(`localStorage.getItem('vera_active_session_id')`), 'history-check');
        assert.deepEqual(await chat.evaluate(`Array.from(document.querySelectorAll('.reasoning-toggle'), el => el.textContent)`), [durationLabel, 'Ход мысли']);
        assert.equal(await chat.evaluate(`${content}.hidden`), true);
        await chat.evaluate(`${toggle}.click(); true`);
        assert.equal(await chat.evaluate(`${content}.textContent`), metadata.thoughts);
        assert.equal(await chat.evaluate(`document.body.innerText.includes('Ответ из истории.')`), true);
    } finally {
        await restarted.stop();
    }
});
