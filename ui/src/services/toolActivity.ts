import type { LogEntry } from '../components/WorkspaceLogPanel';

export type ToolEventTag = { name: string; step?: number; phase: 'call' | 'result'; outcome?: string;
    errorCode?: string; clipped?: boolean; preview?: string; textOffset?: number } | { phase: 'terminal'; outcome: string } | { phase: 'thought' };
export type ToolStep = { key: string; name: string; args?: string; result?: string; outcome?: string;
    errorCode?: string; clipped?: boolean; historical?: boolean; textOffset?: number };
export type ToolTurn = { steps: ToolStep[]; terminal?: string; thoughts?: number[] };

// Index only the bounded local journal. Detail strings are shared, never serialized into chat history or prompts.
export function indexToolTurns(entries: readonly LogEntry[]): Map<string, ToolTurn> {
    const turns = new Map<string, ToolTurn>();
    for (const { id, taskId, tool } of entries) {
        if (!taskId || !tool) continue;
        let turn = turns.get(taskId);
        if (!turn) { turn = { steps: [] }; turns.set(taskId, turn); }
        if (tool.phase === 'thought') { (turn.thoughts ??= []).push(turn.steps.length); continue; }
        if (tool.phase === 'terminal') { turn.terminal = tool.outcome; continue; }
        const key = tool.step == null ? undefined : 'step:' + tool.step;
        if (tool.phase === 'call') {
            turn.steps.push({ key: key ?? 'row:' + id, name: tool.name, args: tool.preview, textOffset: tool.textOffset });
        } else {
            // Legacy runtimes do not number every call. Tools execute serially within one task.
            let step = turn.steps.find(s => !s.outcome && s.name === tool.name && (!key || s.key === key));
            if (!step) { step = { key: key ?? 'row:' + id, name: tool.name, textOffset: tool.textOffset }; turn.steps.push(step); }
            step.result = tool.preview; step.outcome = tool.outcome || 'unknown';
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
                errorCode: typeof r.error_code === 'string' ? r.error_code : undefined, historical: true,
                textOffset: typeof r.text_offset === 'number' ? r.text_offset : undefined });
        }
    }
    return steps.length ? steps : undefined;
}

type TurnPart = { kind: 'text' | 'tools'; start: number; end: number };

// Positions refer only to visible answer text, using JS string indices. Old or corrupt
// receipts have no trustworthy chronology: keep the original single group before the answer.
export function splitToolTurn(text: string, steps: readonly ToolStep[], uncertain = false): TurnPart[] {
    const parts: TurnPart[] = [];
    let last = 0;
    for (let i = 0; i < steps.length; i++) {
        const pos = steps[i].textOffset;
        if (uncertain || pos == null || !Number.isSafeInteger(pos) || pos < last || pos > text.length ||
            (pos > 0 && pos < text.length && /[\uD800-\uDBFF]/.test(text[pos - 1]) && /[\uDC00-\uDFFF]/.test(text[pos]))) {
            return [{kind: 'tools', start: 0, end: steps.length}, ...(text ? [{kind: 'text' as const, start: 0, end: text.length}] : [])];
        }
        if (text.slice(last, pos).trim()) parts.push({kind: 'text', start: last, end: pos});
        const prev = parts[parts.length - 1];
        if (prev?.kind === 'tools') prev.end = i + 1;
        else parts.push({kind: 'tools', start: i, end: i + 1});
        last = pos;
    }
    if (text.slice(last).trim()) parts.push({kind: 'text', start: last, end: text.length});
    return parts;
}

// Native receipts remain after a reconnect or journal eviction. Only overlay live details
// when the entire call sequence still matches; never associate output with the wrong call.
export function turnSteps(live?: ToolStep[], saved?: ToolStep[]): ToolStep[] {
    if (!saved?.length) return live ?? [];
    if (!live || live.length !== saved.length || saved.some((s, i) => s.name !== live[i].name ||
        (live[i].outcome && live[i].outcome !== s.outcome))) return saved;
    return saved.map((s, i) => ({...live[i], outcome: s.outcome, textOffset: s.textOffset ?? live[i].textOffset}));
}
