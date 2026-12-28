import { useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { Archive, ChevronDown, ChevronRight, RotateCcw, X } from 'lucide-react';
import { intlLocale, tr, useVeraLocale } from '../services/i18n';
import {
    contextParts, loadContext, rollbackContext, watchContext, projectRules, type RulePreview, type ContextReport, type PromptLayers,
    type Checkpoint, type ContextEvent, type ContextPart, type ContextOccupancy, type ContextState,
} from '../services/sessionContext';
import './contextMeter.css';

const titles: Record<ContextPart, [string, string]> = {
    instructions: ['Инструкции', 'Instructions'], tools: ['Описания инструментов', 'Tool definitions'],
    history: ['История', 'Conversation'], summary: ['Сводка', 'Summary'],
    current: ['Текущая реплика', 'Current message'], evidence: ['Результаты инструментов', 'Tool results'],
    attachments: ['Вложения', 'Attachments'],
};
const number = (value: number) => value.toLocaleString(intlLocale());
const validNumber = (value: unknown): value is number => typeof value === 'number' && Number.isSafeInteger(value) && value >= 0;
const usableWindow = (report: ContextOccupancy | null) => report && report.window_source !== 'configured' && validNumber(report.window) && report.window > 0 ? report.window : null;
const fitsModel = (report: ContextOccupancy | null, model: string) => !report?.model_name || !model || report.model_name === model;
const localText = (a: string, b: string) => tr(a, b);

const layerTitles:Record<keyof PromptLayers,[string,string]>={
    core:['Ядро','Core'],profile:['Память','Memory'],skill:['Навык','Skill'],runtime:['Среда','Environment'],
    workflow:['Режим и обвязка','Workflow and framing'],operation:['Текущий шаг','Current step'],
    rules:['AGENTS.md','AGENTS.md'],project:['История проекта','Project history'],
};

function LastRequest({report:r}:{report:ContextReport}){
    const layers=r.layers;
    if(!layers || !r.parts)return null;
    const rows=(Object.keys(layerTitles) as (keyof PromptLayers)[]).map(k=>({
        label:localText(...layerTitles[k]),value:layers[k],
    }));
    for(const key of contextParts){
        if(key==='instructions')continue;
        rows.push({label:localText(...titles[key]),value:key==='current'?
            Math.max(0,r.parts.current-layers.rules-layers.project):r.parts[key]});
    }
    const items=rows.filter(x=>validNumber(x.value)&&x.value>0);
    const total=items.reduce((sum,x)=>sum+x.value,0);
    return <div className="ctx-checkpoint ctx-request">
        <strong>{tr('Последний запрос модели','Last model request')}</strong>
        <dl className="ctx-stats">
            <dt>{r.source==='usage'?tr('Вход по данным модели','Reported input'):tr('Оценка входа','Estimated input')}</dt>
            <dd>{r.source==='usage'?'':'≈'}{number(r.input_tokens)}</dd>
            <dt>{tr('Резерв ответа','Answer reserve')}</dt><dd>{number(r.answer_reserve)}</dd>
        </dl>
        <p className="ctx-sub">{tr('По источникам, оценка в токенах','Estimated tokens by source')}</p>
        <dl className="ctx-stats">{items.map(({label,value})=><div key={label}>
            <dt>{label}<span className="ctx-share" style={{width:100*value/total+'%'}}/></dt>
            <dd>{number(value)}</dd>
        </div>)}</dl>
    </div>;
}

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
            {tr('Только для правок в этой папке до перезапуска. Этот текст получит выбранная модель.','Only for edits in this folder until restart. The selected model will receive this text.')}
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

export function ContextMeter({session,workspace,model,connected,activeTask,emptyCompaction,scopeKey,onScope}:{
    session:string|null;workspace:string;model:string;connected:boolean;activeTask:boolean;emptyCompaction:number;scopeKey:string;onScope:(scope:import('./CompactMarker').SnapshotScope|null)=>void;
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
    const [open,setOpen]=useState(false);
    const [breakdown,setBreakdown]=useState(false);
    const refreshRef=useRef<()=>void>(()=>{});
    const panelId=useId();
    const host=useRef<HTMLDivElement>(null);
    const trigger=useRef<HTMLButtonElement>(null);
    useEffect(()=>{
        setState(null);setFailed(false);setNotice(null);
        if(!connected)return;
        let live=true,loading=false,dirty=false;
        let scope:string|null=null;
        let timer:number|undefined;
        let buffered:ContextEvent|null=null;
        const refresh=()=>{
            if(!live)return;
            if(loading){dirty=true;return;}
            if(timer!==undefined)window.clearTimeout(timer);
            timer=window.setTimeout(()=>void read(),90);
        };
        async function read(){
            if(!live)return;
            timer=undefined;loading=true;
            try{
                const result=await loadContext(session,workspace);
                if(!live)return;
                if(!result||typeof result.epoch!=='string'){setFailed(true);return;}
                scope=result.epoch;
                const current=result.occupancy;
                setState({...result,occupancy:current?.epoch===scope&&fitsModel(current,model)?current:null});
                setFailed(false);
                if(buffered){const ev=buffered;buffered=null;apply(ev);}
            }catch{if(live)setFailed(true);}
            finally{loading=false;if(live&&dirty){dirty=false;refresh();}}
        }
        function apply(ev:ContextEvent){
            // A settings/model change affects even sessions without a generation report.
            if(ev.type==='context_notice'&&ev.status==='reset'&&ev.session_id===''){
                setState(old=>old?{...old,occupancy:null}:old);refresh();return;
            }
            if(ev.session_id!==session)return;
            if(ev.type==='context_dirty'){refresh();return;}
            // Generation usage is still kept by the native diagnostics, but it does
            // not replace the persistent conversation occupancy.
            if(ev.type==='context_report'){
                if(ev.report.epoch===scope && (!model||!ev.report.model_name||ev.report.model_name===model)){
                    setState(old=>old?.epoch===scope?{...old,report:ev.report}:old);
                }
                return;
            }
            if(scope===null){buffered=ev;return;}
            if(ev.epoch!==scope)return;
            if(ev.status==='reset'){setState(old=>old?{...old,occupancy:null}:old);refresh();return;}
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
        if(!open||!host.current)return;
        const el=host.current;
        const resize=()=>{
            const main=el.closest('.vera-workspace-main');
            const top=Math.max(0,main?.getBoundingClientRect().top||0);
            el.style.setProperty('--ctx-space',Math.max(52,el.getBoundingClientRect().top-top-8)+'px');
        };
        resize();
        const observer=new ResizeObserver(resize);
        const container=el.closest('.vera-workspace-composer-wrap');
        if(container)observer.observe(container);
        window.addEventListener('resize',resize);
        const outside=(e:PointerEvent)=>{if(e.target instanceof Node&&!el.contains(e.target))setOpen(false);};
        const keyboard=(e:KeyboardEvent)=>{if(e.key==='Escape'){e.preventDefault();e.stopPropagation();setOpen(false);trigger.current?.focus();}};
        document.addEventListener('pointerdown',outside);
        document.addEventListener('keydown',keyboard,true);
        return ()=>{observer.disconnect();window.removeEventListener('resize',resize);document.removeEventListener('pointerdown',outside);document.removeEventListener('keydown',keyboard,true);};
    },[open]);

    const occupancy=state?.occupancy??null;
    const windowSize=usableWindow(occupancy);
    const percent=occupancy&&windowSize?Math.round(occupancy.used_tokens/windowSize*100):null;
    const stat=!occupancy?'':percent!==null?'≈'+number(percent)+'%':'≈'+number(occupancy.used_tokens);
    const label=tr('Контекст','Context');
    const queueing=notice?.status==='queued';
    return <div ref={host} className="ctx-shelf">
        {notice&&<div className={notice.status==='ready'?'ctx-notice ctx-notice-sr':'ctx-notice'} role="status" data-status={notice.status}>
            <span>{notice.message}</span>
            <button type="button" aria-label={tr('Скрыть уведомление','Dismiss notice')} onClick={()=>setNotice(null)}><X size={12}/></button>
        </div>}
        <button type="button" ref={trigger} className="ctx-trigger" data-source={occupancy?.source??'none'}
            aria-label={label+(stat?': '+stat+(percent===null?' '+tr('токенов','tokens'):''):'')}
            title={tr('Заполненность контекста','Context occupancy')} aria-expanded={open}
            aria-controls={open?panelId:undefined} onClick={()=>setOpen(v=>!v)}>
            <svg viewBox="0 0 16 16" width="15" height="15" className="ctx-ring" aria-hidden="true">
                <circle cx="8" cy="8" r="5.6" className={percent===null?'ctx-unknown':''}/>
                {percent!==null&&<circle cx="8" cy="8" r="5.6" className="ctx-fill" pathLength="100"
                    strokeDasharray={Math.min(100,Math.max(0,percent))+' 100'} transform="rotate(-90 8 8)"/>}
            </svg>
            {label}{stat&&<strong>{stat}{percent===null?' '+tr('ток.','tok.') :''}</strong>}
        </button>
        {open&&<section className="ctx-panel" role="region" aria-label={tr('Окно контекста','Context window')} id={panelId}
            onBlur={e=>{if(e.relatedTarget instanceof Node&&host.current&&!host.current.contains(e.relatedTarget))setOpen(false);}}>
            <header><h2>{tr('Окно контекста','Context window')}</h2>
                <button type="button" aria-label={tr('Закрыть','Close')} onClick={()=>{setOpen(false);trigger.current?.focus();}}><X size={15}/></button></header>
            {failed&&<div className="ctx-sub" role="status">{tr('Не удалось обновить контекст.','Could not update context.')} <button type="button"
                className="ctx-ref" onClick={()=>setRetry(n=>n+1)}>{tr('Повторить','Retry')}</button></div>}
            {!occupancy&&!failed?<p className="ctx-sub">{connected?tr('Считаем контекст…','Calculating context…'):tr('Соединение недоступно.','Connection unavailable.')}</p>
                :occupancy&&<>
                    <div className="ctx-metric"><strong>≈{number(occupancy.used_tokens)}</strong><span>{windowSize?' / '+number(windowSize):''} {tr('токенов','tokens')}</span></div>
                    <dl className="ctx-stats">
                        {windowSize===null&&<>
                            <dt>{tr('Окно модели','Model window')}</dt><dd>{tr('Неизвестно','Unknown')}</dd>
                        </>}
                        {windowSize!==null&&occupancy.window_source!=='slot'&&<>
                            <dt>{tr('Окно модели','Model window')}</dt><dd>{tr('Расчётное','Estimated')}</dd>
                        </>}
                        {(windowSize===null || occupancy.context_mode==='auto' || windowSize!==occupancy.configured_window)&&<><dt>{tr('Настроено в Вере','Configured in Vera')}</dt><dd>{windowSize!==null&&occupancy.context_mode==='auto'?tr('Авто','Auto'):number(occupancy.configured_window)}</dd></>}
                        <dt>{tr('Резерв генерации','Generation reserve')}</dt><dd>{number(occupancy.answer_reserve)}</dd>
                        {windowSize!==null&&<><dt>{tr('Свободно с учётом резерва','Available after reserve')}</dt><dd>≈{number(Math.max(0,windowSize-occupancy.used_tokens-occupancy.answer_reserve-occupancy.margin))}</dd></>}
                    </dl>
                    {occupancy.overflow?<p className="ctx-sub">{tr('Обязательный контекст не помещается.','Required context does not fit.')}</p>
                        :occupancy.truncated?<p className="ctx-sub">{tr('Часть старой истории за пределами окна.','Some earlier history is outside the window.')}</p>:null}
                    <button className="ctx-disclosure" type="button" aria-expanded={breakdown} onClick={()=>setBreakdown(!breakdown)}>
                        {breakdown?<ChevronDown size={14}/>:<ChevronRight size={14}/>} {tr('Состав контекста','Context breakdown')}
                    </button>
                    {breakdown&&<dl className="ctx-stats ctx-parts">{contextParts.filter(part=>occupancy.parts[part]>0).map(part=><div key={part}>
                        <dt>{localText(...titles[part])}</dt><dd>≈{number(occupancy.parts[part])}</dd>
                    </div>)}</dl>}
                    {breakdown&&state?.report?.epoch===epoch&&state?.report&&<LastRequest report={state.report}/>}
                </>}
            {workspace&&connected&&<ProjectRules key={workspace} workspace={workspace}/>}
            {state?.checkpoint&&session&&<CheckpointView key={state.epoch+'/'+state.checkpoint.id} checkpoint={state.checkpoint}
                session={session} epoch={state.epoch} busy={activeTask||queueing} onRollback={next=>{
                    setState(next);setNotice({status:'undone',message:tr('Сжатие отменено. История сохранена.','Compaction undone. Chat history is unchanged.')});
                    refreshRef.current();
                }}/>}
        </section>}
    </div>;
}
