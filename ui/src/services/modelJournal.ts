import type { LogEntry } from '../components/WorkspaceLogPanel';

// Volatile, per-window diagnostics. Raw request payloads and tool schemas never enter this buffer.
const DETAIL_LIMIT = 32_768;
const JOURNAL_LIMIT = 512 * 1024; // UTF-16 code units; all sessions share the same limit.
const ROW_LIMIT = 300;
function clipped(text: string): string {
    if (text.length <= DETAIL_LIMIT) return text;
    let end = DETAIL_LIMIT - 1;
    if (/[\uD800-\uDBFF]/.test(text[end - 1])) end--;
    return text.slice(0, end) + '…';
}
export function diagnosticText(value?: string): string | undefined {
    if (!value) return undefined;
    // Mask recognizable credential assignments, not arbitrary conversation words.
    return clipped(value)
        .replace(/(\bBearer\s+)[A-Za-z0-9._~+/=-]+/gi, '$1[redacted]')
        .replace(/((?:["']?(?:api[_-]?key|access[_-]?token|password|client[_-]?secret)["']?\s*[:=]\s*))("[^"\n]*"|'[^'\n]*'|[^\s,;}]+)/gi, '$1[redacted]');
}
export function toolSummary(args: Record<string, unknown> | undefined) {
    const counts: Record<string, number> = {};
    for (const key of ['fields','items','sheets','changes','files','slides']) {
        const value = args?.[key];
        if (typeof value === 'number' && Number.isSafeInteger(value) && value >= 0) counts[key] = value;
    }
    counts.fields ??= Object.keys(args ?? {}).length;
    return JSON.stringify(counts);
}

export function chatCommand(name: string, args?: Record<string, unknown>) {
    if (name==='browser' && typeof args?.action==='string' && ['open','observe','back','click','search','fill','scroll'].includes(args.action)) {
        return args.action==='scroll' && (args.direction==='up'||args.direction==='down') ? 'scroll:'+args.direction : args.action;
    }
    if (['read_document','project_write','read_text_file'].includes(name)) {
        return typeof args?.filename==='string' && !/[\\/\r\n]/.test(args.filename) ? diagnosticText(args.filename.slice(0,160)) : undefined;
    }
    if (!['shell','bash','powershell','project_terminal','run_code'].includes(name)) return;
    const command = typeof args?.command === 'string' ? diagnosticText(args.command) : undefined;
    const script = typeof args?.script === 'string' ? diagnosticText(args.script) : undefined;
    return [command,script].filter(Boolean).join('\n') || undefined;
}

export function addEntry(previous: LogEntry[], entry: LogEntry): LogEntry[] {
    const rows = [...previous.slice(1 - ROW_LIMIT), entry];
    let size = 0;
    for (let i = rows.length - 1; i >= 0; i--) {
        const tool = rows[i].tool;
        size += rows[i].text.length + (rows[i].detail?.length || 0)
            + (tool && (tool.phase === 'call' || tool.phase === 'result') ? tool.preview?.length ?? 0 : 0);
        if (size > JOURNAL_LIMIT) return rows.slice(i + 1);
    }
    return rows;
}

// Keep SSE fragments off React's render path; flush once before a tool, final result or stop.
export class TurnLogBuffer {
    private readonly parts = new Map<string, {session: string; text: string}>();
    private key(session: string, task: string): string { return JSON.stringify([session, task]); }
    add(session: string, task: string, text: string): void {
        if (!session || !task || !text) return;
        const key = this.key(session, task);
        const current = this.parts.get(key);
        if (!current && this.parts.size >= 16) this.parts.delete(this.parts.keys().next().value!);
        if (!current) this.parts.set(key, {session, text: clipped(text)});
        else if (current.text.length < DETAIL_LIMIT) current.text = clipped(current.text + text);
    }
    take(session: string, task: string): string | undefined {
        const key = this.key(session, task), value = this.parts.get(key);
        this.parts.delete(key);
        return value?.text.trim() || undefined;
    }
    clear(session?: string | null): void {
        if (session === undefined) { this.parts.clear(); return; }
        for (const [k,v] of this.parts) if (v.session === session) this.parts.delete(k);
    }
}
