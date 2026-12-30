import { tr, fmt } from "../services/i18n";
import { workspaceFolderError } from '../services/workspaceFolderErrors';
import { useEffect, useRef, useState } from 'react';
import { Terminal } from '@xterm/xterm';
import { FitAddon } from '@xterm/addon-fit';
import '@xterm/xterm/css/xterm.css';

export type TerminalOpenRequest = { id: string; done(ready: boolean): void };

export default function WorkspaceTerminal({ active, shown, request }: { active: boolean; shown: boolean; request: TerminalOpenRequest | null }) {
    const hostRef = useRef<HTMLDivElement>(null);
    const terminalRef = useRef<Terminal | null>(null);
    const fitRef = useRef<(() => void) | null>(null);
    const activeRef = useRef(active);
    activeRef.current = active;
    const [generation, setGeneration] = useState(0);
    const blockedRef = useRef(false);
    const [inputError, setInputError] = useState(false);
    const [clearing, setClearing] = useState(false);
    const [clearError, setClearError] = useState(false);
    const [phase, setPhase] = useState<'starting' | 'running' | 'exited' | 'error'>('starting');

    useEffect(() => {
        const host = hostRef.current;
        if (!host) return;
        const desktop = window.veraDesktop;
        let disposed = false;
        let started = false;
        let frame = 0;
        const term = new Terminal({
            fontFamily: '"Cascadia Mono", Consolas, monospace',
            fontSize: 12,
            lineHeight: 1.25,
            cursorBlink: true,
            scrollback: 2000,
            screenReaderMode: true,
        });
        const fitAddon = new FitAddon();
        term.loadAddon(fitAddon);
        terminalRef.current = term;
        term.open(host);
        host.querySelector('textarea')?.setAttribute('aria-label', tr("Терминал CMD"));
        const applyTheme = () => {
            const css = getComputedStyle(document.documentElement);
            const color = (name: string) => css.getPropertyValue(name).trim();
            term.options.theme = {
                background: color('--vera-workspace-main-bg'),
                foreground: color('--vera-workspace-title'),
                cursor: color('--vera-workspace-accent'),
                selectionBackground: color('--vera-workspace-active'),
            };
        };
        const fit = () => {
            if (disposed || !activeRef.current || host.clientWidth === 0 || host.clientHeight === 0) return;
            fitAddon.fit();
            if (started) desktop?.send('terminal-resize', { cols: term.cols, rows: term.rows });
        };
        fitRef.current = fit;
        const scheduleFit = () => {
            cancelAnimationFrame(frame);
            frame = requestAnimationFrame(fit);
        };
        const observer = new ResizeObserver(scheduleFit);
        observer.observe(host);
        const themeObserver = new MutationObserver(applyTheme);
        themeObserver.observe(document.documentElement, { attributes: true, attributeFilter: ['data-vera-theme'] });
        applyTheme();
        fit();
        setClearing(false);
        setClearError(false);
        let ended = false;
        const onTerminalEvent = (event: VeraTerminalEvent) => {
            if (disposed) return;
            if (event.type === 'cleared') {
                if (ended) return;
                // Queue the viewport change behind prior output on this session's channel.
                term.write('', () => {
                    if (disposed || ended) return;
                    if (event.value) term.clear();
                    setClearError(!event.value);
                    setClearing(false);
                    term.focus();
                });
                return;
            }
            if (event.type === 'output') {
                term.write(event.value, () => {
                    if (!disposed) desktop?.send('terminal-ack', event.value.length);
                });
                return;
            }
            ended = true;
            setClearing(false);
            started = false;
            setPhase('exited');
            term.writeln(fmt("\r\n[CMD завершён: {0}]", [event.value]));
        };
        const encoder = new TextEncoder();
        const limit = 64 * 1024;
        let pending = '';
        let pendingBytes = 0;
        let sending = false;
        const drain = async () => {
            if (sending || !desktop) return;
            sending = true;
            try {
                while (pending && started && !disposed) {
                    const chunk = pending;
                    pending = '';
                    pendingBytes = 0;
                    while (started && !disposed) {
                        try {
                            await desktop.invoke('terminal-input', chunk);
                            break;
                        } catch (error) {
                            // Only a full queue explicitly guarantees no bytes were accepted.
                            if (error !== 'terminal_busy') {
                                pending = '';
                                pendingBytes = 0;
                                if (!disposed) { blockedRef.current = true; setInputError(true); }
                                return;
                            }
                            await new Promise(resolve => setTimeout(resolve, 16));
                        }
                    }
                }
            } finally { sending = false; }
        };
        blockedRef.current = false;
        setInputError(false);
        const input = term.onData(data => {
            if (!started || disposed || blockedRef.current) return;
            const size = data.length > limit ? limit + 1 : encoder.encode(data).length;
            if (pendingBytes + size > limit) {
                blockedRef.current = true;
                setInputError(true);
                return;
            }
            pending += data;
            pendingBytes += size;
            void drain();
        });
        // Keep Ctrl+C as interrupt unless the user is copying selected text.
        term.attachCustomKeyEventHandler(event => {
            if (event.type === 'keydown' && event.ctrlKey && event.key.toLowerCase() === 'c' && term.hasSelection()) {
                void navigator.clipboard.writeText(term.getSelection()).catch(() => {});
                return false;
            }
            return true;
        });
        setPhase('starting');
        if (desktop) {
            desktop.startTerminal({ cols: term.cols, rows: term.rows }, onTerminalEvent).then(() => {
                if (disposed || ended) return;
                started = true;
                setPhase('running');
                fit();
                if (activeRef.current) term.focus();
            }).catch(error => {
                if (disposed) return;
                setPhase('error');
                const reason = String(error?.message || error);
                term.writeln(fmt("Не удалось запустить CMD: {0}", [reason.startsWith('folder_') ? workspaceFolderError(reason) : reason]));
            });
        } else {
            setPhase('error');
            term.writeln(tr("Терминал доступен в настольном приложении Vera."));
        }
        return () => {
            disposed = true;
            cancelAnimationFrame(frame);
            observer.disconnect();
            themeObserver.disconnect();
            input.dispose();
            desktop?.send('terminal-stop');
            fitRef.current = null;
            terminalRef.current = null;
            term.dispose();
        };
    }, [generation]);

    const attempt = useRef<string | null>(null);
    useEffect(() => {
        if (!active || !request) return;
        // An explicitly reopened, previously exited shell can be started once, as by the Restart button.
        if (attempt.current !== request.id && (phase === 'exited' || phase === 'error')) {
            attempt.current = request.id;
            setPhase('starting'); setGeneration(value => value + 1); return;
        }
        attempt.current = request.id;
        if (phase !== 'starting') request.done(phase === 'running');
    }, [active, request, phase]);

    useEffect(() => {
        if (!active) return;
        const frame = requestAnimationFrame(() => {
            fitRef.current?.();
            terminalRef.current?.focus();
        });
        return () => cancelAnimationFrame(frame);
    }, [active]);

    return (
        <div className="workspace-terminal-view" data-phase={phase} style={{ display: shown ? undefined : 'none' }}>
            <div className="workspace-panel-heading">
                <strong>CMD</strong>
                <div className="workspace-heading-actions">
                    {(phase === 'exited' || phase === 'error') && window.veraDesktop && (
                        <button type="button" onClick={() => setGeneration(value => value + 1)} title={tr("Перезапустить CMD")}>{tr("Перезапустить")}</button>
                    )}
                    <button type="button" disabled={clearing || phase === 'starting'} onClick={() => {
                        const term = terminalRef.current;
                        if (!term) return;
                        setClearError(false);
                        if (phase !== 'running') {
                            term.clear();
                            term.focus();
                            return;
                        }
                        setClearing(true);
                        void window.veraDesktop?.invoke('terminal-clear').catch(() => {
                            if (term !== terminalRef.current) return;
                            setClearError(true);
                            setClearing(false);
                        });
                    }} title={tr("Очистить терминал")}>{tr("Очистить")}</button>
                </div>
            </div>
            {clearError && <div role="alert" className="px-3 py-1 text-sm">
                {tr("Не удалось очистить CMD. Вывод сохранён.", "Could not clear CMD. Output was kept.")}
            </div>}
            {inputError && <div role="alert" className="px-3 py-1 text-sm">
                {tr("Часть ввода могла не попасть в CMD. Проверьте строку.", "Some input may not have reached CMD. Check the command line.")}
                <button className="ml-2 underline" onClick={() => {blockedRef.current = false; setInputError(false); terminalRef.current?.focus();}}>{tr("Закрыть", "Dismiss")}</button>
            </div>}
            <div ref={hostRef} className="workspace-terminal-output" />
        </div>
    );
}
