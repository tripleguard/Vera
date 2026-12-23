const { DatabaseSync } = require('node:sqlite');
const { randomUUID } = require('node:crypto');
const { mkdir, writeFile } = require('node:fs/promises');
const path = require('node:path');

function readMessages(data, session) {
    const database = new DatabaseSync(path.join(data, 'vera.db'), { readOnly: true, timeout: 1000 });
    try {
        if (session === undefined) return database.prepare('SELECT * FROM messages ORDER BY id').all();
        return database.prepare('SELECT * FROM messages WHERE session_id = ? ORDER BY id').all(session);
    } finally {
        database.close();
    }
}

function seedHistory(data, { id = randomUUID(), title = 'Новая сессия', messages }) {
    const database = new DatabaseSync(path.join(data, 'vera.db'));
    try {
        // The on-disk schema written by stock Vera 1.1.2.
        database.exec(`
            CREATE TABLE sessions (
                id TEXT PRIMARY KEY, title TEXT NOT NULL, preview TEXT NOT NULL DEFAULT '',
                created_at REAL NOT NULL, updated_at REAL NOT NULL,
                archived INTEGER NOT NULL DEFAULT 0, pinned INTEGER NOT NULL DEFAULT 0,
                source TEXT NOT NULL DEFAULT 'chat', active_task_id TEXT, last_error TEXT
            );
            CREATE TABLE messages (
                id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT NOT NULL,
                role TEXT NOT NULL, content TEXT NOT NULL, created_at REAL NOT NULL,
                kind TEXT NOT NULL DEFAULT 'text', metadata_json TEXT,
                FOREIGN KEY(session_id) REFERENCES sessions(id) ON DELETE CASCADE
            );
        `);
        const time = Date.now() / 1000;
        database.prepare('INSERT INTO sessions (id,title,created_at,updated_at) VALUES (?,?,?,?)')
            .run(id, title, time, time);
        const insert = database.prepare(`INSERT INTO messages
            (session_id,role,content,created_at,kind,metadata_json) VALUES (?,?,?,?,?,?)`);
        for (const [role, content, metadata, kind = 'text'] of messages) {
            insert.run(id, role, content, time, kind, metadata ? JSON.stringify(metadata) : null);
        }
    } finally {
        database.close();
    }
    return id;
}

async function seedLegacyAttachment(data, { id, session, name, original, type, text }) {
    const folder = path.join(data, 'attachments', id);
    await mkdir(folder, { recursive: true });
    const timestamp = Date.now() / 1000;
    await Promise.all([
        writeFile(path.join(folder, name), original),
        writeFile(path.join(folder, 'content.txt'), text),
        writeFile(path.join(folder, 'metadata.json'), JSON.stringify({
            attachment_id: id, session_id: session, original_name: name, stored_name: name,
            content_type: type, status: 'ok', message: '', extractor: 'ocr', text_length: text.length,
            image_mode: 'ocr', created_at: timestamp, extracted_at: timestamp,
        })),
    ]);
}

module.exports = { readMessages, seedHistory, seedLegacyAttachment };
