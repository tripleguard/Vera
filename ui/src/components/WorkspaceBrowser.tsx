import { tr } from "../services/i18n";
import { useLayoutEffect, useRef, useState, type FormEvent } from 'react';
import { ArrowLeft, ArrowRight, Plus, RefreshCw, X } from 'lucide-react';
import { browserCommand, browserLayout, subscribeBrowser, type BrowserState } from '../services/browser';

export default function WorkspaceBrowser({ session, visible, onClose }: { session: string; visible: boolean; onClose: () => void }) {
    const viewport = useRef<HTMLDivElement>(null);
    const addressField = useRef<HTMLInputElement>(null);
    const [state, setState] = useState<BrowserState>();
    const [draft, setDraft] = useState<string>();
    const [error, setError] = useState('');
    const tabs = state?.session === session ? state.tabs : [];
    const active = tabs.find(tab => tab.id === state?.active);

    useLayoutEffect(() => subscribeBrowser(setState), []);
    useLayoutEffect(() => {
        const element = viewport.current;
        if (!element) return;
        const layout = element.closest<HTMLElement>('.vera-workspace-layout');
        const sidebar = layout?.querySelector<HTMLElement>(':scope > .session-window-shell');
        let frame = 0;
        let previous = '';
        let alive = true;
        const update = () => {
            frame = 0;
            const rect = element.getBoundingClientRect();
            const scale = window.devicePixelRatio || 1;
            // A native child doesn't obey DOM clipping/z-index; hide it while a compact
            // sessions drawer covers it, then place it once at its final pixel bounds.
            const covered = sidebar && window.matchMedia('(max-width: 820px)').matches
                && ((layout?.dataset.sessionsOpen === 'true' && sidebar.offsetWidth > rect.left + 1)
                    || sidebar.getBoundingClientRect().right > rect.left + 1);
            const bounds = visible && !covered && document.visibilityState === 'visible' && rect.width > 0 && rect.height > 0
                ? { x: Math.round(rect.left * scale), y: Math.round(rect.top * scale),
                    width: Math.floor(rect.width * scale), height: Math.floor(rect.height * scale) } : null;
            const current = JSON.stringify(bounds);
            if (previous === current) return;
            previous = current;
            void browserLayout(session, bounds).catch(reason => { if (alive) setError(String(reason)); });
        };
        const schedule = () => { if (!frame) frame = requestAnimationFrame(update); };
        const observer = new ResizeObserver(schedule);
        observer.observe(element);
        const drawer = new MutationObserver(schedule);
        if (layout) drawer.observe(layout, { attributes: true, attributeFilter: ['data-sessions-open'] });
        sidebar?.addEventListener('transitionend', schedule);
        sidebar?.addEventListener('transitioncancel', schedule);
        window.addEventListener('resize', schedule);
        document.addEventListener('visibilitychange', update);
        update();
        return () => {
            alive = false;
            observer.disconnect();
            drawer.disconnect();
            sidebar?.removeEventListener('transitionend', schedule);
            sidebar?.removeEventListener('transitioncancel', schedule);
            window.removeEventListener('resize', schedule);
            document.removeEventListener('visibilitychange', update);
            cancelAnimationFrame(frame);
            void browserLayout(session, null).catch(() => {});
        };
    }, [session, visible]);

    async function run(type: string, args: Record<string, unknown> = {}) {
        setError('');
        try {
            await browserCommand(session, { type, ...args });
        } catch (reason) {
            setError(String(reason));
        }
    }

    function submit(event: FormEvent) {
        event.preventDefault();
        const url = (draft ?? active?.url ?? '').trim();
        if (!url) return;
        if (active) void run('navigate', { tabId: active.id, url });
        else void run('open', { url });
    }

    return (
        <div className="workspace-browser" onKeyDown={event => {
            if (event.key !== 'Escape') return;
            event.stopPropagation();
            if (draft !== undefined) setDraft(undefined);
            else onClose();
        }}>
            <div className="browser-tab-strip" aria-label={tr("Вкладки браузера")}>
                {tabs.map(tab => (
                    <div className={`browser-tab${tab.id === active?.id ? ' active' : ''}`} key={tab.id}>
                        <button type="button" title={tab.title || tab.url || tr("Новая вкладка")} aria-pressed={tab.id === active?.id}
                            onClick={() => { setDraft(undefined); void run('select', { tabId: tab.id }); }}>
                            {tab.title || tab.url || tr("Новая вкладка")}
                        </button>
                        <button type="button" className="browser-icon" aria-label={tr("Закрыть вкладку")} title={tr("Закрыть вкладку")}
                            onClick={() => { setDraft(undefined); void run('close', { tabId: tab.id }); }}><X size={14} /></button>
                    </div>
                ))}
                <button type="button" className="browser-icon" aria-label={tr("Новая вкладка")} title={tr("Новая вкладка")}
                    disabled={state?.atLimit} onClick={() => { setDraft(undefined); void run('open'); addressField.current?.focus(); }}><Plus size={16} /></button>
            </div>
            <form className="browser-address-bar" onSubmit={submit}>
                <button type="button" className="browser-icon" title={tr("Назад")} aria-label={tr("Назад")} disabled={!active?.canGoBack}
                    onClick={() => { setDraft(undefined); void run('back', { tabId: active?.id }); }}><ArrowLeft size={16} /></button>
                <button type="button" className="browser-icon" title={tr("Вперёд")} aria-label={tr("Вперёд")} disabled={!active?.canGoForward}
                    onClick={() => { setDraft(undefined); void run('forward', { tabId: active?.id }); }}><ArrowRight size={16} /></button>
                <button type="button" className="browser-icon" title={tr("Обновить")} aria-label={tr("Обновить")} disabled={!active?.url}
                    onClick={() => { setDraft(undefined); void run('reload', { tabId: active?.id }); }}><RefreshCw size={15} /></button>
                <input ref={addressField} aria-label={tr("Адрес сайта")} placeholder={tr("Адрес сайта")} autoComplete="off" spellCheck={false}
                    value={draft ?? active?.url ?? ''} onChange={event => setDraft(event.target.value)} onBlur={() => setDraft(undefined)} />
            </form>
            <div className="browser-status" role="status">{error || (active?.failed ? tr("Страница недоступна") : active?.loading ? tr("Загрузка страницы…") : '')}</div>
            <div className="browser-viewport" ref={viewport} />
        </div>
    );
}
