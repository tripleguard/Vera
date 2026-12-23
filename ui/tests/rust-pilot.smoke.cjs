const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const fsSync = require('node:fs');
const http = require('node:http');
const path = require('node:path');
const { spawn, spawnSync } = require('node:child_process');
const { once } = require('node:events');
const { DatabaseSync } = require('node:sqlite');
const { seedHistory } = require('./profile-fixture.cjs');
const { digest, runtimeArchive } = require('./runtime-archive.cjs');
const { until, createSmokeDirectory } = require('./webview2.cjs');

const repo = path.resolve(__dirname, '../..');
const installer = process.env.VERA_PILOT_INSTALLER;
const pilotKey = 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{67EC48ED-E26E-4BC2-B990-697266B24E6B}_is1';

function run(executable, args, options = {}) {
    const result = spawnSync(executable, args, {
        timeout: 90000, windowsHide: true, cwd: repo, ...options,
        encoding: 'utf8',
    });
    if (result.error) throw result.error;
    assert.equal(result.status, 0, `${path.basename(executable)}\n${result.stdout}\n${result.stderr}`);
    return result.stdout;
}

function launch(exe, environment, args = [], cwd = repo) {
    const child = spawn(exe, args, { cwd, env: environment, windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] });
    let output = '';
    for (const stream of [child.stdout, child.stderr]) {
        stream.on('data', chunk => { output = (output + chunk.toString('utf8')).slice(-8000); });
    }
    return {
        output: () => output,
        exited: () => child.exitCode !== null,
        ui(action, values = {}) {
            const readyWaitSeconds = values.readyWaitSeconds ?? 75;
            const script = `$ProgressPreference='SilentlyContinue'; [Console]::OutputEncoding=[Text.Encoding]::UTF8; $code = [ScriptBlock]::Create((Get-Content -LiteralPath 'ui/tests/rust_pilot_ui.ps1' -Encoding UTF8 -Raw)); & $code -ProcessId ${child.pid} -Action ${action} -Text $env:VERA_UI_TEXT -ReadyWaitSeconds ${readyWaitSeconds}`;
            run('powershell.exe', ['-NoProfile', '-EncodedCommand', Buffer.from(script, 'utf16le').toString('base64')],
                { timeout: (readyWaitSeconds + 15) * 1000, env: { ...process.env, VERA_UI_TEXT: values.text } });
        },
        async stop() {
            if (child.exitCode === null) {
                child.kill();
                await once(child, 'exit', { signal: AbortSignal.timeout(6000) });
            }
        },
    };
}

function messages(data) {
    const file = path.join(data, 'vera.db');
    if (!fsSync.existsSync(file)) return [];
    const db = new DatabaseSync(file, { readOnly: true, timeout: 1000 });
    try {
        return db.prepare('select session_id,role,content,metadata_json from messages order by id').all();
    } finally {
        db.close();
    }
}

