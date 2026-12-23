// One-time transfer using the Electron runtime of the previous version.
// The old profile is copied before Chromium opens its databases.
const { app, BrowserWindow } = require('electron');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const [, , sourceArg, destinationArg] = process.argv;
const source = path.resolve(sourceArg || path.join(app.getPath('appData'), 'Vera'));
const destination = path.resolve(destinationArg || path.join(process.env.LOCALAPPDATA, 'Vera', 'desktop', 'legacy-import.json'));
const scratch = fs.mkdtempSync(path.join(os.tmpdir(), 'vera-desktop-export-'));
const profile = path.join(scratch, 'profile');
const devPages = ['http://127.0.0.1:5173/', 'http://localhost:5173/'];
const blank = '<!doctype html><meta charset="utf-8"><title>Vera Desktop Export</title>';
fs.mkdirSync(profile);
app.setPath('userData', profile);
app.disableHardwareAcceleration();
app.on('quit', () => {
    try {
        if (path.dirname(fs.realpathSync(scratch)) === fs.realpathSync(os.tmpdir())) {
            fs.rmSync(scratch, { recursive: true, force: true });
        }
    } catch { /* Chromium may still be releasing files. */ }
});

app.whenReady().then(async () => {
    for (const folder of ['IndexedDB', 'Local Storage']) {
        const original = path.join(source, folder);
        if (fs.existsSync(original)) fs.cpSync(original, path.join(profile, folder), {
            recursive: true, filter: item => path.basename(item) !== 'LOCK',
        });
    }
    const page = path.join(scratch, 'export.html');
    fs.writeFileSync(page, blank);
    const window = new BrowserWindow({ show: false, webPreferences: { sandbox: true, contextIsolation: true } });
    window.webContents.session.protocol.handle('http', request => devPages.includes(request.url)
        ? new Response(blank, { headers: { 'Content-Type': 'text/html; charset=utf-8' } })
        : new Response(null, { status: 403 }));
    window.webContents.session.webRequest.onBeforeRequest({ urls: ['http://*/*', 'https://*/*', 'ws://*/*', 'wss://*/*'] },
        (details, done) => done({ cancel: !devPages.includes(details.url) || details.resourceType !== 'mainFrame' }));
    const collect = () => window.webContents.executeJavaScript(`(async () => {
        const request = indexedDB.open('vera-notes');
        const db = await new Promise((resolve, reject) => {
            request.onsuccess = () => resolve(request.result);
            request.onerror = () => reject(request.error);
        });
        const get = (store, key) => new Promise((resolve, reject) => {
            if (!db.objectStoreNames.contains(store)) return resolve(undefined);
            const objectStore = db.transaction(store).objectStore(store);
            const query = key === undefined ? objectStore.getAll() : objectStore.get(key);
            query.onsuccess = () => resolve(query.result);
            query.onerror = () => reject(query.error);
        });
        const records = await get('notes-v2');
        const legacy = records?.length ? null : await get('workspace', 'notes');
        const notes = records?.length ? records.sort((a, b) => a.order - b.order).map(row => row.note)
            : legacy ?? JSON.parse(localStorage.getItem('vera_notes_workspace_v1') || '[]');
        db.close();
        const keys = ['vera_theme', 'vera_workspace_directory', 'vera_runtime_model_name',
            'vera_thinking_enabled', 'vera_timer_deadline', 'vera_active_session_id'];
        const settings = Object.fromEntries(keys.map(key => [key, localStorage.getItem(key)]));
        return { notes, settings };
    })()`);
    const exported = { version: 1, notes: [], settings: {} };
    const seen = new Set();
    const merge = ({ notes, settings }) => {
        if (!Array.isArray(notes)) throw new Error('Старая база заметок имеет неизвестный формат.');
        for (const note of notes) {
            if (!seen.has(note.id)) exported.notes.push(note);
            seen.add(note.id);
        }
        for (const [key, value] of Object.entries(settings)) {
            if (exported.settings[key] === undefined && typeof value === 'string') exported.settings[key] = value;
        }
    };
    await window.loadFile(page);
    merge(await collect());
    for (const url of devPages) {
        await window.loadURL(url);
        merge(await collect());
    }
    fs.mkdirSync(path.dirname(destination), { recursive: true });
    const json = path.join(scratch, 'export.json');
    fs.writeFileSync(json, JSON.stringify(exported));
    fs.copyFileSync(json, destination, fs.constants.COPYFILE_EXCL);
    console.log(`Подготовлено к переносу заметок: ${exported.notes.length}`);
    window.destroy();
    app.quit();
}).catch(error => { console.error(error.message); app.exit(1); });
