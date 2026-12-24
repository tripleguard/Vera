import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { ArrowLeft, ChevronLeft, ChevronRight } from 'lucide-react';
import { tr, useVeraLocale } from '../services/i18n';
import './officePreview.css';

type Block = {kind:'paragraph';level:number;text:string} | {kind:'row';table:number;cells:string[]};
type Result = {kind:'word'|'excel';blocks:Block[];sheets:string[];rows:{number:number;cells:string[]}[];more:boolean;clipped:boolean};

// Coalesce rapid sheet/page changes: at most one native parse and only the latest pending selection.
let pendingRead: Promise<void> = Promise.resolve();
function documentBody(blocks:Block[]) {
    const body: ReactNode[]=[];
    for (let i=0;i<blocks.length;) {
        const block=blocks[i]; const start=i++;
        if (block.kind==='paragraph') {
            const Tag=block.level>0?(['h2','h3','h4','h5','h6','h6'] as const)[block.level-1]:'p';
            body.push(<Tag key={start}>{block.text || <br/>}</Tag>);
        } else {
            const rows=[block.cells];
            while(i<blocks.length) {
                const b=blocks[i];if (b.kind!=='row'||b.table!==block.table) break;
                rows.push(b.cells);i++;
            }
            body.push(<div className="office-table-wrap" key={start}><table><tbody>{rows.map((r,j)=><tr key={j}>{r.map((v,k)=><td key={k}>{v}</td>)}</tr>)}</tbody></table></div>);
        }
    }
    return body;
}
function column(n:number){let label='';for(n++;n>0;n=Math.floor((n-1)/26)) label=String.fromCharCode(65+(n-1)%26)+label;return label;}
function explain(err:string,ext:string) {
    if(err==='office_legacy')return ext==='xls'?tr('Для просмотра сохраните эту книгу в формате .xlsx.','Save this workbook as .xlsx to preview it.'):tr('Для просмотра сохраните документ в формате .docx.','Save this document as .docx to preview it.');
    if(err==='office_limit')return tr('Документ превышает лимит встроенного просмотра.','This document exceeds the built-in preview limit.');
    if(err==='office_missing')return tr('Не удалось прочитать файл. Возможно, он был перемещён.','The file could not be read. It may have been moved.');
    if(err==='office_path')return tr('Файл недоступен в этой папке.','This file is not available in this folder.');
    return tr('Не удалось открыть документ. Возможно, он повреждён или защищён паролем.','Unable to open the document. It may be damaged or password-protected.');
}
export default function OfficePreview({root,path,onBack}:{root:string;path:string;onBack:()=>void}) {
    useVeraLocale();
    const [sheet,setSheet]=useState(0),[page,setPage]=useState(0);
    const [revision,refresh]=useState(0);
    const [status,setStatus]=useState<{key:string;result?:Result;error?:string}>({key:''});
    const names=useRef<string[]>([]), body=useRef<HTMLDivElement>(null), back=useRef<HTMLButtonElement>(null);
    const cache=useRef(new Map<string,Result>());
    const key=revision+':'+sheet+':'+page, name=path.split(/[\\/]/).pop() || path;
    const valid=status.key===key, result=valid?status.result:undefined, err=valid?status.error:undefined;
    useLayoutEffect(()=>{back.current?.focus({preventScroll:true});},[]);
    useEffect(()=>{
       const invalidate=()=>{cache.current.clear();refresh(n=>n+1);};
       window.addEventListener('vera-workspace-files-changed',invalidate);
       return ()=>window.removeEventListener('vera-workspace-files-changed',invalidate);
    },[]);
    useEffect(()=>{
       let alive=true;
       const set=(v:Result)=>{if(!alive)return;names.current=v.sheets;setStatus({key,result:v});if(body.current)body.current.scrollTop=0;};
       const hit=cache.current.get(key);
       if(hit)set(hit);else pendingRead=pendingRead.then(async()=>{
          if(!alive)return;
          try {
             if(!window.veraDesktop)throw new Error('office_missing');
             const v=await window.veraDesktop.invoke<Result>('workspace-office-preview',{root,path,sheet,page});
             if(!alive)return;
             cache.current.set(key,v);
             if(cache.current.size>3)cache.current.delete(cache.current.keys().next().value!);
             set(v);
          } catch(reason){if(alive)setStatus({key,error:String(reason)});}
       });
       return ()=>{alive=false;};
    },[root,path,sheet,page,key]);
    const cols=result?Math.max(1,...result.rows.map(r=>r.cells.length)):0;
    const chooseSheet=(s:number)=>{setSheet(s);setPage(0);};
    return <section className="office-preview" aria-label={tr('Просмотр документа','Document preview')} onKeyDown={e=>{if(e.key==='Escape'){e.preventDefault();e.stopPropagation();onBack();}}}>
       <header className="office-heading"><button className="office-preview-back" ref={back} onClick={onBack} title={tr('Назад к файлам','Back to files')} aria-label={tr('Назад к файлам','Back to files')}><ArrowLeft size={16}/></button><strong title={path}>{name}</strong></header>
       {!!names.current.length && <div className="office-workbook" role="tablist" aria-label={tr('Листы книги','Worksheets')}>{names.current.map((label,i)=><button type="button" key={i} role="tab" aria-selected={sheet===i} tabIndex={sheet===i?0:-1} onClick={()=>chooseSheet(i)} onKeyDown={e=>{
           let next=i;const n=names.current.length;if(e.key==='ArrowRight')next=(i+1)%n;else if(e.key==='ArrowLeft')next=(i+n-1)%n;else if(e.key==='Home')next=0;else if(e.key==='End')next=n-1;else return;
           e.preventDefault();chooseSheet(next);(e.currentTarget.parentElement?.children[next] as HTMLButtonElement)?.focus();
       }}>{label}</button>)}</div>}
       <div ref={body} className="office-scroll" aria-busy={!result&&!err} tabIndex={0}>
          {err?<p className="office-notice" role="alert">{explain(err,name.split('.').pop()!.toLowerCase())}</p>:!result?<p className="office-notice" role="status">{tr('Загрузка…','Loading…')}</p>:
           result.kind==='word'?<article className="office-document">{result.blocks.length?documentBody(result.blocks):<p className="office-notice">{tr('Пустой документ','Empty document')}</p>}</article>:
           <div className="office-sheet" role="tabpanel">{result.rows.length?<table><thead><tr><th aria-label={tr('Строка','Row')}/>{Array.from({length:cols},(_,i)=><th scope="col" key={i}>{column(i)}</th>)}</tr></thead><tbody>{result.rows.map((r,i)=><tr key={i}><th scope="row">{r.number}</th>{Array.from({length:cols},(_,j)=><td key={j}>{r.cells[j]??''}</td>)}</tr>)}</tbody></table>:<p className="office-notice">{tr('Пустой лист','Empty sheet')}</p>}</div>}
       </div>
       {result?.clipped && <p className="office-limit" role="status">{tr('Часть данных сокращена для просмотра.','Some content was shortened for preview.')}</p>}
       {(page>0||result?.more) && <nav className="office-pagination" aria-label={tr('Части документа','Document sections')}>
        <button className="office-prev" disabled={!page} title={tr('Предыдущая часть','Previous section')} aria-label={tr('Предыдущая часть','Previous section')} onClick={()=>setPage(p=>p-1)}><ChevronLeft size={15}/></button>
        <span>{tr('Часть','Section')} {page+1}</span><button className="office-next" disabled={!result?.more} title={tr('Следующая часть','Next section')} aria-label={tr('Следующая часть','Next section')} onClick={()=>setPage(p=>p+1)}><ChevronRight size={15}/></button>
       </nav>}
    </section>;
}
