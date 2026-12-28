import { invoke } from '@tauri-apps/api/core';

export const compactCommands = { ru: '/сжать', en: '/compact' } as const;
const legacyCompact='/сжать-контекст';
export const isCompactCommand = (input: string) => [...Object.values(compactCommands),legacyCompact].some(command => command === input.trim().toLowerCase());

export function suggestCompact(input: string, preferred: keyof typeof compactCommands) {
    const query = input.toLowerCase();
    if (!query.startsWith('/') || /\s/u.test(query)) return null;
    return [compactCommands[preferred], compactCommands[preferred === 'ru' ? 'en' : 'ru'],legacyCompact].find(cmd => cmd.startsWith(query)) ?? null;
}

export const contextParts = ['instructions', 'tools', 'history', 'summary', 'current', 'evidence', 'attachments'] as const;
export type ContextPart = typeof contextParts[number];
export type PromptLayers = Record<'core'|'profile'|'skill'|'runtime'|'workflow'|'operation'|'rules'|'project', number>;
export type ContextReport = {
    layers?: PromptLayers;
    epoch: string; phase: string; model_name?: string; source: 'estimate' | 'usage';
    input_tokens: number; estimate: number; window: number | null; configured_window: number; context_mode?: string;
    window_source: string; answer_reserve: number; margin: number; input_budget: number;
    tool_reserve: number; truncated: boolean; parts: Record<ContextPart, number>;
    task_id?: string; step?: number;
};
export type Checkpoint = {
    id: string; previous_id: string | null; covers_through_id: number; partial: boolean;
    items: Array<{id: number; kind: string; quote: string}>;
    summary?:string;
};
export type ContextOccupancy = {
    epoch:string; model_name:string; source:'estimate'; used_tokens:number;
    window:number|null; configured_window:number; context_mode?:string; window_source:string; answer_reserve:number;
    margin:number; truncated:boolean; overflow:boolean; parts:Record<ContextPart,number>;
};
export type ContextState = { epoch: string; occupancy?: ContextOccupancy | null; report: ContextReport | null; checkpoint: Checkpoint | null };
export type RulePreview = {text:string; enabled:boolean; truncated:boolean};
export const projectRules = (workspace:string, accept?:string) =>
    invoke<RulePreview>('agent_session',{action:{type:'project_rules',workspace,accept}});
export type ContextOriginal = { id: number; role: string; text: string; truncated: boolean;
    receipts?: Array<{name: string; outcome: string; error_code?: string | null}> | null;
};
export type ContextEvent =
    | {type:'context_dirty';session_id:string}
    | { type: 'context_report'; session_id: string; task_id: string; step: number; report: ContextReport }
    | { type: 'context_notice'; session_id: string; task_id: string; epoch: string; status: string; message: string; checkpoint: Checkpoint | null };
const listeners = new Set<(ev: ContextEvent) => void>();

// This bus is fed only by the native agent channel, never by page DOM events or chat text.
export function deliverContextEvent(value: Record<string, any>) {
    if (typeof value.session_id !== 'string') return;
    // The durable conversation changed. Recompute the packed session estimate after
    // stored chat messages or completed local/model tasks, never on streaming chunks.
    if((value.type==='chat'&&Number.isSafeInteger(value.message_id))||
        (value.type==='task_status'&&['completed','failed','cancelled'].includes(value.state))){
        for(const listener of listeners)listener({type:'context_dirty',session_id:value.session_id});
        return;
    }
    if (value.type === 'context_report') {
        if (!value.report || typeof value.report.epoch !== 'string' || !Number.isSafeInteger(value.report.input_tokens)
            || value.report.input_tokens < 0 || !['usage', 'estimate'].includes(value.report.source)) return;
    } else if (value.type !== 'context_notice' || typeof value.message !== 'string' || typeof value.epoch !== 'string') return;
    for (const listener of listeners) listener(value as ContextEvent);
}
export function watchContext(fn: (ev: ContextEvent) => void) {
    listeners.add(fn);
    return () => { listeners.delete(fn); };
}
// Entering a folder establishes a new native history boundary. Preserve click order even
// when A → B → A switches faster than an IPC response; stale results are discarded by the view.
const scopeReads = new Map<string, Promise<void>>();
export function loadContext(sessionId: string|null, workspace: string) {
    if(!sessionId)return invoke<ContextState>('agent_session',{action:{type:'context_empty'}});
    const read = (scopeReads.get(sessionId) ?? Promise.resolve()).then(() =>
        invoke<ContextState>('agent_session', {action: { type: 'context_state', session_id: sessionId, workspace: workspace || null }}));
    const tail = read.then(() => {}, () => {});
    scopeReads.set(sessionId, tail);
    void tail.then(() => { if (scopeReads.get(sessionId) === tail) scopeReads.delete(sessionId); });
    return read;
}
export type DraftPreview = {epoch: string; estimate: number | null; window: number | null; overflow: boolean; source: 'estimate'};
export function previewContext(sessionId: string, epoch: string, text: string) {
    return invoke<DraftPreview>('agent_session', {action: { type: 'context_preview', session_id: sessionId, epoch, text }});
}
export function loadContextOriginal(sessionId: string, epoch: string, id: number) {
    return invoke<ContextOriginal>('agent_session', {action: { type: 'context_original', session_id: sessionId, epoch, message_id: id }});
}
export function rollbackContext(sessionId: string, epoch: string, checkpointId: string) {
    return invoke<ContextState>('agent_session', {action: { type: 'context_rollback', session_id: sessionId, epoch, checkpoint_id: checkpointId }});
}
