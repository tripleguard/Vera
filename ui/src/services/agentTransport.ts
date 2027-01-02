import { tr } from "./i18n";
import { deliverContextEvent } from './sessionContext';
import { Channel, invoke } from '@tauri-apps/api/core';
export interface AgentConnection {
    readonly connected: boolean;
    send(message: Record<string, any>): void | Promise<unknown>;
}

interface AgentHandlers {
    onOpen(connection: AgentConnection): void;
    onMessage(data: Record<string, any>): void;
    onError(): void;
    onClose(): void;
}

const api = 'https://vera.invalid';
export const WORKSPACE_DIRECTORY_STORAGE_KEY = 'vera_workspace_directory';
let rustModel: string | undefined;

export function configureRustChat(model: string | undefined): void {
    rustModel = model;
}

const runtime = () => ({ model_name: rustModel });
const describeError = (error: unknown) => error instanceof Error ? error.message : String(error);

export type AttachmentRef = { attachmentId: string; sessionId: string };

export async function attachmentImage(attachment: AttachmentRef, full = false): Promise<string> {
    return invoke('agent_profile', { action: {
        type: 'attachment_preview', session_id: attachment.sessionId, attachment_id: attachment.attachmentId, full,
    } });
}

export async function veraFetch(input: RequestInfo, init: RequestInit = {}): Promise<Response> {
    const url = new URL(input instanceof Request ? input.url : input, api);
    if (url.origin !== api) return Response.json({ error: tr("Адрес не относится к Vera") }, { status: 400 });
    const method = init.method ?? (input instanceof Request ? input.method : 'GET');
    if (method === 'GET' && url.pathname === '/api/runtime-info') return Response.json(runtime());
    if (url.pathname === '/api/llama-device' || url.pathname === '/api/llama-update' || url.pathname === '/api/llama-update/install') {
        try {
            let action: Record<string, unknown>;
            const cuda = url.searchParams.get('engine') === 'cuda';
            if (method === 'GET' && url.pathname === '/api/llama-device') {
                action = { type: 'runtime_status' };
            } else if (method === 'GET' && url.pathname === '/api/llama-update') {
                action = { type: 'runtime_release', cuda };
            } else if (method === 'POST' && url.pathname.endsWith('/install') && typeof init.body === 'string') {
                action = { type: 'install_runtime_release', cuda, tag: JSON.parse(init.body).tag };
            } else return Response.json({ error: tr("Неподдерживаемая операция обновления") }, { status: 405 });
            return Response.json(await invoke('agent_task', { action }));
        } catch (error) {
            return Response.json({ status: 'error', error: describeError(error) }, { status: 400 });
        }
    }
    if (url.pathname === '/api/memory' || url.pathname.startsWith('/api/memory/')) {
        try {
            const parts = url.pathname.match(/^\/api\/memory\/(profile|facts)\/([^/]+)$/);
            let operation: Record<string, unknown>;
            if (method === 'GET' && url.pathname === '/api/memory') {
                operation = { action: 'read' };
            } else if (parts && (method === 'PATCH' || method === 'DELETE')) {
                const id = decodeURIComponent(parts[2]);
                const body = method === 'PATCH' && typeof init.body === 'string' ? JSON.parse(init.body) : {};
                operation = parts[1] === 'profile'
                    ? { action: method === 'PATCH' ? 'set_profile' : 'delete_profile', key: id, value: body.value }
                    : { action: method === 'PATCH' ? 'update_fact' : 'delete_fact', id, pinned: body.pinned, category: body.category, text: body.text };
            } else {
                return Response.json({ error: tr("Неподдерживаемая операция памяти") }, { status: 405 });
            }
            return Response.json(await invoke('agent_profile', { action: { type: 'memory', operation } }));
        } catch (error) {
            const message = describeError(error);
            return Response.json({ error: message }, { status: /не найден/u.test(message) ? 404 : 400 });
        }
    }
    if (method === 'GET' && (url.pathname === '/api/image-options' || url.pathname === '/api/skills')) {
        try {
            const type = url.pathname.endsWith('/skills') ? 'skills' : 'image_options';
            return Response.json(await invoke('agent_profile', { action: { type } }));
        } catch (error) {
            return Response.json({ error: describeError(error) }, { status: 400 });
        }
    }
    if (method === 'POST' && url.pathname === '/api/upload') {
        try {
            if (!(init.body instanceof FormData)) throw new Error(tr("Ожидается вложение."));
            const file = init.body.get('file');
            if (!(file instanceof File) || file.size === 0 || file.size > 20 * 1024 * 1024) {
                throw new Error(tr("Поддерживаются непустые вложения до 20 МиБ."));
            }
            const name = new TextEncoder().encode(file.name);
            if (!name.length || name.length > 512) throw new Error(tr("Укажите допустимое имя файла."));
            const headers = new Headers({ 'x-vera-name': btoa(String.fromCharCode(...name)) });
            const mode = init.body.get('image_mode');
            if (typeof mode === 'string' && mode !== 'default') headers.set('x-vera-image-mode', mode);
            const bytes = await file.arrayBuffer();
            init.signal?.throwIfAborted();
            return Response.json(await invoke('agent_upload', bytes, { headers }));
        } catch (error) {
            init.signal?.throwIfAborted();
            return Response.json({ error: describeError(error) }, { status: 422 });
        }
    }
    if (url.pathname.startsWith('/api/audio/')) {
        try {
            const audioTest = url.pathname === '/api/audio/test-input' || url.pathname === '/api/audio/test-output';
            if ((url.pathname === '/api/audio/devices' && method === 'GET') || (audioTest && method === 'POST')) {
                const action = { type: 'voice_inspect', probe: audioTest, output: url.pathname.endsWith('test-output') };
                return Response.json(await invoke('agent_task', { action }));
            }
            if (url.pathname === '/api/audio/device' && method === 'POST' && typeof init.body === 'string') {
                const body = JSON.parse(init.body);
                if (body.kind === 'input' || body.kind === 'output') {
                    return Response.json(await invoke('agent_profile', {
                        action: { type: 'update_audio_device', device: body.device, output: body.kind === 'output' },
                    }));
                }
            }
            return Response.json({ error: tr("Действие доступно в обычном режиме Vera") }, { status: 501 });
        } catch (error) {
            return Response.json({ error: describeError(error) }, { status: 400 });
        }
    }
    if (url.pathname === '/api/heartbeat-tasks') {
        try {
            let action: Record<string, unknown>;
            if (method === 'GET') action = { type: 'heartbeat' };
            else if (method === 'POST' && typeof init.body === 'string') {
                const payload = JSON.parse(init.body);
                action = { type: 'save_heartbeat', tasks: Array.isArray(payload) ? payload : payload.tasks };
            } else return Response.json({ error: tr("Неподдерживаемая операция расписания") }, { status: 405 });
            const tasks = await invoke('agent_profile', { action });
            return Response.json(tasks);
        } catch (error) {
            return Response.json({ error: describeError(error) }, { status: 400 });
        }
    }

    if (url.pathname === '/api/config' || url.pathname === '/api/system-prompt') {
        const prompt = url.pathname.endsWith('/system-prompt');
        try {
            init.signal?.throwIfAborted();
            let action: Record<string, unknown>;
            if (method === 'GET') action = { type: prompt ? 'prompt' : 'config' };
            else if (method === 'POST' && typeof init.body === 'string') {
                const body = JSON.parse(init.body);
                action = prompt ? { type: 'save_prompt', content: body.content }
                    : { type: 'update_model', patch: body.model, voice: {
                        enabled: body.audio?.voice_enabled,
                        performance_mode: body.ui?.performance_mode,
                        wake_enabled: body.audio?.wake_enabled,
                        activation_word: body.activation_word,
                        silence_timeout: body.silence_timeout,
                        tts: body.tts,
                    }, image_mode: body.attachments?.image_mode };
            } else return Response.json({ error: tr("Неподдерживаемая операция настроек") }, { status: 405 });
            const result = await invoke('agent_profile', { action });
            init.signal?.throwIfAborted();
            return Response.json(result);
        } catch (error) {
            init.signal?.throwIfAborted();
            return Response.json({ error: describeError(error) }, { status: 400 });
        }
    }

    const parts = url.pathname.match(/^\/api\/sessions(?:\/([^/]+)(\/messages)?)?$/);
    if (!parts) return Response.json({ error: tr("Действие доступно в обычном режиме Vera") }, { status: 501 });
    const id = parts[1] && decodeURIComponent(parts[1]);
    let action: Record<string, unknown>;
    if (method === 'GET' && !id) {
        action = { type: 'list', archived: url.searchParams.get('archived') === 'true', query: url.searchParams.get('q') ?? '' };
        const cursor = url.searchParams.get('cursor');
        if (cursor) {
            try {
                const key = JSON.parse(cursor);
                if (!Array.isArray(key) || key.length !== 3 || typeof key[0] !== 'boolean'
                    || typeof key[1] !== 'string' || !Number.isFinite(Number(key[1])) || typeof key[2] !== 'string')
                    throw new Error();
                action.cursor = key;
            } catch {
                return Response.json({ error: tr("Некорректный курсор истории") }, { status: 400 });
            }
        }
    } else if (method === 'POST' && !id) {
        action = { type: 'create' };
    } else if (method === 'GET' && id && parts[2]) {
        const value = url.searchParams.get('before_id');
        const before = value === null ? null : Number(value);
        if (before !== null && (!Number.isSafeInteger(before) || before <= 0)) {
            return Response.json({ error: tr("Некорректный курсор истории") }, { status: 400 });
        }
        action = { type: 'messages', session_id: id, before_id: before };
    } else if (method === 'GET' && id) {
        action = { type: 'get', session_id: id };
    } else if (method === 'PATCH' && id && !parts[2] && typeof init.body === 'string') {
        action = { type: 'update', session_id: id, patch: JSON.parse(init.body) };
    } else if (method === 'DELETE' && id && !parts[2]) {
        action = { type: 'delete', session_id: id };
    } else {
        return Response.json({ error: tr("Неподдерживаемая операция сессии") }, { status: 405 });
    }
    try {
        init.signal?.throwIfAborted();
        const result = await invoke('agent_session', { action });
        init.signal?.throwIfAborted();
        return Response.json(result, { status: action.type === 'create' ? 201 : 200 });
    } catch (error) {
        init.signal?.throwIfAborted();
        return Response.json({ error: describeError(error) }, { status: 400 });
    }
}

