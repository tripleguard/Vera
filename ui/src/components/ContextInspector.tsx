import { useEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from 'react';
import { Check, ChevronLeft, ChevronRight, Copy, X } from 'lucide-react';
import { getVeraLocale, intlLocale, tr } from '../services/i18n';
import { contextParts, loadContextRaw, loadContextSourcePreview, type ContextFragment, type ContextGroup, type ContextOccupancy, type ContextRaw, type ContextReport } from '../services/sessionContext';
import './contextInspector.css';

type Category={kind:string;label:string;tokens:number;section:'session'|'setup';fragment?:ContextFragment};
const labels:Record<string,[string,string]>={
    system:['Система','System'],core:['Базовые инструкции','Core instructions'],project_rules:['AGENTS.md','AGENTS.md'],tools:['Каталог инструментов','Tool catalog'],
    history:['История чата','Chat history'],current:['Текущая реплика','Current message'],summary:['Сводка','Summary'],
    evidence:['Результаты инструментов','Tool results'],attachment:['Вложения','Attachments'],project_memory:['Память проекта','Project memory'],
    skills:['Навыки','Skills'],profile:['Профиль и память','Profile and memory'],runtime:['Среда','Environment'],operation:['Текущий шаг','Current step'],workflow:['Режим работы','Workflow'],
};
const catalog=(kind:string)=>labels[kind]?tr(...labels[kind]):kind;
const fragmentLabel=(f:ContextFragment)=>{
    if(f.kind==='core')return catalog('core');
    const kind=categoryOf(f.kind);
    if(kind==='history'||kind==='current'){
        if(f.role==='user')return tr('Сообщение пользователя','User message');
        if(f.role==='assistant')return tr('Ответ ассистента','Assistant reply');
    }
    return catalog(kind);
};
const categoryOf=(kind:string)=>({instructions:'system',rules:'project_rules',core:'system',skill:'skills',environment:'runtime',memory:'profile',attachments:'attachment',project:'project_memory'}[kind]||kind);
const isSetup=(kind:string)=>['system','project_rules','tools','skills','project_memory','profile','runtime','operation','workflow'].includes(kind);
const valid=(v:unknown):v is number=>typeof v==='number' && Number.isSafeInteger(v) && v>=0;
const number=(n:number)=>n.toLocaleString(intlLocale());
const percentText=(n:number,total:number)=>total>0&&n>0&&100*n/total<1?'<1%':Math.round(total?100*n/total:0)+'%';
const palette:Record<string,string>={system:'#878a9e',tools:'#7987ca',project_rules:'#aa925c',skills:'#ae809e',history:'#669d91',current:'#7faac6',summary:'#a38bb7',evidence:'#a88f80',attachment:'#8d9972'};
const hue=(kind:string):CSSProperties=>({'--ink':palette[kind]||'#88939d'} as CSSProperties);
const compactStatus:Record<string,[string,string]>={
    not_enough_history:['Недостаточно истории.','Not enough history.'],
    cooldown:['Ожидание после предыдущего сжатия.','Waiting after the previous compaction.'],
    awaiting_history:['Ожидание новых сообщений.','Waiting for new messages.'],
    rewind:['Недоступно во время отката.','Unavailable while rewinding.'],
    busy:['Ожидание завершения работы.','Waiting for work to finish.'],
    ready:['Сжатие возможно после завершения запроса.','Compaction can run after the request finishes.'],
    unavailable:['Автосжатие пока недоступно.','Auto-compaction currently unavailable.'],
};
export const usableWindow=(o:ContextOccupancy|null)=>o&&o.window_source!=='configured'&&valid(o.window)&&o.window>0?o.window:null;

function AutoCompactionMark({occupancy,windowSize}:{occupancy:ContextOccupancy;windowSize:number|null}){
    const c=occupancy.auto_compaction;
    if(!windowSize||!c?.enabled||!valid(c.threshold_tokens)||c.threshold_tokens<=0||
        c.threshold_tokens>windowSize||typeof c.threshold_percent!=='number'||
        !Number.isFinite(c.threshold_percent)||c.threshold_percent<=0||c.threshold_percent>100)return null;
    const percent=c.threshold_percent.toLocaleString(intlLocale(),{maximumFractionDigits:1});
    const label=tr('Порог автосжатия','Auto-compaction threshold')+': '+percent+'% · '+number(c.threshold_tokens)+' '+tr('ток.','tok.');
    const remaining=c.reached
        ?tr('Условие автосжатия достигнуто.','Auto-compaction condition reached.')
        :valid(c.remaining_tokens)?tr('До порога','Until threshold')+': ≈'+number(c.remaining_tokens)+' '+tr('ток.','tok.')+'.':'';
    const status=compactStatus[c.status]?tr(...compactStatus[c.status]):'';
    const tip=[label,remaining,status].filter(Boolean).join(' ');
    return <>
        <span className="ctx-auto-mark" role="img" tabIndex={0} aria-label={tip}
            data-ctx-auto-threshold={c.threshold_tokens} data-ctx-auto-reached={c.reached}
            data-ctx-auto-status={c.status} data-muted={c.eligible!==true}
            style={{left:c.threshold_tokens/windowSize*100+'%'}}/>
        <span className="ctx-auto-tooltip" aria-hidden="true"><strong>{label}</strong>{remaining&&<span>{remaining}</span>}{status&&<span>{status}</span>}</span>
    </>;
}

function categories(report:ContextReport|null,o:ContextOccupancy|null) {
    const rows=new Map<string,Category>();
    function add(k:string,n:number,f?:ContextFragment){
        if(!valid(n)||!n)return;
        const kind=categoryOf(k), row=rows.get(kind);
        if(row){row.tokens+=n;if(!row.fragment?.available && f?.available)row.fragment=f;return;}
        rows.set(kind,{kind,label:catalog(kind),tokens:n,section:isSetup(kind)?'setup':'session',fragment:f});
    }
    if(report?.fragments?.length){ for(const f of report.fragments)add(f.kind,f.tokens,f); }
    else if(o?.preview?.length){ for(const f of o.preview)add(f.kind,f.tokens,f); }
    else if(report?.parts){
        const layers=report.layers;
        if(layers)for(const [k,n] of Object.entries(layers))add(k,n);
        for(const k of contextParts){
            if(layers&&k==='instructions')continue;
            add(k,k==='current'&&layers?Math.max(0,report.parts[k]-layers.rules-layers.project):report.parts[k]);
        }
    } else if(o?.parts)for(const k of contextParts)add(k,o.parts[k]);
    return Array.from(rows.values()).sort((a,b)=>b.tokens-a.tokens);
}

// Split increasingly small groups along their longest edge; tile area, not minimum label size, encodes the share.
function tileLayout(rows:Category[]) {
    const out:{row:Category;x:number;y:number;w:number;h:number}[]=[];
    const split=(a:Category[],x:number,y:number,w:number,h:number)=>{
        if(!a.length)return;
        if(a.length===1){out.push({row:a[0],x,y,w,h});return;}
        const sum=a.reduce((s,v)=>s+v.tokens,0);
        let cut=1,left=a[0].tokens;
        while(cut<a.length-1 && Math.abs(sum/2-left-a[cut].tokens)<Math.abs(sum/2-left))left+=a[cut++].tokens;
        const p=left/sum;
        if(w*3>=h){split(a.slice(0,cut),x,y,w*p,h);split(a.slice(cut),x+w*p,y,w*(1-p),h);}
        else{split(a.slice(0,cut),x,y,w,h*p);split(a.slice(cut),x,y+h*p,w,h*(1-p));}
    };
    split(rows,0,0,100,100);return out;
}
type DialogProps={report:ContextReport|null;epoch:string;parts:ContextFragment[];session:string|null;workspace:string;initial:string;onClose:()=>void};
const groupName=(g:ContextGroup|'all')=>g==='system'?tr('Система','System'):g==='tools'?tr('Инструменты','Tools'):g==='messages'?tr('Сообщения','Messages'):tr('Все','All');
function RawDialog({report,epoch,parts,session,workspace,initial,onClose}:DialogProps){
    const title=report?tr('Исходный контекст','Raw context'):tr('Предпросмотр контекста','Context preview');
    const ref=useRef<HTMLDialogElement>(null), request=useRef(0);
    const [group,setGroup]=useState<ContextGroup|'all'>('all'), [chosen,select]=useState(initial);
    const [result,setResult]=useState<{id:string;raw:ContextRaw|null;failed?:boolean}>(),[copied,setCopied]=useState('');
    const list=parts.filter(p=>group==='all'||p.group===group);
    const current=list.find(p=>p.id===chosen)||list[0], index=current?list.indexOf(current):-1;
    useEffect(()=>{const d=ref.current;if(d && !d.open)d.showModal();return()=>{d?.close();};},[]);
    useEffect(()=>{
        const n=++request.current;setCopied('');setResult(undefined);
        if(!current?.available)return;
        const load=report&&session?loadContextRaw(session,workspace,report,current.id):loadContextSourcePreview(session,workspace,epoch,current.id);
        load.then(raw=>{if(request.current===n)setResult({id:current.id,raw});},
            ()=>{if(request.current===n)setResult({id:current.id,raw:null,failed:true});});
        return()=>{++request.current;};
    },[current?.id,current?.available,epoch,report?.task_id,report?.step,session,workspace]);
    const raw=current && result?.id===current.id?result.raw:null;
    const copy=async()=>{if(!raw?.text)return;const n=request.current;try{await navigator.clipboard.writeText(raw.text);if(n===request.current)setCopied('ok');}
        catch{if(n===request.current)setCopied('error');}};
    return <dialog ref={ref} className="ctx-dialog" data-ctx-mode={report?'raw':'preview'} aria-label={title}
        onCancel={e=>{e.preventDefault();e.stopPropagation();onClose();}}
        onClick={e=>{if(e.target===ref.current){const r=ref.current.getBoundingClientRect();if(e.clientX<r.left||e.clientX>r.right||e.clientY<r.top||e.clientY>r.bottom)onClose();}}}>
        <header className="ctx-dialog-title"><h2>{title}</h2><button autoFocus type="button" aria-label={tr('Закрыть','Close')} onClick={onClose}><X size={17}/></button></header>
        {!report&&<p className="ctx-preview-disclaimer">{tr('Исходный запрос недоступен. Показаны текущие правила и сохранённая история.','The original request is unavailable. Showing current rules and saved history.')}</p>}
        <div className="ctx-group-filters" role="group" aria-label={tr('Фильтр источников','Filter sources')}>
            {(['all','system','tools','messages'] as const).map(g=><button type="button" key={g} data-ctx-group={g} aria-pressed={g===group} onClick={()=>setGroup(g)}>{groupName(g)}</button>)}
        </div>
        <div className="ctx-dialog-body">
            <nav className="ctx-fragment-list" aria-label={tr('Части запроса','Request parts')}>
                {list.map(p=><button key={p.id} type="button" data-ctx-source={p.id} aria-current={p===current?'true':undefined} onClick={()=>select(p.id)} style={hue(categoryOf(p.kind))}>
                    <i/><span className="ctx-fragment-label"><strong>{fragmentLabel(p)}</strong><small>{p.source} · {p.role}</small></span><small>≈{number(p.tokens)}</small></button>)}
                {!list.length&&<p>{tr('В этой группе нет источников.','No sources in this group.')}</p>}
            </nav>
            {current&&<section className="ctx-source-detail">
                <header><div><h3>{fragmentLabel(current)}</h3><span>{current.source} · {current.role} · ≈{number(current.tokens)} {tr('ток.','tok.')}</span></div>
                    <div className="ctx-raw-actions">
                        <button data-ctx-prev type="button" aria-label={tr('Предыдущая часть','Previous part')} disabled={index<=0} onClick={()=>select(list[index-1].id)}><ChevronLeft size={16}/></button>
                        <button data-ctx-next type="button" aria-label={tr('Следующая часть','Next part')} disabled={index>=list.length-1} onClick={()=>select(list[index+1].id)}><ChevronRight size={16}/></button>
                        <button data-ctx-copy type="button" aria-label={tr('Копировать текст','Copy text')} title={tr('Копировать текст','Copy text')} disabled={!raw?.text} onClick={()=>void copy()}>{copied==='ok'?<Check size={15}/>:<Copy size={15}/>}</button>
                    </div>
                </header>
                <span className="ctx-copy-status" role="status">{copied==='ok'?tr('Скопировано','Copied'):copied==='error'?tr('Не удалось скопировать. Выделите текст вручную.','Copy failed. Select the text manually.'):''}</span>
                {raw?<>{(raw.truncated||current.truncated)&&<p className="ctx-raw-note">{tr('Показана только сохранённая часть текста.','Only the captured portion of this text is shown.')}</p>}<pre tabIndex={0}>{raw.text}</pre></>
                    :<p className="ctx-raw-note" role="status">{!current.available?(report?tr('Текст этой части недоступен.','The text of this part is unavailable.'):tr('Эта часть исходного запроса не сохранилась.','This part of the original request is not available.')):!result||result.id!==current.id?tr('Загрузка…','Loading…'):result.failed?tr('Не удалось прочитать текст.','Could not read the text.'):report?tr('Снимок запроса больше недоступен.','This request snapshot is no longer available.'):tr('Этот предпросмотр недоступен.','This preview is no longer available.')}</p>}
            </section>}
        </div>
    </dialog>;
}

export function ContextInspector({occupancy:o,report:r,session,workspace,connected,loading,failed,onRetry,children}:{
    occupancy:ContextOccupancy|null;report:ContextReport|null;session:string|null;workspace:string;connected:boolean;loading:boolean;failed:boolean;onRetry:()=>void;children:ReactNode
}){
    const [selected,setSelected]=useState<{scope:string;mode:'raw'|'preview';id:string}|null>(null);
    const raw=Boolean(session&&r?.fragments?.length&&r.task_id&&valid(r.step))?r:null;
    const previewEpoch=o?.epoch??raw?.epoch??'';
    const rawScope=JSON.stringify([session,workspace,raw?.epoch,raw?.task_id,raw?.step]);
    const previewScope=JSON.stringify([session,workspace,previewEpoch]);
    const locale=getVeraLocale();
    const rows=useMemo(()=>categories(raw??(o?.preview?.length?null:r),o),[raw,r,o,locale]);
    const previewRows=useMemo(()=>categories(o?.preview?.length||raw?null:r,o),[r,raw,o,locale]);
    const previewParts=useMemo(()=>{
        const actual=o?.preview??[];
        // Older runtime reports can contain counts but no viewable source text.
        // Expose those rows with truthful unavailable metadata (never fabricate raw text).
        const missing=previewRows.filter(row=>!row.fragment).map((row):ContextFragment=>({
            id:'estimate:'+row.kind,kind:row.kind,group:row.kind==='tools'?'tools':row.section==='setup'?'system':'messages',
            role:'—',source:tr('Оценка','Estimate'),tokens:row.tokens,truncated:false,available:false
        }));
        return [...actual,...missing];
    },[o,previewRows,locale]);
    const parts=raw?.fragments??previewParts;
    // A user viewing the clearly labelled persisted preview must not have it
    // replaced by a newly delivered exact request. Keep its mode, but fence all
    // details by the native session/epoch; exact also requires the same task/step.
    const openExact=selected?.mode==='raw'&&selected.scope===rawScope&&Boolean(raw);
    const openPreview=selected?.mode==='preview'&&selected.scope===previewScope&&previewParts.length>0;
    useEffect(()=>{
        if(selected&&!openExact&&!openPreview)setSelected(null);
    },[selected,openExact,openPreview]);
    const tiles=useMemo(()=>tileLayout(rows),[rows]);
    const total=rows.reduce((s,x)=>s+x.tokens,0),win=usableWindow(o),used=o?.used_tokens;
    const pct=win&&valid(used)?Math.round(100*used/win):null,detailsAvailable=parts.length>0;
    const show=(id:string)=>{if(detailsAvailable)setSelected({scope:raw?rawScope:previewScope,mode:raw?'raw':'preview',id});};
    const showRow=(row:Category)=>show(row.fragment?.id??'estimate:'+row.kind);
    return <section className="ctx-panel" id="vera-context-panel" aria-label={tr('Окно контекста','Context window')} tabIndex={-1}>
        <header className="ctx-panel-top"><h2>{tr('Контекст сессии','Session context')}</h2>{detailsAvailable&&<button data-ctx-raw data-ctx-mode={raw?'raw':'preview'} type="button" onClick={()=>show('')}>{raw?tr('Исходный контекст','Raw context'):tr('Предпросмотр','Preview')}</button>}</header>
        {o&&<><div className="ctx-metric"><strong>{pct!==null?'≈'+number(pct)+'%':'≈'+number(o.used_tokens)}</strong><span>{pct!==null?'≈'+number(o.used_tokens)+' / '+number(win!):''} {tr('токенов','tokens')}</span></div>
            <div className="ctx-capacity">{pct!==null&&<i aria-hidden="true" style={{width:Math.min(100,100*o.used_tokens/win!)+'%'}}/>}<AutoCompactionMark occupancy={o} windowSize={win}/></div>
            {win===null&&<p className="ctx-sub">{tr('Окно модели: неизвестно. Настроено в Вере:','Model window: unknown. Configured in Vera:')} {number(o.configured_window)}.</p>}
            {win!==null&&o.window_source!=='slot'&&<p className="ctx-sub">{tr('Размер окна расчётный.','Model window size is estimated.')}</p>}
            {(o.overflow||o.truncated)&&<p className="ctx-sub">{o.overflow?tr('Обязательный контекст не помещается.','Required context does not fit.'):tr('Часть истории за пределами окна.','Some earlier history is outside the window.')}</p>}
        </>}
        {failed&&<p className="ctx-sub" role="status">{tr('Не удалось обновить контекст.','Could not update context.')} <button className="ctx-ref" onClick={onRetry}>{tr('Повторить','Retry')}</button></p>}
        {!o&&!r&&!failed&&<p className="ctx-sub">{!connected?tr('Нет соединения.','Not connected.'):loading?tr('Считаем контекст…','Calculating context…'):tr('Пока нет данных о контексте.','No context data yet.')}</p>}
        {rows.length>0&&<><div className="ctx-chart-caption"><h3>{raw?tr('Состав запроса','Request breakdown'):tr('Состав сессии','Session breakdown')}</h3>
            <p>{raw?tr('Доли последнего запроса, оценка','Estimated shares of the last request'):tr('Текущий предпросмотр, оценка','Current preview, estimated')}</p></div>
            <div className="ctx-treemap">{tiles.map(({row,x,y,w,h})=><button type="button" className="ctx-tile" key={row.kind} data-ctx-tile={row.kind}
                style={{...hue(row.kind),left:x+'%',top:y+'%',width:w+'%',height:h+'%'}} title={row.label+': '+percentText(row.tokens,total)} aria-label={row.label+': '+percentText(row.tokens,total)} onClick={()=>showRow(row)}>
                {w>=24&&h>=32&&<span>{row.label}</span>}{w>=18&&h>=32&&<b>{percentText(row.tokens,total)}</b>}</button>)}</div>
            <div className="ctx-parts">{(['session','setup'] as const).map(section=>{
                const group=rows.filter(row=>row.section===section);if(!group.length)return null;
                return <section key={section}><h3>{section==='session'?tr('Сессия','Session'):tr('Настройка и правила','Setup and rules')}</h3>
                    <ul>{group.map(row=>{const content=<><i/><span>{row.label}</span><b>≈{number(row.tokens)}</b><small>{percentText(row.tokens,total)}</small></>;
                        return <li key={row.kind} style={hue(row.kind)}><button type="button" data-ctx-category={row.kind} onClick={()=>showRow(row)}>{content}</button></li>;})}</ul></section>;
            })}</div></>}
        {o&&<details className="ctx-budget"><summary>{tr('Бюджет контекста','Context budget')}</summary><dl className="ctx-stats">
            <dt>{tr('Резерв ответа','Answer reserve')}</dt><dd>{number(o.answer_reserve)}</dd>{win!==null&&<><dt>{tr('Свободно с учётом резерва','Available after reserve')}</dt><dd>≈{number(Math.max(0,win-o.used_tokens-o.answer_reserve-o.margin))}</dd></>}
            {r&&<><dt>{r.source==='usage'?tr('Вход запроса по данным модели','Input reported by model'):tr('Оценка входа запроса','Estimated request input')}</dt><dd>{r.source==='usage'?'':'≈'}{number(r.input_tokens)}</dd></>}</dl></details>}
        {children}
        {selected&&(openExact||openPreview)&&<RawDialog key={selected.scope} report={openExact?raw:null} epoch={openExact?raw!.epoch:previewEpoch} parts={openExact?parts:previewParts} session={session} workspace={workspace} initial={selected.id} onClose={()=>setSelected(null)}/>}
    </section>;
}
