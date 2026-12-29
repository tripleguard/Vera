import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { ContextInspector, usableWindow } from './ContextInspector';
import { Archive, ChevronDown, ChevronRight, RotateCcw, X } from 'lucide-react';
import { intlLocale, tr, useVeraLocale } from '../services/i18n';
import {
    loadContext, rollbackContext, watchContext, projectRules, type RulePreview,
    type Checkpoint, type ContextEvent, type ContextOccupancy, type ContextReport, type ContextState,
} from '../services/sessionContext';
import './contextMeter.css';

const number = (value: number) => value.toLocaleString(intlLocale());
const fitsModel = (report: ContextOccupancy | null, model: string) => !report?.model_name || !model || report.model_name === model;

function ProjectRules({workspace}:{workspace:string}){
    const [preview,setPreview]=useState<RulePreview>();
    const [pending,setPending]=useState(false);
    const [failed,setFailed]=useState(false);
    const load=async (accept?:string)=>{
        setPending(true);setFailed(false);
        try{setPreview(await projectRules(workspace,accept))}
        catch{setFailed(true)}
        finally{setPending(false)}
    };
    return <div className="ctx-checkpoint ctx-rules">
        <button type="button" className="ctx-disclosure" aria-expanded={!!preview} disabled={pending}
            onClick={()=>preview?setPreview(undefined):void load()}>
            {preview?<ChevronDown size={14}/>:<ChevronRight size={14}/>} AGENTS.md
        </button>
        {failed&&<p role="status">{tr('Не удалось прочитать правила.','Unable to read rules.')}</p>}
        {preview&&(preview.text?<><p className="ctx-sub">
            {tr(preview.enabled?'Правила проекта подключены автоматически.':'Правила проекта отключены.',preview.enabled?'Project rules are enabled automatically.':'Project rules are disabled.')}
            {preview.truncated&&tr(' Показана доступная часть.',' Showing the portion that fits.')}
        </p><pre>{preview.text}</pre>
        <button type="button" className="ctx-action ctx-secondary" disabled={pending}
            onClick={()=>void load(preview.enabled?'':preview.text)}>
            {preview.enabled?tr('Отключить правила','Disable rules'):tr('Использовать правила','Use rules')}
        </button></>:<p className="ctx-sub">{tr('Нет доступных правил в корне проекта.','No readable rules at the project root.')}</p>)}
    </div>;
}

function CheckpointView({ checkpoint: cp, session, epoch, onRollback, busy }: {
    checkpoint: Checkpoint; session: string; epoch: string; busy: boolean; onRollback: (state: ContextState) => void;
}) {
    const [expanded, setExpanded] = useState(false);
    const [error, setError] = useState<'undo' | null>(null);
    const [confirm, setConfirm] = useState(false);
    const [undoing, setUndoing] = useState(false);
    const live = useRef(true);
    useEffect(() => { live.current = true; return () => { live.current = false; }; }, []);
    const undo = async () => {
        if (undoing || !confirm || busy) return;
        setUndoing(true); setError(null);
        try {
            const result = await rollbackContext(session, epoch, cp.id);
            if (live.current && result.epoch === epoch) onRollback(result);
        } catch { if (live.current) setError('undo'); }
        finally { if (live.current) { setUndoing(false); setConfirm(false); } }
    };
    return <section className="ctx-checkpoint" aria-label={tr('Сводка сессии','Session summary')}>
        <button type="button" className="ctx-disclosure" aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>
            <Archive size={14} aria-hidden="true"/><strong>{tr('Сводка сессии','Session summary')}</strong>
            {expanded ? <ChevronDown size={14}/> : <ChevronRight size={14}/>}
        </button>
        {expanded && <div>
            <p className="ctx-sub">{cp.partial
                ? tr('Краткая выборка из истории. Оригиналы сообщений сохранены.', 'This summary covers selected details. Original messages are preserved.')
                : tr('Краткая сводка. Оригиналы сообщений сохранены.', 'A short summary. Original messages are preserved.')}</p>
            {cp.summary?<p className="compact-summary-text">{cp.summary}</p>:<>
                <small>{tr("Резервная выборка цитат","Extractive fallback")}</small>
                <p className="compact-summary-text">{cp.items.map(item=>item.quote.trim()).filter(Boolean).map(q=>/[.!?]$/u.test(q)?q:q+'.').join(' ')}</p>
            </>}
            {confirm && <p className="ctx-sub">{tr('Вернуть предыдущую сводку? История чата останется без изменений.',
                'Restore the previous summary? Your chat history will not change.')}</p>}
            <div className="ctx-actions">
                <button type="button" className="ctx-action ctx-secondary" disabled={busy || undoing}
                    onClick={() => confirm ? void undo() : setConfirm(true)}>
                    <RotateCcw size={12}/>{confirm ? tr('Подтвердить откат','Confirm undo') : tr('Отменить сжатие','Undo compaction')}
                </button>
                {confirm && <button type="button" className="ctx-action ctx-secondary" disabled={undoing}
                    onClick={() => setConfirm(false)}>{tr('Назад','Back')}</button>}
            </div>
            {error === 'undo' && <p role="alert">{tr('Не удалось отменить сжатие.','Could not undo compaction.')}</p>}
        </div>}
    </section>;
}

