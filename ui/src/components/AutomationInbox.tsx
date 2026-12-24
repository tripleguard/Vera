import { useEffect, useRef, useState } from 'react';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { tr, useVeraLocale } from '../services/i18n';
import './automationInbox.css';

type Notice = { id: string; label: string; pending?: string | null; approved?: boolean; run?: string | null; message?: string | null; status?: string };
const key = 'vera.automation.dismissed.v1';
function readDismissed(): Set<string> {
    try { const data = JSON.parse(localStorage.getItem(key) || '[]'); return new Set(Array.isArray(data) ? data.filter(v => typeof v === 'string').slice(-400) : []); }
    catch { return new Set(); }
}
function stamp(raw?: string | null) {
    const m = raw?.match(/^(\d{4}-\d\d-\d\d)-(\d\d)-(\d\d)-\d\d$/);
    return m ? m[1] + ' ' + m[2] + ':' + m[3] : '';
}
function token(n: Notice) {return n.pending ? n.id + ':p:' + n.pending : n.id + ':r:' + n.run;}
async function notices() { return await invoke<Notice[]>('agent_profile', {action: {type: 'automation_notices'}}); }
function textWithSources(text: string) {
    return text.split('\n').map((line, i) => {
        if (line.length < 1100 && /^https?:\/\/[^\s]+$/i.test(line)) {
            try {
                const url = new URL(line);
                if (/^https?:$/.test(url.protocol) && !url.username && !url.password) {
                    return <div key={i}><a className="message-link" href={url.href} rel="noreferrer" onClick={event => {
                        if (window.veraDesktop) {event.preventDefault(); void window.veraDesktop.openExternal(url.href);}
                    }}>{tr('Источник', 'Source')}: {url.hostname}</a></div>;
                }
            } catch { /* Treat malformed copy as plain text */ }
        }
        return <div key={i}>{line || '\u00a0'}</div>;
    });
}
// Mounted inside the chat: small, durable result cards, not another chat window.
// The native scheduler owns all decisions and rejects stale/double clicks.
export function AutomationInbox({version}: {version: number}) {
    useVeraLocale();
    const [items,setItems] = useState<Notice[]>([]), [dismissed,setDismissed] = useState(readDismissed);
    const [busy,setBusy] = useState(false),[error,setError] = useState(false);
    const revision = useRef(0);
    useEffect(() => {
        if (!isTauri()) return;
        const id=++revision.current;
        void notices().then(rows=>{if(id===revision.current) setItems(rows);}).catch(()=>{});
        return ()=>{++revision.current;};
    },[version]);
    // Controls always take precedence; outcomes stay below in latest-first order.
    const shown=items.filter(n => n.pending || n.message && n.run && !dismissed.has(token(n)))
        .sort((a,b)=>Number(!!b.pending)-Number(!!a.pending) || String(b.pending || b.run).localeCompare(String(a.pending || a.run)));
    const n=shown[0];
    if (!n) return null;
    const dismiss=()=>{
        const next=new Set([...dismissed,token(n)].slice(-400));setDismissed(next);
        try {localStorage.setItem(key,JSON.stringify([...next]));} catch {/* results are native */}
    };
    const decide=async (run: boolean)=>{
        if (!n.pending || busy || n.approved) return;
        setBusy(true);setError(false);
        try {
            await invoke('agent_profile',{action:{type:'resolve_automation',id:n.id,slot:n.pending,run}});
            setItems(await notices());
        } catch {setError(true);try {setItems(await notices());}catch {/* does not approve on error */}}
        finally {setBusy(false);}
    };
    return <section className="vera-auto-inbox" aria-label={tr('Автоматизации','Automations')} data-testid="automation-inbox">
        <header><span>{tr('Автоматизации','Automations')}{shown.length>1 ? ' · '+shown.length : ''}</span>
            {!n.pending && <button type="button" onClick={dismiss} aria-label={tr('Закрыть результат','Dismiss result')}>×</button>}
        </header>
        {n.pending ? <><div className="vera-auto-title" role="status">{tr('Пропущен запуск','Missed run')}: {n.label} · {stamp(n.pending)}</div>
            <div className="vera-auto-confirm">{n.approved ? tr('Выполню сейчас.','Running now.') : tr('Выполнить сейчас?','Run it now?')}
            {!n.approved && <><button type="button" disabled={busy} onClick={()=>void decide(true)} data-testid="automation-run">{tr('Выполнить','Run now')}</button>
            <button type="button" disabled={busy} onClick={()=>void decide(false)} data-testid="automation-skip">{tr('Пропустить','Skip')}</button></>}</div></>
            : <><div className="vera-auto-title">{n.label} · {stamp(n.run)}</div><div className="vera-auto-result" data-testid="automation-result">{textWithSources(n.message??'')}</div></>}
        {error && <span role="alert">{tr('Расписание изменилось. Проверьте текущий запуск.','The schedule changed. Check the current run.')}</span>}
    </section>;
}
