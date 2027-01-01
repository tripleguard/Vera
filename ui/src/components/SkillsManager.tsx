import { useCallback, useEffect, useRef, useState } from 'react';
import { ArrowLeft, ChevronRight, FileText, FolderOpen, GitBranch, Plus, RefreshCw, X } from 'lucide-react';
import { SkillGlyph } from './SkillGlyph';
import { tr, useVeraLocale } from '../services/i18n';
import { listSkills, changedLines, messageForSkillError, skillRequest, SKILL_CATALOG_EVENT, type Discovery, type Mutation, type PreviewAction, type Review, type ReviewAction, type SessionSkill, type SkillEntry } from '../services/skills';
import './SkillsManager.css';

const label=(op:Mutation) => ({
    install:tr('Установить','Install'),create:tr('Создать','Create'),update:tr('Обновить','Update'),
    rollback:tr('Восстановить предыдущую версию','Restore previous version'),enable:tr('Включить','Enable'),
    disable:tr('Отключить','Disable'),remove:tr('Удалить','Remove'),
})[op];
const note=() => tr('Навык добавляет инструкции, а не права. Скрипты не запускаются.','A skill adds instructions, not permissions. Scripts are not run.');
const sourceName=(e:SkillEntry) => e.source==='builtin'?tr('Встроенный','Built-in'):e.origin?.repository?'GitHub':e.managed?tr('Локальный','Local'):tr('Из папки профиля','Profile folder');
type Flow = {page:'catalog'}|{page:'source';tab:'github'|'file'|'text';target?:string}|{page:'choose';discovery:Discovery;target?:string}|{page:'review';data:Review;op:Mutation|'inspect'};
type Props = {session:string|null;active:SessionSkill;global:SessionSkill;onGlobalChanged:()=>Promise<void>;ensureSession:()=>Promise<string|null>;onActivated:(session:string,state:SessionSkill)=>void;incoming:ReviewAction|null;onClose:()=>void};
const bare:Flow={page:'catalog'};
const maxFile=64*1024;
const template='---\nname: \ndescription: \n---\n\n';
async function cancelPreview(token:string) {
    try {const result=await skillRequest<{ok:boolean;cancelled:boolean}>({type:'cancel',token});if(!result?.ok)throw Error();}
    catch {throw Error('cancel_preview_failed');}
}
export default function SkillsManager({session,active,global,onGlobalChanged,ensureSession,onActivated,incoming,onClose}:Props) {
    useVeraLocale();
    const [list,setList]=useState<SkillEntry[]|null>(null),[warnings,setWarnings]=useState<string[]>([]);
    const [flow,setFlow]=useState<Flow>(bare),[selected,setSelected]=useState<string|null>(null);
    const [alternates,setAlternates]=useState<{discovery:Discovery;target?:string}|null>(null),[completed,setCompleted]=useState(false);
    const [url,setUrl]=useState(''),[content,setContent]=useState(''),[mode,setMode]=useState('');
    const [scope,setScope]=useState<'session'|'global'>('session');
    const chosen=scope==='global'?global:active;
    const [status,setStatus]=useState(''),[error,setError]=useState(''),[busy,setBusy]=useState(false),[discard,setDiscard]=useState<'back'|'close'|null>(null);
    const ticket=useRef(0),working=useRef(false),mounted=useRef(false),dirty=useRef(false),returnFocus=useRef<HTMLElement|null>(null);
    const uncommitted=useRef<string|null>(null);
    const revoke=useCallback(async()=>{const token=uncommitted.current;if(!token)return;
        await cancelPreview(token);if(uncommitted.current===token)uncommitted.current=null;
    },[]);
    const focusTarget=useRef<HTMLHeadingElement>(null),folder=useRef<HTMLInputElement>(null),file=useRef<HTMLInputElement>(null);
    const skill=list?.find(s=>s.name===selected);
    const draftEditing=flow.page==='source' && flow.tab==='text';
    const refresh=useCallback(async()=>{
        const result=await listSkills();
        if(mounted.current){setList(result.skills);setWarnings(result.warnings);}
    },[]);
    useEffect(()=>{mounted.current=true;if(!incoming)void refresh().catch(e=>{if(mounted.current)setError(messageForSkillError(e));});
        return ()=>{mounted.current=false;ticket.current++;working.current=false;
            const token=uncommitted.current;uncommitted.current=null;
            if(token)void cancelPreview(token).catch(()=>{});
        };},[refresh,incoming]);
    useEffect(()=>{if(folder.current)folder.current.setAttribute('webkitdirectory','');},[flow]);
    useEffect(()=>{if(!incoming && flow.page!=='catalog')focusTarget.current?.focus();},[flow.page,incoming]);
    const run=useCallback(async(fn:(current:()=>boolean)=>Promise<void>)=>{
        if(working.current)return;
        const id=++ticket.current; const current=()=>mounted.current && id===ticket.current;
        working.current=true;setBusy(true);setError('');setStatus('');
        try{await fn(current);}catch(e){if(current())setError(messageForSkillError(e));}
        finally{if(current()){working.current=false;setBusy(false);}}
    },[]);
    function toCatalog() {
        ++ticket.current;working.current=false;setBusy(false);setFlow(bare);setAlternates(null);setContent('');setUrl('');dirty.current=false;
        setError('');setDiscard(null);
        requestAnimationFrame(()=>{const el=returnFocus.current;if(el?.isConnected)el.focus();else focusTarget.current?.focus();});
    }
    function leave(where:'back'|'close',discardAccepted=false) {
        if(flow.page==='review'&&working.current)return;
        const backToDraft=!incoming && where==='back'&&flow.page==='review'&&dirty.current&&!discardAccepted;
        if(!incoming && dirty.current&&!backToDraft&&!discardAccepted){setDiscard(where);return;}
        const finish=()=>{
            if(backToDraft && flow.page==='review'){
                setFlow({page:'source',tab:'text',target:flow.op==='update'?flow.data.skill.name:undefined});return;
            }
            dirty.current=false;
            if(incoming||where==='close')onClose();else toCatalog();
        };
        if(flow.page==='review'){
            void run(async current=>{await revoke();if(current())finish();});
        }else finish();
    }
    const showPreview=useCallback(async(a:PreviewAction,current:()=>boolean)=>{
        await revoke();
        if(!current())return;
        const data=await skillRequest<Review>(a);
        const token=data?.preview_token||data?.previewToken;
        // A late preview may complete after the card is replaced or the user navigates
        // away. Only its own token is revoked, never the active card's token.
        if(!current()||!data?.skill||typeof data.content!=='string'||!token){
            if(token)await cancelPreview(token);
            if(current())throw Error('invalid_preview');
            return;
        }
        uncommitted.current=token;
        setFlow({page:'review',data,op:a.operation});
    },[revoke]);
    const discover=useCallback(async(request:{type:'discover';url:string}|{type:'refresh';name:string},current:()=>boolean,target?:string)=>{
        const data=await skillRequest<Discovery>(request);
        if(!current())return;
        if(!data?.paths?.length)throw Error('missing_skill');
        setAlternates(data.paths.length>1?{discovery:data,target}:null);
        const path=data.paths.length===1?data.paths[0]:typeof data.recommended==='string'&&data.paths.includes(data.recommended)?data.recommended:null;
        if(path===null){setFlow({page:'choose',discovery:data,target});return;}
        await showPreview({type:'preview',operation:target?'update':'install',name:target,repository:data.repository,revision:data.revision,reference:data.reference,path},current);
    },[showPreview]);
    useEffect(()=>{
        if(!incoming)return;
        void run(current=>incoming.type==='preview'?showPreview(incoming,current):discover(incoming,current,incoming.type==='refresh'?incoming.name:undefined));
    },[incoming,run,discover,showPreview]);
    function enterSource(tab:'github'|'file'|'text',target?:string) {
        returnFocus.current=document.activeElement as HTMLElement;setFlow({page:'source',tab,target});setDiscard(null);setUrl('');setContent(tab==='text'&&!target?template:'');dirty.current=false;setError('');setStatus('');
    }
    function select(name:string){setSelected(s=>s===name?null:name);setScope(global?.name===name?'global':'session');setMode('');setError('');setStatus('');}
    function inspect(s:SkillEntry){
        returnFocus.current=document.activeElement as HTMLElement;
        void run(async current=>{const data=await skillRequest<Review>({type:'inspect',name:s.name});
            if(!data?.skill||typeof data.content!=='string')throw Error('missing_skill');
            if(current())setFlow({page:'review',data,op:'inspect'});});
    }
    function mutate(a:PreviewAction){returnFocus.current=document.activeElement as HTMLElement;void run(current=>showPreview(a,current));}
    async function readFile(files:FileList|null,fromFolder:boolean,target?:string){
        if(!files?.length)return;
        let f:File|undefined;
        if(fromFolder) {
            for(let i=0;i<files.length;i++){const candidate=files[i];if(/^[^/]+\/SKILL\.md$/i.test(candidate.webkitRelativePath)){f=candidate;break;}}
        }else f=files[0];
        if(!f){setError(tr('В корне выбранной папки нет SKILL.md.','No SKILL.md at the root of this folder.'));return;}
        if(f.size>maxFile){setError(messageForSkillError('too_large'));return;}
        await run(async current=>{const content=new TextDecoder('utf-8',{fatal:true,ignoreBOM:true}).decode(await f.arrayBuffer());
            if(current())await showPreview({type:'preview',operation:target?'update':'install',name:target,content},current);
        });
    }
    function confirm(data:Review){
        const token=data.preview_token||data.previewToken;
        if(!token || uncommitted.current!==token || discard || flow.page!=='review'||flow.op==='inspect')return;
        const requested=flow.op;
        void run(async current=>{
            // Transfer the token to Commit synchronously so navigation cleanup can't
            // race a confirmed commit. Never reuse this token on an uncertain outcome.
            if(uncommitted.current!==token)throw Error('stale_preview');
            uncommitted.current=null;
            try{
                const result=await skillRequest<{ok:boolean;name:string}>({type:'commit',token});
                if(!result?.ok)throw Error('unconfirmed');
                window.dispatchEvent(new Event(SKILL_CATALOG_EVENT));
                if(!current())return;
                if(incoming){dirty.current=false;setCompleted(true);setFlow(bare);}
                else {setSelected(requested==='remove'?null:result.name);toCatalog();}
                setStatus(tr('Готово: ','Done: ')+result.name);
            }catch(e){await cancelPreview(token).catch(()=>{});throw e;}
            finally{
                if(current()){dirty.current=false;setFlow(bare);}
                if(!incoming)await refresh();
            }
        });
    }
    function activate(s:SkillEntry){
        void run(async current=>{
            if(scope==='global'){
                const state=await skillRequest<SessionSkill>({type:'set_global',name:chosen?.name===s.name?null:s.name,mode:mode.trim()||null});
                await onGlobalChanged();
                if(current())setStatus(state?tr('Применён ко всем чатам без локальных переопределений.','Applied to all chats without local overrides.'):tr('Глобальный навык выключен.','Global skill turned off.'));
                return;
            }
            const id=session||await ensureSession();if(!id)return;
            const state=await skillRequest<SessionSkill>({type:'set_session',session_id:id,name:chosen?.name===s.name?null:s.name,mode:mode.trim()||null});
            if(current()){onActivated(id,state);setStatus(state?tr('Применён только в этом чате.','Applied to this chat only.'):tr('Навык больше не активен в этом чате.','Skill is no longer active in this chat.'));}
        });
    }
    function inherit(){
        if(!session)return;
        void run(async current=>{
            const state=await skillRequest<SessionSkill>({type:'inherit_session',session_id:session});
            if(current()){onActivated(session,state);setStatus(tr('Используются настройки всех чатов.','Following the all-chat setting.'));}
        });
    }
    const title=incoming?tr('Навык · запрос Веры','Skill · Vera request'):flow.page==='catalog'?tr('Навыки','Skills'):flow.page==='source'?tr('Добавить навык','Add a skill'):flow.page==='choose'?tr('Выберите навык','Choose a skill'):flow.op==='inspect'?flow.data.skill.title:tr('Проверка изменений','Review changes');
    return <section className={'skills-view skills-manager no-drag-region'+(incoming?' sm-inline':'')} aria-label={tr('Навыки','Skills')} onKeyDown={e=>{
        if(e.key==='Escape'&&!e.nativeEvent.isComposing){e.preventDefault();e.stopPropagation();if(discard)setDiscard(null);else leave(flow.page==='catalog'?'close':'back');}
    }}>
        <header className="skills-header">
            <div className="sm-title">{!incoming&&flow.page!=='catalog'&&<button type="button" className="sm-icon" aria-label={tr('Назад','Back')} disabled={busy} onClick={()=>leave('back')}><ArrowLeft size={17}/></button>}
                <h2 tabIndex={-1} ref={focusTarget}>{title}</h2></div>
            <div className="skills-header-actions">
                {!incoming&&flow.page==='catalog'&&<button type="button" aria-label={tr('Обновить список','Refresh list')} title={tr('Обновить','Refresh')} disabled={busy} onClick={()=>void run(()=>refresh())}><RefreshCw size={15}/></button>}
                <button type="button" aria-label={tr('Закрыть','Close')} title={tr('Закрыть','Close')} disabled={busy&&flow.page==='review'} onClick={()=>leave('close')}><X size={16}/></button>
            </div>
        </header>
        <div className="sm-scroll"><div className="sm-body">
        {error&&<p role="alert" className="sm-error">{error}</p>}
        {(busy||status)&&<p role="status" className="sm-notice">{busy?tr('Проверяем…','Checking…'):status}</p>}
        {discard&&<div className="sm-discard" role="alert"><strong>{tr('Выйти без сохранения черновика?','Discard your unsaved draft?')}</strong><div className="sm-actions">
            <button type="button" disabled={busy} onClick={()=>setDiscard(null)}>{tr('Продолжить редактирование','Keep editing')}</button>
            <button type="button" disabled={busy} onClick={()=>leave(discard,true)}>{tr('Не сохранять','Discard')}</button></div></div>}
        {!incoming&&flow.page==='catalog'&&<>
            <div className="sm-intro"><div><p className="sm-kicker">{tr('Библиотека','Library')}</p><h3>{tr('Инструкции для Веры','Instructions for Vera')}</h3>
                <p>{tr('Добавьте SKILL.md из GitHub или с компьютера.','Add a SKILL.md from GitHub or your computer.')}</p></div>
                <button type="button" className="sm-primary" onClick={()=>enterSource('github')} disabled={busy}><Plus size={15}/>{tr('Добавить','Add skill')}</button></div>
            {warnings.map((w,i)=><p key={i} className="sm-notice">{warningLabel(w)}</p>)}
            <p className="sm-kicker">{tr('Установлены','Installed')}{list && ' · '+list.length}</p>
            {!list&&!error&&<p role="status">{tr('Загрузка…','Loading…')}</p>}{list?.length===0&&<p>{tr('Навыков пока нет.','No skills yet.')}</p>}
            <div className="sm-list">{list?.map(s=><article key={s.name} data-skill-id={s.name} className="sm-entry">
                <button type="button" className="sm-entry-head" aria-expanded={selected===s.name} onClick={()=>select(s.name)} disabled={busy}>
                    <i className="skill-card-icon"><SkillGlyph name={s.name} size={24}/></i><span><strong>{s.title||s.name}</strong><small>@{s.name} · {sourceName(s)}{s.enabled===false?' · '+tr('Отключён','Disabled'):''}</small></span><ChevronRight size={16} className={selected===s.name?'open':''}/></button>
                {skill===s&&<div className="sm-detail"><p>{s.description}</p>
                    <div className="sm-actions"><button type="button" disabled={busy} onClick={()=>inspect(s)}>{tr('Открыть SKILL.md','View SKILL.md')}</button>
                    {s.managed&&s.source!=='builtin'&&<>
                        <button type="button" disabled={busy} onClick={()=>{if(s.origin?.repository){returnFocus.current=document.activeElement as HTMLElement;void run(current=>discover({type:'refresh',name:s.name},current,s.name));}else enterSource('file',s.name);}}>{label('update')}</button>
                        <button type="button" disabled={busy} onClick={()=>mutate({type:'preview',operation:s.enabled===false?'enable':'disable',name:s.name})}>{label(s.enabled===false?'enable':'disable')}</button>
                        {s.can_rollback&&<button type="button" disabled={busy} onClick={()=>mutate({type:'preview',operation:'rollback',name:s.name})}>{label('rollback')}</button>}
                        <button type="button" disabled={busy} onClick={()=>mutate({type:'preview',operation:'remove',name:s.name})}>{label('remove')}</button>
                    </>}</div>
                    {s.enabled!==false&&<div className="sm-session">
                        <select aria-label={tr('Где применять навык','Skill scope')} value={scope} disabled={busy}
                            onChange={e=>{setScope(e.target.value==='global'?'global':'session');setMode('');}}>
                            <option value="session">{tr('Этот чат','This chat')}</option><option value="global">{tr('Все чаты','All chats')}</option>
                        </select>
                        {s.argument_hint&&chosen?.name!==s.name&&<label>{tr('Режим','Mode')}<input value={mode} onChange={e=>setMode(e.target.value)} placeholder={s.argument_hint} maxLength={64}/></label>}
                        <button type="button" disabled={busy} onClick={()=>activate(s)}>{scope==='global'?
                            (chosen?.name===s.name?tr('Выключить во всех чатах','Turn off in all chats'):tr('Применить ко всем чатам','Apply to all chats')):
                            (chosen?.name===s.name?tr('Выключить в чате','Turn off in chat'):tr('Применить к чату','Apply to chat'))}</button>
                        {session&&global?.name===s.name&&active?.scope!=='global'&&scope==='session'&&<button type="button" disabled={busy} onClick={inherit}>{tr('Как во всех чатах','Use all-chat setting')}</button>}
                    </div>}
                </div>}
            </article>)}</div>
        </>}
        {flow.page==='source'&&<>
            <div className="sm-tabs" aria-label={tr('Источник','Source')}>{(['github','file','text'] as const).map(t=><button type="button" key={t} aria-pressed={t===flow.tab} disabled={busy} onClick={()=>{setError('');setFlow({...flow,tab:t});}}>{t==='github'?'GitHub':t==='file'?tr('С компьютера','From computer'):tr('Текст','Write or paste')}</button>)}</div>
            {flow.tab==='github'?<form className="sm-form" onSubmit={e=>{e.preventDefault();void run(current=>discover({type:'discover',url:url.trim()},current,flow.target));}}>
                <label>{tr('Ссылка на GitHub','GitHub URL')}<input type="url" required autoComplete="off" spellCheck={false} value={url} onChange={e=>setUrl(e.target.value)} placeholder="https://github.com/owner/repository" maxLength={2048}/></label>
                <p>{tr('Публичный репозиторий или ссылка на папку. Вы увидите точный коммит и текст до установки.','Use a public repository or folder link. Review the exact commit and text before installing.')}</p>
                <button className="sm-primary" disabled={busy||!url.trim()}>{tr('Посмотреть навыки','Find skills')}</button>
            </form>:flow.tab==='file'?<div className="sm-form"><h3>{tr('Выберите SKILL.md','Choose a SKILL.md')}</h3>
                <p>{tr('Из папки читается только корневой SKILL.md. Скрипты и соседние файлы не импортируются.','Only the root SKILL.md is read from a folder. Scripts and other files are not imported.')}</p>
                <div className="sm-actions"><button type="button" disabled={busy} onClick={()=>file.current?.click()}><FileText size={15}/>{tr('Выбрать файл','Choose file')}</button>
                <button type="button" disabled={busy} onClick={()=>folder.current?.click()}><FolderOpen size={15}/>{tr('Выбрать папку','Choose folder')}</button></div>
                <input hidden ref={file} type="file" accept=".md,text/markdown" onChange={e=>{void readFile(e.target.files,false,flow.target);e.target.value='';}}/>
                <input hidden ref={folder} type="file" onChange={e=>{void readFile(e.target.files,true,flow.target);e.target.value='';}}/></div>
                :<form className="sm-form" onSubmit={e=>{e.preventDefault();void run(current=>showPreview({type:'preview',operation:flow.target?'update':'install',name:flow.target,content},current));}}>
                <label>SKILL.md<textarea rows={10} value={content} maxLength={65536} spellCheck={false} placeholder={template} onChange={e=>{setContent(e.target.value);dirty.current=true;}}/></label>
                <p>{tr('Начните с полей name и description между строками ---, затем напишите инструкции.','Start with name and description between --- lines, followed by the instructions.')}</p>
                <button className="sm-primary" disabled={busy||!content.trim()}>{tr('Предпросмотр','Preview')}</button></form>}
            <p className="sm-foot">{note()}</p>
        </>}
        {flow.page==='choose'&&<><p>{tr('В репозитории несколько навыков. Выберите один для предпросмотра.','This repository contains multiple skills. Choose one to review.')}</p>
            <div className="sm-list">{flow.discovery.paths.map(path=><button key={path} type="button" className="sm-path" disabled={busy} onClick={()=>void run(current=>showPreview({type:'preview',operation:flow.target?'update':'install',name:flow.target,repository:flow.discovery.repository,revision:flow.discovery.revision,reference:flow.discovery.reference,path},current))}><GitBranch size={16}/><code>{path?path+'/':''}SKILL.md</code><ChevronRight size={15}/></button>)}</div></>}
        {flow.page==='review'&&alternates && <button type="button" disabled={busy||!!discard} onClick={()=>void run(async current=>{await revoke();if(current())setFlow({page:'choose',...alternates});})}>{tr('Выбрать другой навык','Choose a different skill')}</button>}
        {incoming && flow.page==='catalog' && !busy && !completed && error && <button type="button" onClick={()=>void run(current=>incoming.type==='preview'?showPreview(incoming,current):discover(incoming,current,incoming.type==='refresh'?incoming.name:undefined))}>{tr('Заново проверить','Review again')}</button>}
        {flow.page==='review'&&<ReviewSheet review={flow.data} op={flow.op} busy={busy||!!discard} onConfirm={()=>confirm(flow.data)} onBack={()=>leave('back')}/>}
        {draftEditing && dirty.current&&<small className="sm-foot">{tr('Черновик не сохранён','Unsaved draft')}</small>}
        </div></div>
    </section>;
}