export function ContextMeter({session,workspace,model,connected,activeTask,emptyCompaction,scopeKey,onScope,panelHost,togglePanel}:{
    panelHost:HTMLDivElement|null;togglePanel:()=>void;session:string|null;workspace:string;model:string;connected:boolean;activeTask:boolean;emptyCompaction:number;scopeKey:string;onScope:(scope:import('./CompactMarker').SnapshotScope|null)=>void;
}) {
    useVeraLocale();
    // Display one reconstructed, session-scoped occupancy, never the transient usage
    // of a particular generation. Every persisted turn and restart uses the same packer.
    const [state,setState]=useState<ContextState|null>(null);
    const active=state?.checkpoint?.id, epoch=state?.epoch;
    useEffect(()=>{onScope(session&&epoch&&active?{key:scopeKey,session,epoch,active}:null);},[session,scopeKey,epoch,active,onScope]);
    const [notice,setNotice]=useState<{status:string;message:string}|null>(null);
    const [failed,setFailed]=useState(false);
    const [retry,setRetry]=useState(0);
    const open=panelHost!==null;
    const refreshRef=useRef<()=>void>(()=>{});

    const trigger=useRef<HTMLButtonElement>(null);
    const toggle=useRef(togglePanel);toggle.current=togglePanel;
    useEffect(()=>{
        setState(null);setFailed(false);setNotice(null);
        if(!connected)return;
        let live=true,loading=false,dirty=false;
        let scope:string|null=null;
        let timer:number|undefined;
        let buffered:ContextEvent|null=null;
        let reportRevision=0;
        let eventReport:ContextReport|null=null;
        const validReport=(report:ContextReport|null)=>report?.epoch===scope&&(!model||!report.model_name||report.model_name===model)?report:null;
        const resetReport=()=>{++reportRevision;eventReport=null;setState(old=>old?{...old,occupancy:null,report:null}:old);};
        const refresh=()=>{
            if(!live)return;
            if(loading){dirty=true;return;}
            if(timer!==undefined)window.clearTimeout(timer);
            timer=window.setTimeout(()=>void read(),90);
        };
        async function read(){
            if(!live)return;
            timer=undefined;loading=true;
            const startedAt=reportRevision;
            try{
                const result=await loadContext(session,workspace);
                if(!live)return;
                if(!result||typeof result.epoch!=='string'){setFailed(true);return;}
                scope=result.epoch;
                const current=result.occupancy;
                // A report/reset event delivered during a read is newer than its
                // original request. Never let a slow IPC response replace it.
                const eventChanged=startedAt!==reportRevision;
                const latest=eventChanged&&(eventReport===null||eventReport.epoch===scope)?eventReport:result.report;
                setState({...result,occupancy:current?.epoch===scope&&fitsModel(current,model)?current:null,report:validReport(latest)});
                setFailed(false);
                if(buffered){const ev=buffered;buffered=null;apply(ev);}
            }catch{if(live)setFailed(true);}
            finally{loading=false;if(live&&dirty){dirty=false;refresh();}}
        }
        function apply(ev:ContextEvent){
            // A settings/model change affects even sessions without a generation report.
            if(ev.type==='context_notice'&&ev.status==='reset'&&ev.session_id===''){
                resetReport();refresh();return;
            }
            if(ev.session_id!==session)return;
            if(ev.type==='context_dirty'){refresh();return;}
            // Generation usage is still kept by the native diagnostics, but it does
            // not replace the persistent conversation occupancy.
            if(ev.type==='context_report'){
                if((scope===null||ev.report.epoch===scope)&&(!model||!ev.report.model_name||ev.report.model_name===model)){
                    ++reportRevision;eventReport=ev.report;
                    setState(old=>old?.epoch===ev.report.epoch?{...old,report:ev.report}:old);
                }
                return;
            }
            if(scope===null){buffered=ev;return;}
            if(ev.epoch!==scope)return;
            if(ev.status==='reset'){resetReport();refresh();return;}
            setNotice({status:ev.status,message:ev.message});
            if(ev.status==='ready')refresh();
        }
        refreshRef.current=refresh;
        const unwatch=watchContext(apply);
        void read();
        return ()=>{live=false;unwatch();if(timer!==undefined)window.clearTimeout(timer);refreshRef.current=()=>{};};
    },[session,workspace,model,connected,retry]);

    const seenEmpty=useRef(emptyCompaction);
    useEffect(()=>{
        if(!session&&emptyCompaction!==seenEmpty.current)setNotice({status:'unchanged',
            message:tr('Пока нечего сжимать. В этом чате ещё нет сообщений.','Nothing to compact yet. This chat has no messages.')});
        seenEmpty.current=emptyCompaction;
    },[session,emptyCompaction]);

    useLayoutEffect(()=>{
        if(!panelHost)return;
        panelHost.querySelector<HTMLElement>('.ctx-panel')?.focus({preventScroll:true});
        const keyboard=(e:KeyboardEvent)=>{
            if(e.key!=='Escape' || panelHost.querySelector('dialog[open]') ||
                !(e.target instanceof Node && (panelHost.contains(e.target) || trigger.current?.contains(e.target))))return;
            e.preventDefault();e.stopPropagation();toggle.current();trigger.current?.focus({preventScroll:true});
        };
        document.addEventListener('keydown',keyboard,true);
        return ()=>document.removeEventListener('keydown',keyboard,true);
    },[panelHost]);
    const occupancy=state?.occupancy??null;
    const auto=occupancy?.auto_compaction;
    useEffect(()=>{
        if(!panelHost||!auto?.enabled||auto.status!=='cooldown'||typeof auto.retry_after_seconds!=='number'||
            !Number.isFinite(auto.retry_after_seconds)||auto.retry_after_seconds<=0)return;
        // Re-evaluate only once when the scheduler cooldown elapsed, not on each streaming chunk.
        const timer=window.setTimeout(()=>refreshRef.current(),Math.min(auto.retry_after_seconds,60)*1000+500);
        return ()=>window.clearTimeout(timer);
    },[panelHost,auto?.enabled,auto?.status,auto?.retry_after_seconds]);
    const windowSize=usableWindow(occupancy);
    const percent=occupancy&&windowSize?Math.round(occupancy.used_tokens/windowSize*100):null;
    const stat=!occupancy?'':percent!==null?'≈'+number(percent)+'%':'≈'+number(occupancy.used_tokens);
    const label=tr('Контекст','Context')+(stat?': '+stat+(percent===null?' '+tr('токенов','tokens'):''):'');
    const queueing=notice?.status==='queued';
    return <div className="ctx-shelf">
        {notice&&<div className={notice.status==='ready'?'ctx-notice ctx-notice-sr':'ctx-notice'} role="status" data-status={notice.status}>
            <span>{notice.message}</span>
            <button type="button" aria-label={tr('Скрыть уведомление','Dismiss notice')} onClick={()=>setNotice(null)}><X size={12}/></button>
        </div>}
        <button type="button" ref={trigger} className="ctx-trigger" data-source={occupancy?.source??'none'}
            aria-label={label}
            title={label} aria-expanded={open}
            aria-controls={open?"vera-context-panel":undefined} onClick={togglePanel}>
            <svg viewBox="0 0 16 16" width="15" height="15" className="ctx-ring" aria-hidden="true">
                <circle cx="8" cy="8" r="5.6" className={percent===null?'ctx-unknown':''}/>
                {percent!==null&&<circle cx="8" cy="8" r="5.6" className="ctx-fill" pathLength="100"
                    strokeDasharray={Math.min(100,Math.max(0,percent))+' 100'} transform="rotate(-90 8 8)"/>}
            </svg>
        </button>
        {panelHost&&createPortal(<ContextInspector occupancy={occupancy} report={state?.report??null} session={session} workspace={workspace}
            connected={connected} loading={!state} failed={failed} onRetry={()=>setRetry(n=>n+1)}>
            {workspace&&connected&&<ProjectRules key={workspace} workspace={workspace}/>}
            {state?.checkpoint&&session&&<CheckpointView key={state.epoch+'/'+state.checkpoint.id} checkpoint={state.checkpoint}
                session={session} epoch={state.epoch} busy={activeTask||queueing} onRollback={next=>{
                    setState(next);setNotice({status:'undone',message:tr('Сжатие отменено. История сохранена.','Compaction undone. Chat history is unchanged.')});
                    refreshRef.current();
                }}/>}
        </ContextInspector>,panelHost)}
    </div>;
}
