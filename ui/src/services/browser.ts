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

type Reply = { code: string; tabId?: string; url?: string; title?: string; text?: string; error?: string; document?: number; facts?: string; scroll?: [number,number]; refs?: {element:string;kind:string;label?:string;selected?:boolean;section?:string}[]; truncated?: boolean };
export type BrowserRequest = {
    request_id: string;
    session_id: string;
    deadline: number | null;
    args: { action: string; preview?: string; url?: string; tab_id?: string; element?: string; text?: string; query?: string; submit?: boolean; snapshot?: boolean; workflow?: boolean; expected_url?: string; direction?: 'up'|'down'; document?: number };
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

export function browserCommand<T>(session: string, command: { type: string } & Record<string, unknown>, permit?: { requestId: string; deadline: number; workflow?: boolean }) {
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

function waitFor<T>(check: (value: BrowserState) => T | undefined, signal: AbortSignal, ms?: number, lost?: (value: BrowserState) => boolean) {
    return new Promise<T | undefined>(resolve => {
        if (signal.aborted) { resolve(undefined); return; }
        let timer: ReturnType<typeof setTimeout> | undefined;
        const finish = (value?: T) => {
            clearTimeout(timer);
            listeners.delete(update);
            signal.removeEventListener('abort', abort);
            resolve(value);
        };
        const abort = () => finish();
        const update = (value: BrowserState) => {
            if (lost?.(value)) { finish(); return; }
            const result = check(value);
            if (result !== undefined) finish(result);
        };
        if (ms !== undefined) timer = setTimeout(finish, Math.max(0, ms));
        listeners.add(update);
        signal.addEventListener('abort', abort, { once: true });
        if (state) update(state);
    });
}

export async function executeBrowserRequest(request: BrowserRequest, signal: AbortSignal, reveal: () => void): Promise<Reply> {
    const { session_id: session, deadline, args } = request;
    const interactive = args.workflow === true && deadline === null;
    const valid = () => !signal.aborted && (interactive || (deadline !== null && Date.now() < deadline));
    const unavailable = { code: 'unavailable', error: tr("Откройте нужную вкладку в окне Vera.") };
    if (!valid()) return { code: 'expired' };
    const requestId = request.request_id;
    // The short native command permit is issued only when dispatching, never
    // while waiting for the site. No long-lived or refreshed navigation capability.
    const waitMs = (quick: number) => interactive ? undefined : Math.min(quick, (deadline ?? 0) - Date.now());
    const lost = (id: string) => (v: BrowserState) => interactive && (v.session !== session || !v.visible || v.active !== id || !v.tabs.some(t => t.id === id));
    const run = <T>(command: { type: string } & Record<string, unknown>) => {
        if (!valid()) return Promise.reject(new Error('Browser request cancelled'));
        return browserCommand<T>(session, command, { requestId, deadline: deadline ?? Date.now() + 12000, workflow: interactive });
    };
    // A redirect may start after DOM-ready but before the native read. Wait
    // for the active tab's actual next completion, then take one fresh snapshot.
    const observed = (reply: Reply, tab: BrowserTab): Reply => {
        if (args.workflow) {
            if (reply.code === 'ok' && (reply.document !== tab.document || reply.url !== tab.url))
                return {code:'stale_document',tabId:tab.id};
            return {...reply,tabId:tab.id};
        }
        return {...reply,tabId:tab.id,url:tab.url};
    };
    const readReady = async (ready: BrowserTab):Promise<Reply> => {
        let tab = ready;
        const read = () => run<Reply>({type:'observe',tabId:tab.id,workflow:args.workflow,document:args.workflow ? tab.document : undefined});
        let reply = await read();
        if (interactive && reply.code === 'loading') {
            const settled = await waitFor(s => s.session === session && s.active === tab.id ?
                s.tabs.find(t => t.id === tab.id && (t.failed || (t.ready && !t.loading && !!t.url))) : undefined,
                signal, undefined, lost(tab.id));
            if (!valid()) return {code:'expired'};
            if (!settled) return unavailable;
            if (settled.failed) return {code:'load_failed',tabId:settled.id,url:settled.url};
            tab=settled;reply=await read();
        }
        return observed(reply,tab);
    };
    const cancel = () => { void browserCommand(session, { type: 'cancel', requestId }).catch(() => {}); };
    signal.addEventListener('abort', cancel, { once: true });
    try {
        const observingCurrentTab = args.action === 'observe' && !args.tab_id;
        if (args.action === 'open' || observingCurrentTab) reveal();
        await layoutPending;
        const visible = await waitFor(value => value.session === session && value.visible ? true : undefined, signal, interactive ? 3000 : waitMs(3000));
        if (!valid()) return { code: 'expired' };
        if (!visible) return unavailable;
        if (args.action === 'open') {
            const opened = await run<(BrowserState & { tabId: string }) | Reply>({ type: 'open', url: args.url, workflow: args.workflow });
            if ('code' in opened) return opened;
            receive(opened);
            if (!args.url) return { code: 'opened', tabId: opened.tabId };
            if (args.snapshot === false) return { code: 'navigated', tabId: opened.tabId };
            const ready = await waitFor(value => {
                if (value.session !== session || value.active !== opened.tabId) return undefined;
                return value.tabs.find(tab => tab.id === opened.tabId && ((tab.ready && tab.url) || tab.failed));
            }, signal, waitMs(3500), lost(opened.tabId));
            if (!valid()) return { code: 'expired' };
            if (!ready) return interactive ? unavailable : { code: 'loading', tabId: opened.tabId, url: args.url };
            if (ready.failed) return { code: 'load_failed', tabId: ready.id, url: ready.url || args.url };
            return await readReady(ready);
        }
        const tab = state?.session === session && state.tabs.find(item => item.id === (args.tab_id || state?.active));
        if (!tab || tab.id !== state?.active) return observingCurrentTab ? { code: 'no_tab' } : unavailable;
        const tabId = tab.id;
        if (args.workflow && args.document !== undefined && tab.document !== args.document) return {code:"stale_document",tabId};
        if (args.action === 'observe') {
            const ready = tab.loading && !tab.ready ? await waitFor(value => {
                if (value.session !== session || value.active !== tabId) return undefined;
                return value.tabs.find(item => item.id === tabId && (item.ready || item.failed));
            }, signal, waitMs(2200), lost(tabId)) : tab;
            if (!valid()) return { code: 'expired' };
            if (!ready) return interactive ? unavailable : { code: 'loading', tabId, url: tab.url };
            if (ready.failed) return { code: 'load_failed', tabId, url: ready.url };
            return observed(await run<Reply>({ type: 'observe', tabId, query: args.query, workflow: args.workflow, document: args.document }),ready);
        }
        if (args.action === 'back' && args.workflow) {
            const previous = tab.document;
            const result = await run<Reply>({ type: 'agent-back', tabId, url: args.expected_url, document: args.document });
            if (result.code !== 'navigated') return {...result,tabId};
            const ready = await waitFor(value => value.session === session && value.active === tabId ? value.tabs.find(item => item.id === tabId && ((item.ready && (item.document !== previous || item.url !== tab.url)) || item.failed)) : undefined, signal, waitMs(3000), lost(tabId));
            if (!valid()) return {code:'expired'};
            if (!ready) return unavailable;
            if (ready.failed) return {code:'load_failed',tabId};
            if (ready.url !== args.expected_url) return {code:'stale_document',tabId};
            return await readReady(ready);
        }
        if (args.action === 'scroll' && interactive && args.document !== undefined) {
            const moved = await run<Reply>({ type:'scroll', tabId, direction:args.direction, document:args.document });
            if (moved.code !== 'changed') return {...moved,tabId};
            return observed(await run<Reply>({type:'observe',tabId,workflow:true,document:args.document}),tab);
        }
        if (args.action !== 'click' && args.action !== 'fill') return { code: 'error', error: tr("Неизвестная операция браузера.") };
        if (args.preview && args.preview !== tab.url) return { code: 'stale_element' };
        const version = state?.version ?? 0;
        const result = await run<Reply>(args.action === 'fill'
            ? { type: 'fill', tabId, element: args.element, text: args.text, submit: args.submit, workflow: args.workflow, document: args.document }
            : { type: 'click', tabId, element: args.element, preview: args.preview, workflow: args.workflow, document: args.document });
        if (result.code !== 'navigated' && result.code !== 'changed') return { ...result, tabId, url: tab.url };
        const ready = result.code === 'navigated' ? await waitFor(value => {
            if (value.session !== session || value.active !== tabId || value.version <= version) return undefined;
            return value.tabs.find(item => item.id === tabId && ((item.ready && (item.document !== tab.document || item.url !== tab.url)) || item.failed));
        }, signal, waitMs(2500), lost(tabId)) : tab;
        if (!valid()) return { code: 'expired' };
        if (!ready) return interactive ? unavailable : { ...result, tabId };
        if (ready.failed) return { code: 'load_failed', tabId, url: ready.url };
        return await readReady(ready);
    } catch (error) {
        return { code: 'error', error: String(error).slice(0, 200) };
    } finally {
        signal.removeEventListener('abort', cancel);
    }
}
