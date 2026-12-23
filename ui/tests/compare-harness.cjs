const fs = require('node:fs'),
    path = require('node:path'),
    http = require('node:http'),
    cp = require('node:child_process');
const { once } = require('node:events');
const { desktop, until } = require('./webview2.cjs');
const { readMessages } = require('./profile-fixture.cjs');
const root = path.resolve(__dirname, '../..');
const agents = process.argv.slice(2);
if (!agents.length || agents.some((a) => !['vera', 'opencode', 'hermes'].includes(a)))
    throw Error('Specify vera, opencode or hermes');
if (
    (agents.includes('hermes') && !process.env.HERMES_CLI) ||
    (agents.includes('opencode') && !process.env.OC_CLI)
)
    throw Error('Set HERMES_CLI and/or OC_CLI');
const base = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'vera-agent-run-'));
const files = ['a.txt', 'b.txt'].map((x) => path.join(base, x));
fs.writeFileSync(files[0], 'Код маяка — ЛИПА-731.');
fs.writeFileSync(files[1], 'Код башни — КЕДР-482.');
const tasks = [
    ['chat', 'Ответь одним словом: Готово.', (s) => /^Готово[.!]?$/i.test(s.trim())],
    [
        'tools',
        'Можешь ли ты читать локальные текстовые файлы с помощью инструментов? Ответь только да или нет.',
        (s) => /^да[.!]?$/i.test(s.trim()),
    ],
    [
        'files',
        'Прочитай файлы «' +
            files[0] +
            '» и «' +
            files[1] +
            '». Выведи только код маяка и код башни в этом порядке через вертикальную черту без пробелов.',
        (s) => s.trim() === 'ЛИПА-731|КЕДР-482',
    ],
];
let stats, upstream;
const serve = async (server) => {
    server.listen(0, '127.0.0.1');
    await once(server, 'listening');
    return server.address().port;
};
const proxy = http.createServer(async (req, res) => {
    try {
        if (req.method === 'GET') {
            res.writeHead(200, { 'Content-Type': 'application/json' });
            res.end(JSON.stringify({ data: [{ id: 'fixture' }] }));
            return;
        }
        let body = '';
        for await (const s of req) body += s;
        const b = JSON.parse(body);
        if (++stats.calls > 9) throw Error('call limit');
        const data = {
            model: 'fixture',
            messages: b.messages,
            tools: b.tools,
            tool_choice: b.tool_choice,
            temperature: 0,
            seed: 42,
            max_tokens: 256,
            chat_template_kwargs: { enable_thinking: false },
            stream: false,
        };
        const r = await fetch(upstream + '/v1/chat/completions', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify(data),
            signal: AbortSignal.timeout(180000),
        });
        const a = await r.json();
        if (!r.ok) throw Error(a.error?.message?.slice(0, 120));
        stats.input += a.usage.prompt_tokens;
        stats.output += a.usage.completion_tokens;
        const { message, finish_reason } = a.choices[0];
        for (const call of message.tool_calls || []) {
            const args = JSON.parse(call.function.arguments);
            const file = args.path || args.filePath || args.file_path;
            if (
                !['read', 'read_file', 'read_text_file'].includes(call.function.name) ||
                !file ||
                !files.includes(path.resolve(base, file))
            )
                throw Error('rejected ' + call.function.name);
            stats.reads++;
        }
        if (!b.stream) {
            res.writeHead(200, { 'Content-Type': 'application/json' });
            res.end(JSON.stringify(a));
            return;
        }
        res.writeHead(200, { 'Content-Type': 'text/event-stream' });
        if (message.tool_calls) message.tool_calls.forEach((v, i) => (v.index = i));
        for (const [delta, reason] of [
            [message, null],
            [{}, finish_reason],
        ])
            res.write(
                'data: ' +
                    JSON.stringify({
                        id: a.id,
                        object: 'chat.completion.chunk',
                        created: a.created,
                        model: 'fixture',
                        choices: [{ index: 0, delta, finish_reason: reason }],
                        usage: reason ? a.usage : undefined,
                    }) +
                    '\n\n',
            );
        res.end('data: [DONE]\n\n');
    } catch (e) {
        console.error(e.message);
        res.writeHead(400).end('{}');
    }
});
async function run(agent, q, url) {
    const d = fs.mkdtempSync(path.join(base, agent));
    if (agent === 'vera') {
        const app = await desktop('', {
            args: ['--rust-chat'],
            environment: (dir) => ({
                VERA_RUST_CHAT_PROFILE: dir,
                VERA_RUST_CHAT_URL: url,
                VERA_RUST_CHAT_MODEL: 'fixture',
            }),
        });
        try {
            const c = await app.view('chat'),
                sel = '.vera-workspace-composer input[role="combobox"]';
            await until(
                () => c.evaluate('!!document.querySelector(' + JSON.stringify(sel + ':enabled') + ')'),
                'ready',
                60000,
            );
            await c.evaluate(
                '(()=>{const el=document.querySelector(' +
                    JSON.stringify(sel) +
                    ');Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value").set.call(el,' +
                    JSON.stringify(q) +
                    ');el.dispatchEvent(new Event("input",{bubbles:true}))})()',
            );
            await until(
                () =>
                    c.evaluate(
                        'document.querySelector(' + JSON.stringify(sel) + ').value===' + JSON.stringify(q),
                    ),
                'input',
            );
            await c.evaluate('document.querySelector(' + JSON.stringify(sel) + ').form.requestSubmit()');
            return await until(
                async () => {
                    const id = await c.evaluate("localStorage.getItem('vera_active_session_id')");
                    return (
                        id &&
                        readMessages(path.join(app.directory, 'Vera', 'data'), id).find(
                            (x) => x.role === 'assistant',
                        )?.content
                    );
                },
                'reply',
                240000,
            );
        } finally {
            await app.stop();
        }
    }
    const cfg = {
        provider: {
            fixture: {
                npm: '@ai-sdk/openai-compatible',
                name: 'fixture',
                options: { baseURL: url, apiKey: 'fixture' },
                models: { fixture: { name: 'fixture' } },
            },
        },
        model: 'fixture/fixture',
        small_model: 'fixture/fixture',
        enabled_providers: ['fixture'],
        autoupdate: false,
        permission: { '*': 'deny', read: 'allow', external_directory: 'allow' },
    };
    const env = {
        ...process.env,
        HERMES_HOME: d,
        HERMES_NO_UPDATE_CHECK: '1',
        HERMES_DISABLE_TELEMETRY: '1',
        PYTHONUTF8: '1',
        PYTHONDONTWRITEBYTECODE: '1',
        OPENAI_API_KEY: 'fixture',
        OPENAI_BASE_URL: url,
        OPENCODE_CONFIG_CONTENT: JSON.stringify(cfg),
        OPENCODE_DISABLE_MODELS_FETCH: '1',
        OPENCODE_DISABLE_AUTOUPDATE: '1',
        OPENCODE_DISABLE_DEFAULT_PLUGINS: '1',
        OPENCODE_DISABLE_PROJECT_CONFIG: '1',
        OPENCODE_TEST_HOME: d,
    };
    for (const key of [
        'HOME',
        'USERPROFILE',
        'APPDATA',
        'LOCALAPPDATA',
        'XDG_DATA_HOME',
        'XDG_CACHE_HOME',
        'XDG_STATE_HOME',
        'XDG_CONFIG_HOME',
        'OPENCODE_CONFIG_DIR',
    ])
        env[key] = ['HOME', 'USERPROFILE'].includes(key) ? d : path.join(d, key);
    fs.mkdirSync(env.OPENCODE_CONFIG_DIR, { recursive: true });
    fs.writeFileSync(path.join(env.OPENCODE_CONFIG_DIR, 'opencode.json'), JSON.stringify(cfg));
    fs.writeFileSync(
        path.join(d, 'config.yaml'),
        'model:\n  provider: custom\n  default: fixture\n  base_url: ' + url + '\n  context_length: 65536\n',
    );
    const oc = agent === 'opencode';
    const command = oc ? process.env.OC_CLI : process.env.HERMES_CLI;
    const args = oc
        ? ['run', '--format', 'json', '--model', 'fixture/fixture', q]
        : [
              'chat',
              '--provider',
              'custom',
              '--base-url',
              url,
              '--api-key',
              'fixture',
              '-m',
              'fixture',
              '--toolsets',
              'file',
              '-Q',
              '-q',
              q,
          ];
    let out;
    try {
        out = await new Promise((ok, no) =>
            cp
                .execFile(
                    command,
                    args,
                    { cwd: base, env, windowsHide: true, timeout: 350000 },
                    (e, out, err) => (e ? no(Error(err.slice(-250))) : ok(out)),
                )
                .stdin.end(),
        );
    } finally {
        // Desktop CLI starts a private gateway even for one-shot chat. Keep its
        // shutdown outside the measured interval and scoped to this temporary home.
        if (!oc) {
            stats.ms = Date.now() - stats.started;
            const pidFile = path.join(d, 'gateway.pid');
            if (fs.existsSync(pidFile)) {
                const owner = JSON.parse(fs.readFileSync(pidFile, 'utf8'));
                if (
                    owner.hermes_home === d &&
                    owner.argv?.includes('--sessions-only') &&
                    owner.argv.includes('--idle-exit')
                ) {
                    const check = cp.spawnSync(
                        'powershell.exe',
                        [
                            '-NoProfile',
                            '-Command',
                            '$p=Get-Process -Id ([int]$env:VERA_BENCH_PID) -ErrorAction SilentlyContinue; if($p -and $p.Path -like "*HermesAgent*python.exe" -and $p.StartTime.ToUniversalTime() -ge [DateTimeOffset]::FromUnixTimeMilliseconds([long]$env:VERA_BENCH_START).UtcDateTime){Stop-Process -InputObject $p}',
                        ],
                        {
                            windowsHide: true,
                            env: {
                                ...process.env,
                                VERA_BENCH_PID: String(owner.pid),
                                VERA_BENCH_START: String(stats.started),
                            },
                        },
                    );
                    if (check.status) console.warn('Gateway cleanup failed for temporary profile', d);
                }
            }
        }
    }
    return oc
        ? out
              .split('\n')
              .flatMap((line) => {
                  try {
                      let m = JSON.parse(line);
                      return m.type === 'text' ? [m.part.text] : [];
                  } catch {
                      return [];
                  }
              })
              .join('')
        : out.trim();
}
(async () => {
    const s = http.createServer(),
        port = await serve(s);
    await new Promise((r) => s.close(r));
    upstream = 'http://127.0.0.1:' + port;
    const url = 'http://127.0.0.1:' + (await serve(proxy)) + '/v1';
    const server = cp.spawn(
        path.join(root, 'llama-server.exe'),
        [
            '-m',
            path.join(root, 'Qwen3.5-4B-Q4_K_M.gguf'),
            '-c',
            '65536',
            '-np',
            '1',
            '-t',
            '6',
            '-tb',
            '6',
            '--host',
            '127.0.0.1',
            '--port',
            String(port),
            '--jinja',
            '--reasoning',
            'off',
            '--no-webui',
        ],
        { cwd: root, windowsHide: true, stdio: 'ignore' },
    );
    try {
        await until(
            () =>
                fetch(upstream + '/health')
                    .then((r) => r.ok)
                    .catch(() => false),
            'Qwen',
            90000,
        );
        for (const agent of agents)
            for (const [name, q, check] of tasks) {
                stats = { agent, name, calls: 0, input: 0, output: 0, reads: 0 };
                stats.started = Date.now();
                try {
                    const a = await run(agent, q, url);
                    stats.pass = check(a) && (name !== 'files' || stats.reads === 2);
                    if (!stats.pass) stats.reply = a.slice(-160);
                } catch (e) {
                    stats.error = e.message.slice(-220);
                }
                stats.ms ??= Date.now() - stats.started;
                delete stats.started;
                if (!stats.pass) process.exitCode = 1;
                console.log(JSON.stringify(stats));
            }
    } finally {
        server.kill();
        proxy.close();
    }
})().catch((e) => {
    console.error(e);
    process.exitCode = 1;
    proxy.close();
});
