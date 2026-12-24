import { tr } from "./i18n";
import { invoke } from '@tauri-apps/api/core';
import { loadWorkspaceNotes, saveWorkspaceNotes } from './noteStorage';

const preferenceKeys = [
    'vera_theme', 'vera_workspace_directory', 'vera_runtime_model_name',
    'vera_thinking_enabled', 'vera_timer_deadline', 'vera_active_session_id',
];

type Note = { id: string };

function isNote(value: unknown): value is Note {
    return Boolean(value && typeof value === 'object' && 'id' in value && typeof value.id === 'string');
}

export async function importLegacyDesktop() {
    const bytes = await invoke<ArrayBuffer>('read_legacy_import');
    const value = JSON.parse(new TextDecoder().decode(bytes));
    if (value?.version !== 1 || !Array.isArray(value.notes) || !value.notes.every(isNote)) {
        throw new Error(tr("Некорректная копия данных рабочего стола"));
    }

    if (value.notes.length) {
        const stored = await loadWorkspaceNotes();
        const current = Array.isArray(stored) ? stored.filter(isNote) : [];
        const merged = new Map<string, Note>(current.map(note => [note.id, note]));
        for (const note of value.notes) if (!merged.has(note.id)) merged.set(note.id, note);
        if (merged.size !== current.length) await saveWorkspaceNotes([...merged.values()]);
    }

    for (const key of preferenceKeys) {
        const setting = value.settings?.[key];
        if (typeof setting === 'string' && localStorage.getItem(key) === null) localStorage.setItem(key, setting);
    }
    await invoke('finish_legacy_import');
}
