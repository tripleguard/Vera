import { tr } from "./i18n";
import { Channel, invoke, isTauri } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { configureRustChat, WORKSPACE_DIRECTORY_STORAGE_KEY } from './agentTransport';

const windowActions = new Set(['toggle-chat', 'get-widget-visibility', 'set-widget-visibility', 'theme-updated', 'start-dragging',
    'widget-state', 'widget-run', 'widget-roam', 'widget-stop', 'get-widget-autonomy', 'set-widget-autonomy',
    'get-widget-seated', 'set-widget-seated', 'widget-perch', 'widget-quick-action', 'widget-gaze', 'widget-music-playing', 'widget-cancel-roam', 'take-widget-actions']);
const chatActions = new Set(['minimize-chat', 'toggle-chat-fullscreen', 'quit-app', 'stop-timer-alarm', 'restart-app', 'window-state', 'runtime-update-status', 'check-vera-release']);
const fileActions = new Set(['workspace-list-drives', 'workspace-parent-folder', 'workspace-confirm-folder', 'workspace-list-directory', 'workspace-directory-page', 'workspace-create-file', 'workspace-office-preview', 'workspace-open-file', 'workspace-reveal-item', 'projects-list', 'projects-trash', 'open-external-url', 'clipboard-write-image']);
const terminalActions = new Set(['terminal-input', 'terminal-resize', 'terminal-ack', 'terminal-clear', 'terminal-stop']);
const events = new Set(['theme-changed', 'widget-visibility-changed', 'window-state-changed',
    'widget-motion', 'widget-drag-motion', 'widget-state', 'widget-reaction', 'widget-autonomy-changed', 'widget-seated-changed', 'mini-actions-ready', 'runtime-update']);
const snapshots: Record<string, string> = {
    'window-state-changed': 'window-state',
    'runtime-update': 'runtime-update-status',
    'widget-state': 'widget-state', 'widget-visibility-changed': 'get-widget-visibility',
    'widget-autonomy-changed': 'get-widget-autonomy',
    'widget-seated-changed': 'get-widget-seated',
    'mini-actions-ready': 'take-widget-actions',
};

async function call<T>(type: string, value?: unknown): Promise<T> {
    const action = { type, value };
    if (windowActions.has(type)) return invoke('desktop_window', { action });
    if (chatActions.has(type)) return invoke('desktop_chat', { action });
    if (fileActions.has(type)) return invoke('desktop_files', { action });
    if (type === 'workspace-read-file' && typeof value === 'string') {
        const data = await invoke<ArrayBuffer>('read_workspace_file', { path: value });
        return { name: value.split(/[\\/]/).pop(), data } as T;
    }
    throw new Error(`Unsupported desktop operation: ${type}`);
}

export async function initDesktop(): Promise<void> {
    if (!isTauri()) return;
    const { label, hasLegacyImport, rustChatModel } = await invoke<{
        label: 'chat' | 'widget'; hasLegacyImport: boolean;
        rustChatModel?: string;
    }>('desktop_init');
    configureRustChat(rustChatModel);
    const subscriptions = new Map<string, Map<VeraDesktopListener, Promise<UnlistenFn>>>();
    let terminalId = 0;
    window.location.hash = `/${label}`;
    window.veraDesktop = {
        send: (type, value) => {
            const request = terminalActions.has(type)
                ? invoke('terminal_control', { id: terminalId, action: { type: type.slice(9), value } })
                : call(type, value);
            void request.catch(error => console.error(type, error));
        },
        async invoke<T>(type: string, value?: unknown): Promise<T> {
            if (type === 'terminal-input' || type === 'terminal-clear') {
                return invoke<T>('terminal_control', { id: terminalId, action: { type: type.slice(9), value } });
            }
            const result = await call<T>(type, value);
            if (type === 'workspace-list-directory' && Array.isArray(result)) {
                result.sort((a, b) => Number(b.isDirectory) - Number(a.isDirectory)
                    || a.name.localeCompare(b.name, undefined, { sensitivity: 'base' }));
            }
            return result;
        },
        on: (event, listener) => {
            if (!events.has(event)) throw new Error(`Unsupported desktop event: ${event}`);
            let active = subscriptions.get(event);
            if (!active) subscriptions.set(event, active = new Map());
            if (active.has(listener)) return;
            let received = false;
            const registered = active;
            const unlisten = listen(event, message => {
                received = true;
                if (registered.has(listener)) listener(undefined, message.payload);
            });
            active.set(listener, unlisten);
            void unlisten.then(async () => {
                const snapshot = snapshots[event];
                const wantsSnapshot = event === 'widget-seated-changed' || event === 'widget-autonomy-changed' || (label === 'widget') === event.startsWith('widget-');
                if (snapshot && wantsSnapshot && !received && registered.get(listener) === unlisten) {
                    const current = await call(snapshot);
                    if (!received && registered.get(listener) === unlisten) listener(undefined, current);
                }
            }).catch(error => console.error(event, error));
        },
        removeListener: (event, listener) => {
            const active = subscriptions.get(event);
            const unlisten = active?.get(listener);
            active?.delete(listener);
            if (active && !active.size) subscriptions.delete(event);
            if (unlisten) void unlisten.then(fn => fn()).catch(error => console.error(event, error));
        },
        openExternal: url => call('open-external-url', url),
        startTerminal: (size, callback) => invoke('terminal_start', { id: ++terminalId, size, directory: localStorage.getItem(WORKSPACE_DIRECTORY_STORAGE_KEY) || null, output: new Channel(callback) }),
    };
    document.addEventListener('mousedown', event => {
        if (event.button !== 0 || !(event.target instanceof Element)) return;
        if (!event.target.closest('.drag-region') || event.target.closest('.no-drag-region, button, a, input, select, textarea')) return;
        event.preventDefault();
        if (event.detail === 2 && label === 'chat') window.veraDesktop?.send('toggle-chat-fullscreen');
        else window.veraDesktop?.send('start-dragging');
    });
    if (hasLegacyImport) {
        try {
            const { importLegacyDesktop } = await import('./legacyImport');
            await importLegacyDesktop();
        } catch (error) {
            console.error(tr("Не удалось импортировать данные старой Vera:"), error);
        }
    }
}
