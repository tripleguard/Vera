import { Fragment, memo, useRef, useState } from 'react';
import { ChevronRight, Copy } from 'lucide-react';
import { tr, useVeraLocale } from '../services/i18n';
import type { ToolStep } from '../services/toolActivity';
import { actionTitle, exitCode, inputLine, kind, outputText, summary } from './toolPresentation';
import './toolActivity.css';

function stateText(state: string) {
    switch (state) {
        case 'running': return tr('Выполняется', 'Running');
        case 'ok': return '';
        case 'error': case 'failed': return tr('Ошибка', 'Failed');
        case 'cancelled': return tr('Остановлено', 'Stopped');
        case 'partial': return tr('Частично', 'Partial');
        case 'needs_input': return tr('Нужно уточнение', 'Needs input');
        default: return tr('Без результата', 'No result');
    }
}

function ToolText({ text, input }: { text: string; input?: boolean }) {
    const ref=useRef<HTMLPreElement>(null);
    const [feedback,setFeedback]=useState('');
    const label=input?tr('Скопировать запрос','Copy request'):tr('Скопировать вывод','Copy output');
    return <div className={'vera-tool-text '+(input?'is-input':'is-output')}>
        <pre ref={ref} tabIndex={0} aria-label={input?tr('Запрос','Request'):tr('Вывод','Output')}>{text}</pre>
        <button type="button" className="vera-tool-copy" title={feedback||label} aria-label={feedback||label}
            onClick={async()=>{try{await navigator.clipboard.writeText(text);setFeedback(tr('Скопировано','Copied'));}
            catch{if(ref.current){const r=document.createRange();r.selectNodeContents(ref.current);const s=window.getSelection();s?.removeAllRanges();s?.addRange(r);setFeedback(tr('Выделено: Ctrl+C','Selected: Ctrl+C'));}}}}
            onBlur={()=>setFeedback('')}><Copy aria-hidden="true" size={13}/></button>
        {feedback&&<span className="sr-only" role="status">{feedback}</span>}
    </div>;
}

function ActionRow({step:s,fallback,en}:{step:ToolStep;fallback:string;en:boolean}){
    const [open,setOpen]=useState(false);
    const state=s.outcome??fallback, code=exitCode(s), request=inputLine(s,en);
    const status=code!=null && code!==0 ? tr('Код выхода ','Exit code ')+code : stateText(state);
    const output=outputText(s);
    return <details className="vera-tool-step" data-outcome={state}
        data-action={kind(s.name)==='browser' && request ? s.args?.split(':')[0] : undefined}
        onToggle={e=>{if(e.target===e.currentTarget)setOpen(e.currentTarget.open)}}>
        <summary><span className="vera-tool-kind">{actionTitle(s,en)}</span>
            {request&&<code className="vera-tool-inline">{request.split('\n',1)[0]}</code>}
            {status&&<span className="vera-tool-state">{status}</span>}
            <ChevronRight className="vera-tool-chevron" size={12} aria-hidden="true"/></summary>
        {open&&<div className="vera-tool-detail">
            {s.historical ? <p>{tr('В истории сохранён итог. Команда и вывод не записываются на диск.','History keeps the outcome. The command and output are not saved to disk.')}</p> :
                <>{(request||output)&&<div className="vera-tool-transcript">
                    {request&&<ToolText input text={request}/>}
                    {output&&<ToolText text={output}/>}
                </div>}
                {!output&&<p>{state==='running'?tr('Ожидаю результат…','Waiting for the result…'):tr('Нет вывода.','No output.')}</p>}
                {s.clipped&&<p>{tr('Показана только часть вывода.','Only part of the output is shown.')}</p>}</>}
            {s.errorCode&&<small>{s.errorCode}</small>}
        </div>}
    </details>;
}

export const ToolActivity=memo(function ToolActivity({steps,thoughts=[],fallback='unknown',continuing=false}:
    {steps:ToolStep[];thoughts?:number[];fallback?:string;continuing?:boolean}){
    const {locale}=useVeraLocale(), en=locale==='en';
    const [open,setOpen]=useState(false);
    if(!steps.length)return null;
    const running=steps.find(s=>!s.outcome && fallback==='running');
    const trouble=steps.find(s=>['failed','error'].includes(s.outcome??fallback))??steps.find(s=>!['ok','running'].includes(s.outcome??fallback));
    return <div className="vera-workspace-message-row vera-tool-activity" role="group" aria-label={tr('Действия Веры','Vera’s actions')}>
        <details className="vera-tool-group" onToggle={e=>{if(e.target===e.currentTarget)setOpen(e.currentTarget.open)}}>
            <summary>{summary(steps,en).map(({verb,item},i)=><span className="vera-tool-count" key={i}>
                {i>0&&<span aria-hidden="true" className="vera-tool-sep"> · </span>}{verb&&verb+' '}<strong>{item}</strong></span>)}
                {trouble&&<span className="vera-tool-warning">{stateText(trouble.outcome??fallback)}</span>}
                <ChevronRight className="vera-tool-chevron" size={12} aria-hidden="true"/></summary>
            {open&&<div className="vera-tool-timeline">
                {steps.map((s,i)=><Fragment key={s.key}>
                    {thoughts.includes(i)&&<p className="vera-tool-thought">{tr('Мысль','Thought')}</p>}
                    <ActionRow step={s} en={en} fallback={fallback}/></Fragment>)}
                {thoughts.includes(steps.length)&&<p className="vera-tool-thought">{tr('Мысль','Thought')}</p>}</div>}
        </details>
        {(running||continuing)&&<span className="vera-tool-live" role="status" data-turn-status>
            {running ? tr('Выполняется: ','Running: ')+(inputLine(running,en)&&kind(running.name)==='browser'?inputLine(running,en):actionTitle(running,en))
                :tr('Продолжаю работу…','Continuing…')}</span>}
    </div>;
});