function warningLabel(w:string) {
    if(w==='scripts_ignored')return tr('Скрипты репозитория не импортируются.','Repository scripts are not imported.');
    if(w==='unsupported_files_ignored')return tr('Файлы неподдерживаемых форматов пропущены.','Files in unsupported formats were skipped.');
    if(w==='review_compatibility')return tr('Проверьте требования совместимости автора.','Review the compatibility requirements from the author.');
    if(w==='unknown_tools_ignored')return tr('Недоступные инструменты будут пропущены.','Unavailable tools will be ignored.');
    if(w==='skill_tool_policy_changed')return tr('Изменился список разрешённых инструментов навыка. Проверьте его перед подтверждением.','The skill’s tool restrictions changed. Review them before confirming.');
    if(w==='skill_source_changed')return tr('Меняется источник установленного навыка.','The installed skill will change source.');
    if(w.startsWith('legacy_name_conflict:'))return tr('Конфликт имён в профиле: ','Name conflict in profile: ')+w.slice(w.indexOf(':')+1);
    return w;
}

function ReviewSheet({review:r,op,busy,onConfirm,onBack}:{review:Review;op:Mutation|'inspect';busy:boolean;onConfirm:()=>void;onBack:()=>void}){
    const [showDiff,setShowDiff]=useState(false);
    const s=r.skill,origin=r.source||s.origin;
    const licenseFiles=r.files?.filter(f=>/(^|\/)(license|licence|copying)(\.|$)/i.test(f.path)).map(f=>f.path);
    const field=(name:string,value?:string|null)=>value?<div key={name}><dt>{name}</dt><dd>{value}</dd></div>:null;
    return <div className="skill-review"><p className="sm-kicker">{op==='inspect'?tr('Установленный навык','Installed skill'):label(op)}</p><h3>{s.title||s.name}</h3>
        <p>{s.description}</p>
        {origin?.repository && <p className="sm-origin"><code>{origin.repository}/{origin.path?origin.path+'/':''}SKILL.md</code> · <code title={origin.revision}>{origin.revision?.slice(0,12)}</code></p>}
        <p className="sm-foot">{note()}</p>
        {r.warnings?.map((w,i)=><p className="sm-notice" key={i}>{warningLabel(w)}</p>)}
        <details open={op==='inspect'}><summary>{tr('Источник, совместимость и полный текст','Source, compatibility and full text')}</summary><dl className="sm-meta">
            {field(tr('Идентификатор','Identifier'),'@'+s.name)}
            {field(tr('Источник','Source'),origin?.repository||origin?.kind||sourceName(s))}
            {field(tr('Путь','Path'),origin?.repository?(origin.path?origin.path+'/':'')+'SKILL.md':origin?.path)}{field(tr('Коммит Git','Git commit'),origin?.repository?origin.revision:undefined)}
            {field(tr('Отпечаток','Fingerprint'),r.revision||s.revision)}
            {field(tr('Лицензия','License'),s.license||(licenseFiles?.length?licenseFiles.join(', '):tr('Не указана','Not specified')))}
            {field(tr('Совместимость','Compatibility'),s.compatibility||tr('Не указана автором','Not specified by author'))}
            {field(tr('Заявленные инструменты','Declared tools'),s.allowed_tools?.join(', '))}
            {field(tr('Режимы','Modes'),s.argument_hint)}
        </dl>
        {r.files&&r.files.length>0&&<details><summary>{tr('Состав и контрольные суммы','Files and checksums')} · {r.files.length}</summary><ul className="sm-files">{r.files.map(f=><li key={f.path}><code>{f.path}</code> · {f.size} B {f.change}<small>{f.sha256}</small></li>)}</ul></details>}
        {typeof r.previousContent==='string'&&r.previousContent!==r.content&&<>
            <details onToggle={e=>setShowDiff(e.currentTarget.open)}><summary>{tr('Что изменится в тексте','Text changes')}</summary>{showDiff&&<pre tabIndex={0}>{changedLines(r.previousContent,r.content)}</pre>}</details>
            <details><summary>{tr('Предыдущий SKILL.md','Previous SKILL.md')}</summary><pre>{r.previousContent}</pre></details></>}
        <h4>SKILL.md</h4><pre tabIndex={0} dir="auto">{r.content}</pre></details>
        <div className="sm-actions sm-confirm"><button type="button" disabled={busy} onClick={onBack}>{op==='inspect'?tr('Назад','Back'):tr('Отмена','Cancel')}</button>
            {op!=='inspect'&&<button type="button" className="sm-primary" disabled={busy} onClick={onConfirm}>{label(op)}</button>}</div>
    </div>;
}
