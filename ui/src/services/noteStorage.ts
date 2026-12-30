import { tr } from "./i18n";
const DATABASE_NAME = 'vera-notes';
const STORE_NAME = 'workspace';
const NOTES_KEY = 'notes';
const NOTE_STORE = 'notes-v2';
let persisted: Map<string, { value: unknown; order: number }> | null = null;
let writes: Promise<void> = Promise.resolve();

let databasePromise: Promise<IDBDatabase> | null = null;

function openDatabase(): Promise<IDBDatabase> {
    if (!databasePromise) {
        const opening: Promise<IDBDatabase> = new Promise<IDBDatabase>((resolve, reject) => {
            const request = indexedDB.open(DATABASE_NAME, 2);
            request.onupgradeneeded = () => {
                if (!request.result.objectStoreNames.contains(STORE_NAME)) {
                    request.result.createObjectStore(STORE_NAME);
                }
                if (!request.result.objectStoreNames.contains(NOTE_STORE)) {
                    request.result.createObjectStore(NOTE_STORE);
                }
            };
            request.onsuccess = () => {
                const db = request.result;
                if (databasePromise !== opening) {
                    db.close();
                    return;
                }
                const invalidate = () => {
                    if (databasePromise !== opening) return;
                    persisted = null;
                    databasePromise = null;
                };
                db.onclose = invalidate;
                db.onversionchange = () => {
                    invalidate();
                    db.close();
                };
                resolve(db);
            };
            request.onerror = () => reject(request.error || new Error(tr("IndexedDB недоступен")));
            request.onblocked = () => reject(new Error(tr("Хранилище заметок занято")));
        }).catch(error => {
            if (databasePromise === opening) databasePromise = null;
            throw error;
        });
        databasePromise = opening;
    }
    return databasePromise!;
}

export async function loadWorkspaceNotes(): Promise<unknown | null> {
    const connection = openDatabase();
    const database = await connection;
    return new Promise((resolve, reject) => {
        const tx = database.transaction([NOTE_STORE, STORE_NAME], 'readonly');
        const request = tx.objectStore(NOTE_STORE).getAll();
        let legacy: IDBRequest | undefined;
        request.onsuccess = () => {
            if (!request.result.length) legacy = tx.objectStore(STORE_NAME).get(NOTES_KEY);
        };
        tx.onabort = () => reject(tx.error || new Error(tr("Не удалось прочитать заметки")));
        tx.oncomplete = () => {
            try {
                const rows = request.result.sort((a, b) => a.order - b.order);
                if (databasePromise === connection) persisted = new Map(rows.map(item => [item.note.id, { value: item.note, order: item.order }]));
                resolve(legacy ? legacy.result ?? null : rows.map(item => item.note));
            } catch (error) {
                reject(error);
            }
        };
    });
}

export function saveWorkspaceNotes(notes: unknown): Promise<void> {
    if (!Array.isArray(notes) || notes.some(note => !note || typeof note.id !== 'string'))
        return Promise.reject(new Error(tr("Некорректные заметки")));
    const snapshot = notes.slice();
    const operation = writes.catch(() => {}).then(async () => {
        const connection = openDatabase();
        const database = await connection;
        await new Promise<void>((resolve, reject) => {
            const transaction = database.transaction([NOTE_STORE, STORE_NAME], 'readwrite');
            const store = transaction.objectStore(NOTE_STORE);
            const next = new Map<string, { value: unknown; order: number }>();
            const previous = persisted;
            const write = (keys: Iterable<IDBValidKey>) => {
                try {
                    snapshot.forEach((note, order) => {
                        next.set(note.id, { value: note, order });
                        const existing = previous?.get(note.id);
                        if (existing?.value !== note || existing?.order !== order)
                            store.put({ note, order }, note.id);
                    });
                    for (const id of keys) if (typeof id === 'string' && !next.has(id)) store.delete(id);
                    // Atomic migration: keep the old record until the replacement commits.
                    transaction.objectStore(STORE_NAME).delete(NOTES_KEY);
                } catch (error) {
                    transaction.abort();
                    reject(error);
                }
            };
            transaction.oncomplete = () => { if (databasePromise === connection) persisted = next; resolve(); };
            transaction.onerror = () => reject(transaction.error || new Error(tr("Не удалось сохранить заметки")));
            transaction.onabort = () => reject(transaction.error || new Error(tr("Сохранение заметок прервано")));
            if (previous) write(previous.keys());
            else {
                // Initial recovery may have a newer localStorage snapshot but no
                // in-memory cache. Inspect keys, not heavy drawing payloads, in
                // the same transaction so deleted old rows cannot reappear.
                const keys = store.getAllKeys();
                keys.onsuccess = () => write(keys.result);
            }
        });
    });
    writes = operation;
    return operation;
}