async function verifyLocalModel(exe, root, env, t) {
    const modelProfile = path.join(root, 'local-model');
    const modelData = path.join(modelProfile, 'Vera/data');
    await fs.mkdir(modelData, { recursive: true });
    await fs.writeFile(path.join(modelData, 'config.json'), JSON.stringify({ model: {
        path: path.resolve(process.env.VERA_PILOT_REAL_GGUF), ctx_size: 8192,
        server_port: 0, device: 'none', threads: 6, threads_batch: 6,
    }, tts: { speak_responses: 'off' } }));
    const skill = path.join(modelProfile, 'Vera/skills/proverka');
    await fs.mkdir(skill, { recursive: true });
    await fs.writeFile(path.join(skill, 'SKILL.md'),
        '---\nname: proverka\n---\n# Проверка\nПри запросе контрольного кода ответь «РЕПЕР-831».');
    const archive = process.env.VERA_PILOT_RUNTIME_ARCHIVE || path.join(root, 'local-runtime.zip');
    const sha256 = process.env.VERA_PILOT_RUNTIME_ARCHIVE
        ? await digest(archive) : await runtimeArchive(repo, archive);
    const modelEnv = { ...env, VERA_RUST_CHAT_PROFILE: modelProfile };
    run(exe, ['--rust-chat-install-runtime', archive, sha256], { env: modelEnv });
    const app = launch(exe, modelEnv);
    const answer = (count, prompt) => {
        app.ui('send', { text: prompt });
        return until(() => {
            const page = messages(modelData);
            return page.length === count && page.at(-1)?.role === 'assistant' && page.at(-1).content;
        }, `Qwen завершила «${prompt}» в релизном бинарнике`, 150000);
    };
    try {
        app.ui('ready', { readyWaitSeconds: 240 });
        const response = await answer(2, 'Ответь ровно одним словом: Проверено');
        assert.match(response.trim(), /^Проверено[.!]?$/iu);
        const skillReply = await answer(4, '@proverka Назови контрольный код.');
        assert.match(skillReply, /РЕПЕР[-– ]831/iu);
        if (process.env.VERA_RUST_CHAT_DOC_FIXTURE) {
            const filename = path.resolve(process.env.VERA_RUST_CHAT_DOC_FIXTURE);
            const docReply = await answer(6, `прочитай документ «${filename}»`);
            assert.match(docReply, /This is a simple file created with Word 97-SR2/i);
            t.diagnostic('Релизный Rust прочитал документ, созданный в Word 97-SR2.');
        }
        t.diagnostic(`Релизная Qwen → ${response}, @proverka → ${skillReply}`);
    } catch (error) {
        t.diagnostic(app.output());
        throw error;
    } finally {
        await app.stop();
    }
}

test('Staged Rust pilot reads a DOC and activates a skill with local Qwen', {
    timeout: 720000, skip: !process.env.VERA_PILOT_PORTABLE_EXE || !process.env.VERA_PILOT_REAL_GGUF,
}, async t => {
    const root = await createSmokeDirectory('vera-pilot-staged-');
    const local = path.join(root, 'LocalAppData');
    await fs.mkdir(local);
    await verifyLocalModel(path.resolve(process.env.VERA_PILOT_PORTABLE_EXE), root, {
        ...process.env, LOCALAPPDATA: local, TEMP: root, TMP: root,
        PATH: path.join(process.env.SystemRoot, 'System32'), VERA_PYTHON_EXE: undefined,
        VERA_RUST_CHAT_URL: undefined, VERA_RUST_CHAT_MODEL: undefined, USERPROFILE: root,
    }, t);
});

test('Rust imports a closed profile with SQLite history and JSON memory', {
    timeout: 30000, skip: !process.env.VERA_PILOT_PORTABLE_EXE,
}, async () => {
    const root = await createSmokeDirectory('vera-import-');
    const source = path.join(root, 'source');
    const data = path.join(source, 'Vera/data');
    await fs.mkdir(data, {recursive:true});
    const id = seedHistory(data, { title: 'Проверка', messages: [['user','Сохранённый вопрос']] });
    const memory = { profile: { имя: 'Ирина' }, facts: [] };
    await fs.writeFile(path.join(data, 'memory.json'), JSON.stringify(memory));
    const target = path.join(root, 'target');
    run(path.resolve(process.env.VERA_PILOT_PORTABLE_EXE), ['--rust-chat-import-profile', source],
        { env: { ...process.env, VERA_RUST_CHAT_PROFILE: target } });
    const copy = path.join(target, 'Vera/data');
    assert.equal(messages(copy)[0].session_id, id);
    assert.deepEqual(messages(copy), messages(data));
    assert.deepEqual(JSON.parse(await fs.readFile(path.join(copy, 'memory.json'), 'utf8')), memory);
});

test('Staged Vera opens natively and shows the release version', {
    timeout: 65000, skip: !process.env.VERA_PRIMARY_PORTABLE_EXE,
}, async () => {
    const root = await createSmokeDirectory('vera-primary-staged-');
    const exe = path.resolve(process.env.VERA_PRIMARY_PORTABLE_EXE);
    const app = launch(exe, { ...process.env, LOCALAPPDATA: root, VERA_RUST_CHAT_PROFILE: root,
        TEMP: root, TMP: root, VERA_PYTHON_EXE: undefined, VERA_RUST_CHAT_URL: undefined,
        PATH: path.join(process.env.SystemRoot, 'System32') });
    try {
        app.ui('offline');
        app.ui('version', { text: require('../package.json').version });
    } finally {
        await app.stop();
    }
});

