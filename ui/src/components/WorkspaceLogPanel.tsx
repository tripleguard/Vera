import { tr } from "../services/i18n";
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { motion } from 'framer-motion';

import type { ToolEventTag } from '../services/toolActivity';

export interface LogEntry {
    tool?: ToolEventTag;
    id: number;
    time: string;
    level: 'info' | 'success' | 'error';
    text: string;
    detail?: string;
    sessionId?: string | null;
    taskId?: string;
}

export function WorkspaceLogPanel({ entries, onClear, reduceMotion }: {
    entries: LogEntry[];
    onClear: () => void;
    reduceMotion: boolean;
}) {
    const list = useRef<HTMLDivElement>(null);
    const followEnd = useRef(true);
    const [feedback, setFeedback] = useState('');

    useLayoutEffect(() => {
        const node = list.current;
        if (!node || !followEnd.current) return;
        const selection = window.getSelection();
        if (selection && !selection.isCollapsed && node.contains(selection.anchorNode)) return;
        node.scrollTop = node.scrollHeight;
    }, [entries]);

    useEffect(() => {
        if (!feedback) return;
        const timer = window.setTimeout(() => setFeedback(''), 3000);
        return () => window.clearTimeout(timer);
    }, [feedback]);

    function selectEntries() {
        const node = list.current;
        const selection = window.getSelection();
        if (!node || !selection) return;
        node.focus({ preventScroll: true });
        const range = document.createRange();
        range.selectNodeContents(node);
        selection.removeAllRanges();
        selection.addRange(range);
    }

    async function copyAll() {
        // Only copy the displayed, bounded log buffer; never read the clipboard.
        const text = entries.map(({ time, text, detail }) =>
            `${time} ${text}${detail ? '\n' + detail : ''}`).join('\n');
        if (!text) return;
        try {
            await navigator.clipboard.writeText(text);
            setFeedback(tr("Скопировано"));
        } catch {
            // Clipboard permission may be disabled in WebView2. Keep native copy usable.
            selectEntries();
            setFeedback(tr("Выделено: Ctrl+C"));
        }
    }

    return (
        <motion.div className="vera-workspace-log-panel"
            initial={reduceMotion ? false : { opacity: 0, y: 8, height: 0 }}
            animate={{ opacity: 1, y: 0, height: 210 }}
            exit={{ opacity: 0, y: 8, height: 0 }}>
            <div className="vera-workspace-log-header">
                <span>{tr("Логи")}</span>
                <div className="vera-workspace-log-actions">
                    <span role="status">{feedback}</span>
                    <button type="button" disabled={!entries.length} onClick={() => void copyAll()}
                        aria-label={tr("Скопировать все логи")} title={tr("Скопировать все логи")}>{tr("Копировать")}</button>
                    <button type="button" onClick={() => { setFeedback(''); followEnd.current = true; onClear(); }}>{tr("Очистить")}</button>
                </div>
            </div>
            <div className="vera-workspace-log-list" aria-label={tr("Записи журнала")} role="region" tabIndex={0} ref={list}
                onScroll={event => {
                    const el = event.currentTarget;
                    followEnd.current = el.scrollHeight - el.scrollTop - el.clientHeight <= 3;
                }}
                onKeyDown={event => {
                    if ((event.ctrlKey || event.metaKey) && !event.altKey && !event.shiftKey && event.code === 'KeyA') {
                        event.preventDefault();
                        selectEntries();
                    }
                }}>
                {entries.length === 0 && <div className="vera-workspace-log-empty">{tr("Событий пока нет")}</div>}
                {entries.map(entry => (
                    <div key={entry.id} className={`vera-workspace-log-entry ${entry.level}`}>
                        <time>{entry.time}</time>
                        <div>
                            <div className="vera-workspace-log-message">{entry.text}</div>
                            {entry.detail && <pre>{entry.detail}</pre>}
                        </div>
                    </div>
                ))}
            </div>
        </motion.div>
    );
}
