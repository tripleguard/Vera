import type { LogEntry } from '../components/WorkspaceLogPanel';

export type ToolEventTag = { name: string; step?: number; phase: 'call' | 'result'; outcome?: string;
    errorCode?: string; clipped?: boolean } | { phase: 'terminal'; outcome: string };
export type ToolStep = { key: string; name: string; args?: string; result?: string; outcome?: string;
    errorCode?: string; clipped?: boolean; historical?: boolean };
export type ToolTurn = { steps: ToolStep[]; terminal?: string };

// Index only the bounded local journal. Detail strings are shared, never serialized into chat history or prompts.
export function indexToolTurns(entries: readonly LogEntry[]): Map<string, ToolTurn> {
    const turns = new Map<string, ToolTurn>();
    for (const { id, taskId, tool, detail } of entries) {
        if (!taskId || !tool) continue;
        let turn = turns.get(taskId);
        if (!turn) { turn = { steps: [] }; turns.set(taskId, turn); }
        if (tool.phase === 'terminal') { turn.terminal = tool.outcome; continue; }
        const key = tool.step == null ? undefined : 'step:' + tool.step;
        if (tool.phase === 'call') {
            turn.steps.push({ key: key ?? 'row:' + id, name: tool.name, args: detail });
        } else {
            // Legacy runtimes do not number every call. Tools execute serially within one task.
            let step = turn.steps.find(s => !s.outcome && s.name === tool.name && (!key || s.key === key));
            if (!step) { step = { key: key ?? 'row:' + id, name: tool.name }; turn.steps.push(step); }
            step.result = detail; step.outcome = tool.outcome || 'unknown';
            step.errorCode = tool.errorCode; step.clipped = tool.clipped;
        }
    }
    return turns;
}

// The database intentionally stores only receipts, not arguments or process output.
export function readToolReceipts(value: unknown): ToolStep[] | undefined {
    if (!Array.isArray(value)) return;
    const steps: ToolStep[] = [];
    for (const r of value.slice(0, 64)) {
        if (r && typeof r.name === 'string' && typeof r.outcome === 'string') {
            steps.push({ key: 'receipt:' + steps.length, name: r.name, outcome: r.outcome,
                errorCode: typeof r.error_code === 'string' ? r.error_code : undefined, historical: true });
        }
    }
    return steps.length ? steps : undefined;
}
