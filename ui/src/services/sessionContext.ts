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
    fragments?: ContextFragment[];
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
export type AutoCompaction = {
    enabled:boolean;threshold_tokens:number|null;threshold_percent:number|null;
    remaining_tokens:number|null;remaining_percent:number|null;reached:boolean;eligible:boolean|null;retry_after_seconds?:number|null;
    status:'disabled'|'unknown_window'|'no_capacity'|'not_enough_history'|'cooldown'|'awaiting_history'|'rewind'|'busy'|'ready'|'pending'|'unavailable';
};
export type ContextOccupancy = {
    auto_compaction?:AutoCompaction;
    preview?:ContextFragment[];
    epoch:string; model_name:string; source:'estimate'; used_tokens:number;
    window:number|null; configured_window:number; context_mode?:string; window_source:string; answer_reserve:number;
    margin:number; truncated:boolean; overflow:boolean; parts:Record<ContextPart,number>;
};
export type ContextState = { epoch: string; occupancy?: ContextOccupancy | null; report: ContextReport | null; checkpoint: Checkpoint | null };
export type RulePreview = {text:string; enabled:boolean; truncated:boolean};
export const projectRules = (workspace:string, accept?:string) =>
    invoke<RulePreview>('agent_session',{action:{type:'project_rules',workspace,accept}});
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
            || value.report.input_tokens < 0 || !['usage', 'estimate'].includes(value.report.source) ||
            typeof value.task_id !== 'string' || !value.task_id || !Number.isSafeInteger(value.step) || value.step < 0) return;
        // The native event keeps the snapshot identity in its envelope; the
        // persisted context_state report embeds it. Normalize both paths.
        const report:ContextReport={...value.report,task_id:value.task_id,step:value.step};
        for (const listener of listeners)listener({type:'context_report',session_id:value.session_id,task_id:value.task_id,step:value.step,report});
        return;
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
export function rollbackContext(sessionId: string, epoch: string, checkpointId: string) {
    return invoke<ContextState>('agent_session', {action: { type: 'context_rollback', session_id: sessionId, epoch, checkpoint_id: checkpointId }});
}

export type ContextGroup = 'system' | 'tools' | 'messages';
export type ContextFragment = { id:string; group:ContextGroup; kind:string; role:string; source:string; tokens:number; truncated:boolean; available:boolean };
export type ContextRaw = {text:string; truncated:boolean};
export const loadContextRaw = (session:string, workspace:string, report:ContextReport, id:string) =>
    invoke<ContextRaw|null>('agent_session',{action:{type:'context_raw',session_id:session,workspace:workspace||null,
        epoch:report.epoch,task_id:report.task_id,step:report.step,id}});

export const loadContextSourcePreview=(session:string|null,workspace:string,epoch:string,id:string) =>
    invoke<ContextRaw|null>('agent_session',{action:{type:'context_source_preview',session_id:session,workspace:workspace||null,epoch,id}});
