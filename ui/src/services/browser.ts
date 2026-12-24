import { tr } from "./i18n";
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { SESSION_DELETED_EVENT } from './sessionSync';

export type BrowserTab = {
    id: string;
    title: string;
    url: string;
    loading: boolean;
    ready: boolean;
    failed: boolean;
    document: number;
    canGoBack: boolean;
    canGoForward: boolean;
};

type Bounds = { x: number; y: number; width: number; height: number };
export type BrowserState = {
    session: string;
    active: string | null;
    tabs: BrowserTab[];
    atLimit: boolean;
    visible: boolean;
    version: number;
};

type Reply = { code: string; tabId?: string; url?: string; title?: string; text?: string; error?: string };
export type BrowserRequest = {
    request_id: string;
    session_id: string;
    deadline: number;
    args: { action: string; preview?: string; url?: string; tab_id?: string; element?: string; text?: string; query?: string; submit?: boolean; snapshot?: boolean };
};

let state: BrowserState | undefined;
let connection: Promise<unknown> | undefined;
const listeners = new Set<(value: BrowserState) => void>();

window.addEventListener(SESSION_DELETED_EVENT, event => {
    const session = (event as CustomEvent<string>).detail;
    if (connection) void browserCommand(session, { type: 'discard-session' }).catch(console.error);
});

function receive(value: BrowserState) {
    if (state && value.version <= state.version) return;
    state = value;
    for (const listener of listeners) listener(value);
}

async function connect() {
    connection ??= listen<BrowserState>('browser-state', event => receive(event.payload)).catch(error => {
        connection = undefined;
        throw error;
    });
    await connection;
}

export function subscribeBrowser(listener: (state: BrowserState) => void) {
    listeners.add(listener);
    if (state) listener(state);
    return () => { listeners.delete(listener); };
}

export function browserCommand<T>(session: string, command: { type: string } & Record<string, unknown>, permit?: { requestId: string; deadline: number }) {
    return invoke<T>('browser_command', { session, command, permit });
}

let layoutPending: Promise<void> | undefined;
let nextLayout: { session: string; bounds: Bounds | null } | undefined;

async function applyLayout() {
    try {
        await connect();
        while (nextLayout) {
            const { session, bounds } = nextLayout;
            nextLayout = undefined;
            receive(await browserCommand<BrowserState>(session, { type: 'layout', bounds }));
        }
    } finally {
        layoutPending = undefined;
    }
}

export function browserLayout(session: string, bounds: Bounds | null) {
    nextLayout = { session, bounds };
    return layoutPending ??= applyLayout();
}

function waitFor<T>(check: (value: BrowserState) => T | undefined, signal: AbortSignal, ms: number) {
    return new Promise<T | undefined>(resolve => {
        if (signal.aborted) { resolve(undefined); return; }
        let timer: ReturnType<typeof setTimeout>;
        const finish = (value?: T) => {
            clearTimeout(timer);
            listeners.delete(update);
            signal.removeEventListener('abort', abort);
            resolve(value);
        };
        const abort = () => finish();
        const update = (value: BrowserState) => {
            const result = check(value);
            if (result !== undefined) finish(result);
        };
        timer = setTimeout(finish, Math.max(0, ms));
        listeners.add(update);
        signal.addEventListener('abort', abort, { once: true });
        if (state) update(state);
    });
}

export async function executeBrowserRequest(request: BrowserRequest, signal: AbortSignal, reveal: () => void): Promise<Reply> {
    const { session_id: session, deadline, args } = request;
    const valid = () => !signal.aborted && Date.now() < deadline;
    const unavailable = { code: 'unavailable', error: tr("Откройте нужную вкладку в окне Vera.") };
    if (!valid()) return { code: 'expired' };
    const permit = { requestId: request.request_id, deadline };
    const run = <T>(command: { type: string } & Record<string, unknown>) => browserCommand<T>(session, command, permit);
    const cancel = () => { void browserCommand(session, { type: 'cancel', requestId: permit.requestId }).catch(() => {}); };
    signal.addEventListener('abort', cancel, { once: true });
    try {
        const observingCurrentTab = args.action === 'observe' && !args.tab_id;
        if (args.action === 'open' || observingCurrentTab) reveal();
        await layoutPending;
        const visible = await waitFor(value => value.session === session && value.visible ? true : undefined, signal, Math.min(3000, deadline - Date.now()));
        if (!valid()) return { code: 'expired' };
        if (!visible) return unavailable;
        if (args.action === 'open') {
            const opened = await run<(BrowserState & { tabId: string }) | Reply>({ type: 'open', url: args.url });
            if ('code' in opened) return opened;
            receive(opened);
            if (!args.url) return { code: 'opened', tabId: opened.tabId };
            if (args.snapshot === false) return { code: 'navigated', tabId: opened.tabId };
            const ready = await waitFor(value => {
                if (value.session !== session || value.active !== opened.tabId) return undefined;
                return value.tabs.find(tab => tab.id === opened.tabId && ((tab.ready && tab.url) || tab.failed));
            }, signal, Math.min(3500, deadline - Date.now()));
            if (!valid()) return { code: 'expired' };
            if (!ready) return { code: 'loading', tabId: opened.tabId, url: args.url };
            if (ready.failed) return { code: 'load_failed', tabId: ready.id, url: ready.url || args.url };
            return { ...await run<Reply>({ type: 'observe', tabId: ready.id }), tabId: ready.id, url: ready.url };
        }
        const tab = state?.session === session && state.tabs.find(item => item.id === (args.tab_id || state?.active));
        if (!tab || tab.id !== state?.active) return observingCurrentTab ? { code: 'no_tab' } : unavailable;
        const tabId = tab.id;
        if (args.action === 'observe') {
            const ready = tab.loading && !tab.ready ? await waitFor(value => {
                if (value.session !== session || value.active !== tabId) return undefined;
                return value.tabs.find(item => item.id === tabId && (item.ready || item.failed));
            }, signal, Math.min(2200, deadline - Date.now())) : tab;
            if (!valid()) return { code: 'expired' };
            if (!ready) return { code: 'loading', tabId, url: tab.url };
            if (ready.failed) return { code: 'load_failed', tabId, url: ready.url };
            return { ...await run<Reply>({ type: 'observe', tabId, query: args.query }), tabId, url: ready.url };
        }
        if (args.action !== 'click' && args.action !== 'fill') return { code: 'error', error: tr("Неизвестная операция браузера.") };
        if (args.preview && args.preview !== tab.url) return { code: 'stale_element' };
        const version = state?.version ?? 0;
        const result = await run<Reply>(args.action === 'fill'
            ? { type: 'fill', tabId, element: args.element, text: args.text, submit: args.submit }
            : { type: 'click', tabId, element: args.element, preview: args.preview });
        if (result.code !== 'navigated' && result.code !== 'changed') return { ...result, tabId, url: tab.url };
        const ready = result.code === 'navigated' ? await waitFor(value => {
            if (value.session !== session || value.active !== tabId || value.version <= version) return undefined;
            return value.tabs.find(item => item.id === tabId && ((item.ready && (item.document !== tab.document || item.url !== tab.url)) || item.failed));
        }, signal, Math.min(2500, deadline - Date.now())) : tab;
        if (!valid()) return { code: 'expired' };
        if (!ready) return { ...result, tabId };
        if (ready.failed) return { code: 'load_failed', tabId, url: ready.url };
        return { ...await run<Reply>({ type: 'observe', tabId }), tabId, url: ready.url };
    } catch (error) {
        return { code: 'error', error: String(error).slice(0, 200) };
    } finally {
        signal.removeEventListener('abort', cancel);
    }
}
