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
        databasePromise = new Promise<IDBDatabase>((resolve, reject) => {
            const request = indexedDB.open(DATABASE_NAME, 2);
            request.onupgradeneeded = () => {
                if (!request.result.objectStoreNames.contains(STORE_NAME)) {
                    request.result.createObjectStore(STORE_NAME);
                }
                if (!request.result.objectStoreNames.contains(NOTE_STORE)) {
                    request.result.createObjectStore(NOTE_STORE);
                }
            };
            request.onsuccess = () => resolve(request.result);
            request.onerror = () => reject(request.error || new Error(tr("IndexedDB недоступен")));
            request.onblocked = () => reject(new Error(tr("Хранилище заметок занято")));
        }).catch(error => {
            databasePromise = null;
            throw error;
        });
    }
    return databasePromise!;
}

export async function loadWorkspaceNotes(): Promise<unknown | null> {
    const database = await openDatabase();
    return new Promise((resolve, reject) => {
        const request = database.transaction(NOTE_STORE, 'readonly').objectStore(NOTE_STORE).getAll();
        request.onsuccess = () => {
            if (request.result.length) {
                const rows = request.result.sort((a, b) => a.order - b.order);
                persisted = new Map(rows.map(item => [item.note.id, { value: item.note, order: item.order }]));
                resolve(rows.map(item => item.note));
            } else {
                persisted = new Map();
                const legacy = database.transaction(STORE_NAME, 'readonly').objectStore(STORE_NAME).get(NOTES_KEY);
                legacy.onsuccess = () => resolve(legacy.result ?? null);
                legacy.onerror = () => reject(legacy.error);
            }
        };
        request.onerror = () => reject(request.error || new Error(tr("Не удалось прочитать заметки")));
    });
}

export function saveWorkspaceNotes(notes: unknown): Promise<void> {
    if (!Array.isArray(notes) || notes.some(note => !note || typeof note.id !== 'string'))
        return Promise.reject(new Error(tr("Некорректные заметки")));
    const snapshot = notes.slice();
    const operation = writes.catch(() => {}).then(async () => {
        const database = await openDatabase();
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
            transaction.oncomplete = () => { persisted = next; resolve(); };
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
