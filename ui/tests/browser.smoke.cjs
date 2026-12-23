const test = require('node:test');
const assert = require('node:assert/strict');
const http = require('node:http');
const { once } = require('node:events');
const { existsSync } = require('node:fs');
const path = require('node:path');
const { renderer, until } = require('./webview2.cjs');

const backend = `
    window.__browserTest = { sent: agent.actions };
    const sessions = ['A', 'B'].map(id => ({ id, title: 'Сессия ' + id, source: 'chat', created_at: 1, updated_at: 1 }));
    agent.session = action => ({
        session: sessions.find(item => action.session_id === item.id), sessions, messages: [], has_more: false,
    });
    window.__browserTest.select = id => {
        localStorage.setItem('vera_active_session_id', id);
        window.dispatchEvent(new CustomEvent('vera-active-session-change', { detail:id }));
    };
`;

test('native browser is lazy, shares its page with the agent and isolates chat sessions', { timeout: 85000 }, async context => {
    const hits = [];
    let releaseScript;
    const server = http.createServer((request, response) => {
        hits.push(request.url);
        response.setHeader('content-type', 'text/html; charset=utf-8');
        if (request.url === '/slow') {
            response.end('<title>Slow fixture</title><script src="/blocked.js"></script><main><h1>Script loaded</h1></main>');
        } else if (request.url === '/blocked.js') {
            response.setHeader('content-type', 'text/javascript');
            releaseScript = () => response.end('');
        } else if (request.url === '/second') {
            response.end('<title>Second page</title><main><h1>Native navigation complete</h1></main>');
        } else if (request.url.startsWith('/results?')) {
            response.end('<title>Search result</title><main><h1>Search result from WebView2</h1></main>');
        } else {
            response.end(`<title>Browser fixture</title><main><h1>Fixture heading</h1>
                <p id="status">Checking isolation</p><p id="width"></p><a href="/second">Next page</a>
                <details><summary>More details</summary><p>Expanded text</p></details>
                <form method="get" action="/results"><input type="search" name="q" placeholder="Find item"></form>
                <form method="post" action="/results"><input type="search" name="q" placeholder="Post item"></form>
                <script>document.getElementById('status').textContent = window.veraDesktop ? 'Privileged bridge present' : 'Browser page isolated';
                const measure = () => document.getElementById('width').textContent = 'Viewport ' + innerWidth;
                addEventListener('resize', measure); measure();</script></main>`);
        }
    }).listen(0, '127.0.0.1');
    await once(server, 'listening');
    const { port } = server.address();
    const url = `http://127.0.0.1:${port}/`;
    try {
        await renderer(backend, async (chat, app) => {
            const run = chat.evaluate;
            const check = (expression, message) => until(() => run(expression), message);
            let sequence = 0;
            async function browser(args, session = 'A', offset = 12000) {
                const request_id = `fixture-${++sequence}`;
                await run(`window.testAgent.emit({
                    type:'browser_request',request_id:${JSON.stringify(request_id)}, session_id:${JSON.stringify(session)},
                    task_id:'fixture-task', deadline:Date.now()+${offset}, args:${JSON.stringify(args)}
                }); true`);
                return check(`window.__browserTest.sent.find(item => item.type === 'browser_reply' && item.request_id === '${request_id}')?.reply`, `Browser reply ${request_id}`);
            }
            await check(`window.testAgent.output && Boolean(document.querySelector('.vera-workspace-composer-input'))`, 'Chat attaches the browser without creating it');
            assert.equal(existsSync(path.join(app.directory, 'profile', 'BrowserWebView2')), false);
            await run(`window.__browserTest.select('A'); true`);
            await check(`document.querySelector('.vera-workspace-composer-input')?.disabled === false`, 'Session ready');
            const started = performance.now();
            const opened = await browser({ action: 'open', url });
            assert.equal(opened.code, 'ok', JSON.stringify(opened));
            assert.match(opened.text, /Fixture heading/);
            assert.match(opened.text, /Browser page isolated/);
            context.diagnostic(`Cold open and first snapshot on the local fixture: ${Math.round(performance.now() - started)} ms`);
            assert.ok(existsSync(path.join(app.directory, 'profile', 'BrowserWebView2')));
            const split = await run(`(() => {
                const panel = document.querySelector('.workspace-panel');
                const handle = panel.querySelector('[role="separator"]').getBoundingClientRect();
                return { x: handle.x + 3, y: handle.y + 30, width: panel.getBoundingClientRect().width };
            })()`);
            await chat.command('Input.dispatchMouseEvent', { type: 'mousePressed', x: split.x, y: split.y, button: 'left', clickCount: 1 });
            await chat.command('Input.dispatchMouseEvent', { type: 'mouseMoved', x: split.x - 50, y: split.y, button: 'left', buttons: 1 });
            await chat.command('Input.dispatchMouseEvent', { type: 'mouseReleased', x: split.x - 50, y: split.y, button: 'left', clickCount: 1 });
            await check(`document.querySelector('.workspace-panel').getBoundingClientRect().width >= ${split.width + 40}`, 'Workspace separator widens the browser');
            assert.ok(await run(`Number(localStorage.getItem('vera_workspace_panel_width')) > ${split.width}`));
            const firstWidth = Number(opened.text.match(/Viewport (\d+)/)[1]);
            const resized = await until(async () => {
                const reply = await browser({ action: 'observe', tab_id: opened.tabId });
                const width = Number(reply.text?.match(/Viewport (\d+)/)?.[1]);
                return width >= firstWidth + 40 && reply;
            }, 'Native page receives the resized viewport');
            const link = resized.text.match(/(r\w+) link: Next page/)[1];
            const clicked = await browser({ action: 'click', tab_id: opened.tabId, element: link });
            assert.equal(clicked.code, 'ok', JSON.stringify(clicked));
            assert.match(clicked.text, /Native navigation complete/);
            assert.ok(hits.includes('/second'));
            const stale = await browser({ action: 'click', tab_id: opened.tabId, element: link });
            assert.equal(stale.code, 'stale_element');

            await check(`document.querySelector('.browser-address-bar input')?.value.endsWith('/second')`, 'Address bar tracks native navigation');
            await run(`document.querySelector('.browser-address-bar button[title="Назад"]').click(); true`);
            await check(`document.querySelector('.browser-address-bar input')?.value === ${JSON.stringify(url)}`, 'Native back reaches the initial page');
            const refused = await browser({ action: 'open', url: 'http://127.0.0.1:8000/' });
            assert.equal(refused.code, 'error');
            assert.match(refused.error, /общедоступные адреса/);
            assert.equal((await browser({ action: 'open', url }, 'A', -1)).code, 'expired');

            await run(`window.__browserTest.select('B'); true`);
            await check(`document.querySelector('.browser-address-bar input')?.value === ''`, 'Other chat has no access to the first tab');
            assert.equal((await browser({ action: 'observe', tab_id: opened.tabId })).code, 'unavailable');
            assert.equal((await browser({ action: 'observe', tab_id: opened.tabId }, 'B')).code, 'unavailable');
            assert.equal((await browser({ action: 'observe' }, 'B')).code, 'no_tab');
            await run(`window.__browserTest.select('A'); true`);
            await check(`document.querySelector('.browser-address-bar input')?.value === ${JSON.stringify(url)}`, 'Original chat recovers its tab');
            await run(`document.querySelector('button[title="Настройки"]').click(); true`);
            await check(`Boolean(document.querySelector('.settings-close-button'))`, 'Settings opened');
            assert.equal((await browser({ action: 'observe', tab_id: opened.tabId })).code, 'unavailable');
            await run(`document.querySelector('.settings-close-button').click(); true`);
            await check(`document.querySelector('.browser-address-bar input')?.value === ${JSON.stringify(url)}`, 'Tab survives hiding');

            const observed = await browser({ action: 'observe', tab_id: opened.tabId });
            assert.equal(observed.code, 'ok', JSON.stringify(observed));
            const post = observed.text.match(/(r\w+) search: Post item/)[1];
            const postResult = await browser({ action: 'fill', tab_id: opened.tabId, element: post, text: 'local', submit: true });
            assert.equal(postResult.code, 'needs_user');
            const search = observed.text.match(/(r\w+) search: Find item/)[1];
            assert.equal((await browser({ action: 'click', tab_id: opened.tabId, element: search })).code, 'use_fill');
            const filled = await browser({ action: 'fill', tab_id: opened.tabId, element: search, text: 'local view', submit: true });
            assert.match(filled.text, /Search result from WebView2/);
            assert.ok(hits.includes('/results?q=local+view'));

            const count = hits.length;
            const request_id = `fixture-${++sequence}`;
            await run(`window.testAgent.emit({type:'browser_request',
                request_id:${JSON.stringify(request_id)}, session_id:'A', task_id:'fixture-task', deadline:Date.now()+12000,
                args:{action:'open',url:${JSON.stringify(url)}}});
                window.testAgent.emit({type:'browser_cancel',request_id:${JSON.stringify(request_id)}}); true`);
            const cancelled = await check(`window.__browserTest.sent.find(item => item.type === 'browser_reply' && item.request_id === '${request_id}')?.reply`, 'Cancelled operation returns');
            assert.equal(cancelled.code, 'expired');
            assert.equal(hits.length, count);

            await run(`window.dispatchEvent(new CustomEvent('vera-session-deleted', {detail:'A'})); true`);
            await check(`document.querySelectorAll('.browser-tab').length === 0`, 'Deleting a chat releases its browser tabs');

            await run(`(() => {
                const input = document.querySelector('.browser-address-bar input');
                Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, ${JSON.stringify(url + 'second')});
                input.dispatchEvent(new Event('input',{bubbles:true}));
                return true;
            })()`);
            await run(`document.querySelector('.browser-address-bar').dispatchEvent(new Event('submit',{bubbles:true,cancelable:true})); true`);
            await check(`Boolean(document.querySelector('.browser-tab button[title="Second page"]'))`, 'Address form opens a native tab');
            const opening = performance.now();
            assert.equal((await browser({ action: 'open', url: url + 'slow', snapshot: false })).code, 'navigated');
            context.diagnostic(`Warm navigation acknowledgement before a blocking script finished: ${Math.round(performance.now() - opening)} ms`);
            await until(() => releaseScript, 'The fixture script was requested');
            releaseScript();
        }, { environment: () => ({ VERA_BROWSER_FIXTURE_PORT: String(port) }) });
    } finally {
        server.closeAllConnections();
        await new Promise(resolve => server.close(resolve));
    }
});