test('Clean Windows installs Rust pilot and preserves the profile', {
    timeout: 730000, skip: process.env.VERA_CLEAN_GUEST !== '1' || !installer,
}, async t => {
    assert.equal(process.env.COMPUTERNAME, 'VERA-CLEAN', 'Run only in the isolated acceptance guest');
    const root = await createSmokeDirectory('vera-clean-install-');
    const local = path.join(root, 'LocalAppData');
    const pilotDir = path.join(root, 'pilot');
    const pilot = path.join(pilotDir, 'Vera.exe');
    const env = { ...process.env, LOCALAPPDATA: local, TEMP: root, TMP: root,
        PATH: path.join(process.env.SystemRoot, 'System32'), VERA_PYTHON_EXE: undefined,
        VERA_RUST_CHAT_PROFILE: undefined, VERA_RUST_CHAT_URL: undefined,
        VERA_RUST_CHAT_MODEL: undefined, SUPERTONIC_CACHE_DIR: undefined, USERPROFILE: root };
    const install = (setup, directory, type, label) => run(setup, ['/VERYSILENT', '/SUPPRESSMSGBOXES',
        '/NORESTART', '/NOICONS', '/TASKS=', `/TYPE=${type}`, `/DIR=${directory}`, `/LOG=${path.join(root, label)}`]);
    let app;
    try {
        install(installer, pilotDir, 'compact', 'pilot-compact.log');
        const backend = path.join(pilotDir, 'resources/backend');
        assert.ok(!fsSync.existsSync(path.join(backend, 'vera-backend.exe')));
        app = launch(pilot, env, ['--autostart']);
        app.ui('autostart');
        await app.stop();
        app = launch(pilot, env);
        app.ui('offline');
        await app.stop();
        app = undefined;
        install(installer, pilotDir, 'full', 'pilot-full.log');
        assert.ok(fsSync.existsSync(path.join(backend, '_internal/sherpa_onnx/lib/sherpa-onnx-c-api.dll')));
        assert.ok(fsSync.existsSync(path.join(backend, 'supertonic3/onnx/tts.json')));
        t.diagnostic('Чистая Windows запустила пилот из трея и открыла чат без модели, затем установила голосовые компоненты.');
        if (process.env.VERA_PILOT_REAL_GGUF) await verifyLocalModel(pilot, root, env, t);
    } finally {
        await app?.stop();
        const uninstaller = path.join(pilotDir, 'unins000.exe');
        if (fsSync.existsSync(uninstaller)) {
            run(uninstaller, ['/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/LOG=' + path.join(root, 'uninstall.log')]);
        }
    }
    assert.ok(!fsSync.existsSync(pilot));
    assert.ok(fsSync.existsSync(path.join(local, 'VeraRustPilot/Vera/data/vera.db')));
    t.diagnostic('Удаление установленных приложений сохранило данные пилота.');
});

test('Standard installer removes retired runtime files while preserving local models', {
    timeout: 730000, skip: process.env.VERA_CLEAN_GUEST !== '1' || !process.env.VERA_STANDARD_INSTALLER,
}, async t => {
    assert.equal(process.env.COMPUTERNAME, 'VERA-CLEAN', 'Run only in the isolated acceptance guest');
    const root = await createSmokeDirectory('vera-standard-install-');
    const directory = path.join(root, 'Vera');
    const exe = path.join(directory, 'Vera.exe');
    const backend = path.join(directory, 'resources/backend');
    const oldBackend = path.join(backend, 'vera-backend.exe');
    const install = (setup, label) => run(setup, ['/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART',
        '/NOICONS', '/TASKS=', '/TYPE=compact', `/DIR=${directory}`, `/LOG=${path.join(root, label)}`]);
    try {
        await fs.mkdir(path.join(backend, '_internal'), { recursive: true });
        await fs.writeFile(oldBackend, 'retired executable fixture');
        await fs.writeFile(path.join(backend, '_internal', 'python311.dll'), 'retired library fixture');
        const model = path.join(directory, 'release-fixture.gguf');
        await fs.writeFile(model, 'Файл модели владельца');
        install(process.env.VERA_STANDARD_INSTALLER, 'rust-upgrade.log');
        assert.ok(fsSync.existsSync(exe));
        assert.ok(!fsSync.existsSync(oldBackend));
        assert.ok(!fsSync.existsSync(path.join(backend, '_internal', 'python311.dll')));
        assert.equal(await fs.readFile(model, 'utf8'), 'Файл модели владельца');
    } finally {
        const uninstaller = path.join(directory, 'unins000.exe');
        if (fsSync.existsSync(uninstaller)) {
            run(uninstaller, ['/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', `/LOG=${path.join(root, 'uninstall.log')}`]);
        }
    }
    assert.ok(!fsSync.existsSync(exe));
});

