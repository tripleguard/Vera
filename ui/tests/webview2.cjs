const { spawn } = require('node:child_process');
const { once } = require('node:events');
const fs = require('node:fs/promises');
const net = require('node:net');
const path = require('node:path');
const { setTimeout: delay } = require('node:timers/promises');

async function until(check, message, timeout = 15000) {
    const deadline = performance.now() + timeout;
    do {
        const result = await check();
        if (result) return result;
        await delay(40);
    } while (performance.now() < deadline);
    throw new Error(message);
}

async function freePort() {
    const server = net.createServer().listen(0, '127.0.0.1');
    await once(server, 'listening');
    const { port } = server.address();
    await new Promise((resolve, reject) => server.close(error => error ? reject(error) : resolve()));
    return port;
}

async function connect(url) {
    const socket = new WebSocket(url);
    socket.addEventListener('error', event => { console.error('WebView2 CDP socket error', event.message || ''); });
    await once(socket, 'open', { signal: AbortSignal.timeout(5000) });
    const pending = new Map();
    let sequence = 0;
    socket.addEventListener('message', ({ data }) => {
        const message = JSON.parse(data);
        const request = pending.get(message.id);
        if (!request) return;
        pending.delete(message.id);
        clearTimeout(request.timer);
        if (message.error) request.reject(new Error(message.error.message));
        else request.resolve(message.result);
    });
    const command = (method, params = {}) => new Promise((resolve, reject) => {
        const id = ++sequence;
        const timer = setTimeout(() => { pending.delete(id); reject(new Error(`CDP timed out: ${method}`)); }, 8000);
        pending.set(id, { resolve, reject, timer });
        socket.send(JSON.stringify({ id, method, params }));
    });
    const evaluate = async expression => {
        const response = await command('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true, userGesture: true });
        if (response.exceptionDetails) throw new Error(response.exceptionDetails.exception?.description || response.exceptionDetails.text);
        return response.result.value;
    };
    return { command, evaluate, close: () => socket.close() };
}

async function createSmokeDirectory(prefix = 'vera-webview2-') {
    const root = process.env.VERA_SMOKE_ROOT || path.resolve(__dirname, '../../build');
    await fs.mkdir(root, { recursive: true });
    return fs.mkdtemp(path.join(root, prefix));
}

function smokeBinary() {
    return process.env.VERA_SMOKE_BINARY || path.resolve(__dirname, '../src-tauri/target/smoke/vera.exe');
}

async function desktop(script, options = {}) {
    const directory = options.directory ?? await createSmokeDirectory();
    const fixture = options.args?.includes('--rust-chat') ? '' : await fs.readFile(path.join(__dirname, 'agent-fixture.js'), 'utf8');
    await fs.writeFile(path.join(directory, 'renderer.js'), `(() => {${fixture}\n${script}})()`);
    if (options.seed) await options.seed(directory);
    const port = await freePort();
    const exe = options.executable || smokeBinary();
    const started = performance.now();
    const child = spawn(exe, options.args || [], { windowsHide: true, env: {
        ...process.env, VERA_SMOKE_DIR: directory, TEMP: directory, TMP: directory,
        VERA_SMOKE_CDP_PORT: String(port),
        WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port} --disable-background-networking`,
        ...options.environment?.(directory),
    }, stdio: ['ignore', 'pipe', 'pipe'] });
    let log = '';
    let failure;
    child.on('error', error => { failure = error; });
    for (const stream of [child.stdout, child.stderr]) stream.on('data', data => { log = (log + data).slice(-8000); });
    const views = new Set();
    async function view(label) {
        let targets = [];
        const target = await until(async () => {
            if (failure) throw failure;
            if (child.exitCode !== null) throw new Error(`Vera exited with ${child.exitCode}\n${log}`);
            try {
                const response = await fetch(`http://127.0.0.1:${port}/json/list`, { signal: AbortSignal.timeout(500) });
                targets = await response.json();
            } catch { return false; }
            return targets.find(item => item.type === 'page' && item.url.endsWith(`#/${label}`));
        }, `WebView2 did not load the ${label} view`, options.startupTimeoutMs ?? 25000).catch(async error => {
            const page = targets.find(item => item.type === 'page' && item.webSocketDebuggerUrl);
            if (!page) throw error;
            try {
                const tab = await connect(page.webSocketDebuggerUrl);
                views.add(tab);
                const state = await tab.evaluate(`({ url: location.href, bridge: Boolean(window.veraDesktop), alert: document.querySelector('[role="alert"]')?.textContent })`);
                throw new Error(`${error.message}: ${JSON.stringify(state)}`);
            } catch (failure) {
                if (failure.message.startsWith(error.message)) throw failure;
                throw error;
            }
        });
        const tab = await connect(target.webSocketDebuggerUrl);
        views.add(tab);
        return tab;
    }
    async function stop() {
        for (const tab of views) tab.close();
        if (child.exitCode === null && child.pid) child.kill();
        if (child.exitCode === null && child.pid) await once(child, 'exit', { signal: AbortSignal.timeout(5000) }).catch(() => {});
    }
    return { directory, child, started, view, stop, log: () => log };
}

async function renderer(script, action, options) {
    const app = await desktop(script, options);
    try {
        const widget = await app.view('widget');
        const chat = await app.view('chat');
        return await action(chat, app, widget);
    } catch (error) {
        if (app.log()) console.error(app.log());
        throw error;
    } finally {
        await app.stop();
    }
}

// Renderer drawers now animate. A mounted row can still be outside the viewport.
// Wait until the actual mouse hit-test reaches the target at its settled position.
async function clickPoint(chat, selector, { bottomRight = false } = {}) {
    return until(() => chat.evaluate(`(() => {
        const el=document.querySelector(${JSON.stringify(selector)});
        if (!el || el.closest('[inert]') ||
            [...document.querySelectorAll('.vera-workspace-layout > .session-window-shell, .vera-workspace-layout > .workspace-panel')]
                .some(panel=>panel.getAnimations().some(a=>a.transitionProperty?.startsWith('margin-') && a.playState!=='finished'))) return false;
        el.scrollIntoView({block:'nearest',inline:'nearest'});
        const r=el.getBoundingClientRect();
        const x=${bottomRight ? 'r.right-10' : 'r.x+r.width/2'}, y=${bottomRight ? 'r.bottom-10' : 'r.y+r.height/2'};
        return el.contains(document.elementFromPoint(x,y)) ? {x,y} : false;
    })()`), 'Click target visible and settled: '+selector, 9000);
}

module.exports = { desktop, renderer, until, createSmokeDirectory, smokeBinary, clickPoint };