type Delivery = { type: 'snapshot'; data: unknown[] } | { type: 'event'; data: unknown } | { type: 'reconnect' };

export function connectAgent(handlers: AgentHandlers, reconnectMs: number): () => void {
    let stopped = false;
    let retry: number | undefined;
    let disconnect: (() => void) | undefined;
    const connect = () => {
        if (stopped) return;
        const [id] = crypto.getRandomValues(new Uint32Array(1));
        let current = true;
        let opened = false;
        let voiceCommands = Promise.resolve();
        const unwatch = () => { void invoke('agent_unwatch', { id }).catch(() => undefined); };
        const deliver = (data: unknown) => {
            if (data && typeof data === 'object' && 'type' in data && data.type === 'runtime_info'
                && 'model_name' in data && typeof data.model_name === 'string') rustModel = data.model_name;
            if (current && data && typeof data === 'object') {
                if ('type' in data && (data.type === 'context_report' || data.type === 'context_notice')) deliverContextEvent(data);
                else {
                    if('type' in data&&(data.type==='chat'||data.type==='task_status'))deliverContextEvent(data);
                    handlers.onMessage(data);
                }
            }
        };
        const connection: AgentConnection = {
            get connected() { return current && opened; },
            send(message) {
                if (!current || !opened) return;
                if (['voice_start', 'voice_stop', 'voice_play', 'voice_stop_speech', 'voice_target'].includes(message.type)) {
                    const { type, session_id, message_id } = message;
                    const action: Record<string, unknown> = { type, owner: id };
                    if (type === 'voice_start' || type === 'voice_target') {
                        action.session_id = session_id;
                        action.workspace = localStorage.getItem(WORKSPACE_DIRECTORY_STORAGE_KEY) || undefined;
                    } else if (type === 'voice_play') {
                        action.session_id = session_id;
                        action.message_id = message_id;
                    }
                    voiceCommands = voiceCommands.then(async () => {
                        if (current) await invoke('agent_task', { action });
                    }).catch(error => deliver({
                        type: 'voice_notice', session_id, text: describeError(error),
                    }));
                    return;
                }
                if (message.type === 'browser_reply') {
                    const { request_id, reply } = message;
                    const rawRefs: unknown[] = Array.isArray(reply.refs) ? reply.refs : [];
                    let truncated = reply.truncated === true || rawRefs.length > 22;
                    const refs = rawRefs.slice(0,22).filter((value): value is {element:string;kind:string;label?:unknown;section?:unknown;selected?:unknown} => {
                        if (typeof value !== "object" || value === null) return false;
                        const ref = value as {element?:unknown;kind?:unknown};
                        return typeof ref.element === "string" && /^[A-Za-z0-9-]{1,24}$/.test(ref.element)
                            && typeof ref.kind === "string" && ["link","search","disclosure","tab"].includes(ref.kind);
                    }).map(r => {
                        // Never turn a clipped accessible name into an exact locator.
                        const boundedName = (value:unknown) => typeof value === "string" && value.length > 0 && value.length <= 100
                            && !/[\u0000-\u001f\u007f-\u009f]/.test(value) ? value : undefined;
                        const label=boundedName(r.label), section=boundedName(r.section);
                        if ((r.label !== undefined && label === undefined) || (r.section !== undefined && section === undefined)) truncated = true;
                        return {element:r.element, kind:r.kind, label, section, selected:r.kind === "tab" && r.selected === true};
                    });
                    truncated ||= refs.length !== rawRefs.length || (typeof reply.facts === "string" && reply.facts.length > 1050);
                    void invoke('agent_task', { action: { type: 'browser_reply', owner: id, request_id, reply: {
                        code: reply.code, tabId: reply.tabId, title: reply.title, url: reply.url,
                        text: reply.text, error: reply.error,
                        document: Number.isSafeInteger(reply.document) && reply.document >= 0 ? reply.document : undefined,
                        refs, truncated,
                        scroll: Array.isArray(reply.scroll) && reply.scroll.length === 2
                            && reply.scroll.every((n: unknown) => typeof n === 'number' && Number.isSafeInteger(n) && n >= 0 && n <= 0xffffffff)
                            ? reply.scroll : undefined,
                        facts: typeof reply.facts === "string" ? reply.facts.slice(0,1050) : undefined,
                    } } }).catch(error => console.warn(tr("Ответ встроенного браузера не принят."), error));
                    return;
                }
                if (message.type !== 'command' && message.type !== 'cancel') return;
                const { task_id, session_id, text, attachment_id } = message;
                const cancelling = message.type === 'cancel';
                const action = cancelling ? { type: 'cancel', task_id } : {
                    type: 'submit', task_id, session_id, text,
                    attachment_id: attachment_id || undefined,
                    thinking_level: message.thinking_level,
                    workspace: localStorage.getItem(WORKSPACE_DIRECTORY_STORAGE_KEY) || undefined,
                };
                const request = invoke('agent_task', { action });
                void request.catch(error => deliver(cancelling ? { type: 'cancel_rejected', task_id } : {
                    type: 'task_status', task_id, session_id, state: 'failed', reason: describeError(error),
                }));
                // Rewind drafts only settle after native admission, not on an optimistic click.
                return request;
            },
        };
        disconnect = () => { current = false; unwatch(); };
        const reconnect = () => {
            if (!current) return;
            disconnect?.();
            handlers.onClose?.();
            if (!stopped) retry = window.setTimeout(connect, reconnectMs);
        };
        const output = new Channel<Delivery>(delivery => {
            if (!current) return;
            if (delivery.type === 'snapshot') {
                opened = true;
                handlers.onOpen(connection);
                deliver({ type: 'runtime_info', ...runtime() });
                delivery.data.forEach(deliver);
            } else if (delivery.type === 'event') deliver(delivery.data);
            else reconnect();
        });
        void invoke('agent_watch', { id, output }).then(() => {
            if (!current) unwatch();
        }).catch(() => {
            if (!current) return;
            handlers.onError?.();
            reconnect();
        });
    };
    connect();
    return () => {
        stopped = true;
        window.clearTimeout(retry);
        disconnect?.();
    };
}