test('Installed Rust pilot installs, updates, persists attachments and uninstalls', {
    timeout: 360000, skip: !installer,
}, async t => {
    const registry = spawnSync('reg.exe', ['query', pilotKey], { windowsHide: true, encoding: 'utf8' });
    assert.equal(registry.status, 1, 'Use a Windows user without an existing Rust pilot installation');
    const root = await createSmokeDirectory('vera-pilot-windows-');
    const installDir = path.join(root, 'install');
    const local = path.join(root, 'LocalAppData');
    const copy = path.join(local, 'VeraRustPilot');
    const source = path.join(root, 'legacy');
    const sourceData = path.join(source, 'Vera/data');
    const data = path.join(copy, 'Vera/data');
    const exe = path.join(installDir, 'Vera.exe');
    const uninstaller = path.join(installDir, 'unins000.exe');
    const env = { ...process.env, LOCALAPPDATA: local, TEMP: root, TMP: root,
        PATH: path.join(process.env.SystemRoot, 'System32'), VERA_PYTHON_EXE: undefined,
        VERA_RUST_CHAT_PROFILE: undefined, VERA_RUST_CHAT_URL: undefined,
        VERA_RUST_CHAT_MODEL: undefined, SUPERTONIC_CACHE_DIR: undefined, USERPROFILE: root };
    const install = type => run(installer, ['/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/NOICONS',
        '/TASKS=', `/TYPE=${type}`, `/DIR=${installDir}`, `/LOG=${path.join(root, `install-${type}.log`)}`]);
    const providerCalls = [];
    let providerReady = false;
    const provider = http.createServer(async (req, res) => {
        if (req.url === '/v1/models') {
            providerReady = true;
            res.end(JSON.stringify({ data: [{ id: 'release-fixture' }] }));
        } else if (req.url === '/v1/chat/completions') {
            const body = [];
            for await (const chunk of req) body.push(chunk);
            providerCalls.push(JSON.parse(Buffer.concat(body)));
            res.writeHead(200, { 'Content-Type': 'text/event-stream; charset=utf-8' });
            res.end(`data: ${JSON.stringify({ choices: [{ delta: { content: 'Пилот сохраняет ответ.' } }] })}\n\ndata: [DONE]\n\n`);
        } else {
            res.writeHead(404).end();
        }
    });
    provider.listen(0, '127.0.0.1');
    await once(provider, 'listening');
    let app;
    let copyRoot;
    try {
        install('compact');
        const backend = path.join(installDir, 'resources/backend');
        await assert.rejects(fs.access(path.join(backend, 'vera-backend.exe')));
        await assert.rejects(fs.access(path.join(backend, 'supertonic3/onnx/tts.json')));
        await assert.rejects(fs.access(path.join(backend, '_internal/sherpa_onnx/lib/sherpa-onnx-c-api.dll')));
        // First run uses the production default selector and an empty LocalAppData.
        app = launch(exe, env, ['--autostart']);
        app.ui('autostart');
        await app.stop();
        app = launch(exe, env);
        app.ui('offline');
        assert.ok(fsSync.existsSync(path.join(data, 'vera.db')));
        await app.stop();
        app = undefined;
        t.diagnostic('Текстовая установка запустила Rust по умолчанию и показала состояние без llama-server.');

        await fs.mkdir(sourceData, { recursive: true });
        await fs.writeFile(path.join(sourceData, 'config.json'), JSON.stringify({ model: { use_external_server: true,
            external_api_url: `http://127.0.0.1:${provider.address().port}/v1`, external_model: 'release-fixture' },
            audio: { wake_enabled: false }, tts: { volume: 5, volume_scale: 'percent_v2' } }));
        await fs.writeFile(path.join(sourceData, 'system_prompt.txt'), 'Проверочный промпт из профиля.');
        const session = seedHistory(sourceData, { title: 'Проверка импорта', messages: [
            ['user', 'История из профиля'], ['assistant', 'История на месте'],
        ] });
        await fs.writeFile(path.join(sourceData, 'memory.json'),
            JSON.stringify({ profile: { 'имя': 'Ирина' }, facts: [] }));
        copyRoot = path.join(root, 'copied-profile');
        const copyRootEnv = { ...env, VERA_RUST_CHAT_PROFILE: copyRoot };
        run(exe, ['--rust-chat-import-profile', source], { env: copyRootEnv });

        install('full');
        assert.ok(fsSync.existsSync(path.join(backend, '_internal/sherpa_onnx/lib/sherpa-onnx-c-api.dll')));
        assert.ok(fsSync.existsSync(path.join(backend, 'supertonic3/onnx/tts.json')));
        app = launch(exe, copyRootEnv);
        const copied = path.join(copyRoot, 'Vera/data');
        assert.deepEqual(JSON.parse(await fs.readFile(path.join(copied, 'memory.json'), 'utf8')).profile, { 'имя': 'Ирина' });
        assert.equal(messages(copied)[0].content, 'История из профиля');
        assert.equal(messages(copied)[0].session_id, session);
        // The loopback server and desktop run concurrently. UI Automation is driven by another process.
        await until(() => providerReady, 'External endpoint is ready');
        await app.stop();
        app = undefined;
        // Put a fixture in the native attachment table created by the installed Rust backend.
        const id = '0123456789abcdef0123456789abcdef';
        const mark = 'Контрольный маркер АРХИВ-847.';
        const database = new DatabaseSync(path.join(copied, 'vera.db'));
        try {
            database.prepare(`INSERT INTO vera_attachments
                (id, session_id, created_at, name, image_mode, use_vision, original, extracted_text, notice)
                VALUES (?, ?, ?, 'archive.txt', 'auto', 0, ?, ?, '')`).run(
                id, session, Date.now() / 1000, Buffer.from(mark), mark);
        } finally {
            database.close();
        }
        providerReady = false;
        app = launch(exe, copyRootEnv);
        await until(() => providerReady, 'External endpoint is ready after restart');
        app.ui('select', { text: 'Проверка импорта' });
        app.ui('send', { text: 'Что написано в файле «archive.txt»?' });
        const history = await until(() => {
            const rows = messages(copied);
            return rows.length === 4 && rows;
        }, 'Rust attachment turn was committed');
        assert.equal(JSON.parse(history[2].metadata_json).attachment_id, id);
        assert.match(providerCalls[0].messages.at(-1).content, /АРХИВ-847/u);
        assert.match(providerCalls[0].messages[0].content, /Проверочный промпт из профиля/u);
        if (process.env.VERA_PILOT_TEST_AUDIO) app.ui('audio');
        await app.stop();
        app = undefined;
        const saved = new DatabaseSync(path.join(copied, 'vera.db'), { readOnly: true });
        try {
            const row = saved.prepare('SELECT original, session_id FROM vera_attachments WHERE id = ?').get(id);
            assert.equal(row.session_id, session);
            assert.equal(Buffer.from(row.original).toString(), mark);
        } finally {
            saved.close();
        }

        if (process.env.VERA_PILOT_REAL_GGUF) {
            await verifyLocalModel(exe, root, env, t);
        }
        t.diagnostic(`Офлайн-установка, компоненты и импорт: ${root}`);
    } finally {
        await app?.stop();
        provider.closeAllConnections();
        await new Promise(resolve => provider.close(resolve));
        if (fsSync.existsSync(uninstaller)) {
            run(uninstaller, ['/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', `/LOG=${path.join(root, 'uninstall.log')}`]);
            await until(() => !fsSync.existsSync(exe), 'Uninstall removes the pilot executable');
        }
    }
    assert.ok(fsSync.existsSync(path.join(copyRoot, 'Vera/data/vera.db')));
    assert.ok(fsSync.existsSync(path.join(data, 'vera.db')));
});
