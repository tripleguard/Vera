import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { BookOpen, File, Plus, Trash2, X } from 'lucide-react';
import { veraFetch } from '../services/agentTransport';
import { useVeraLocale } from '../services/i18n';
import { SettingsSelect, SettingsSwitch } from './SettingsControls';
import './scheduledTasks.css';

type Task = {
    id: string; name?: string; task_text: string; time: string; recurring: string;
    enabled: boolean; agent_task?: boolean; notify_only?: boolean; monitor?: boolean; created_at: string;
    interval_minutes: number; target_date: string | null; last_status?: string; last_result?: string; last_error?: string;
};
type Translate = (ru: string, en: string) => string;

function templates(t: Translate) {
    const item = (name: string, task_text: string, time: string, recurring = 'daily', interval_minutes = 0) =>
        ({name, task_text, time, recurring, notify_only:false, interval_minutes});
    return [
        item(t('Утренняя сводка','Morning briefing'),t('Пришли главные новости','Send top news'),'08:00','daily'),
        item(t('Мини-урок','Mini lesson'),t('Подготовь короткий урок английского с тремя фразами, переводом и упражнением. Меняй тему каждый день.','Teach three English phrases with translations and an exercise. Vary the topic daily.'),'18:30'),
        item(t('Идея для ужина','Dinner idea'),t('Предложи простой ужин на двоих за 30 минут. Укажи продукты, количества и шаги.','Suggest a 30-minute dinner for two with quantities and steps.'),'17:00'),
        item(t('Начало рабочего дня','Workday kickoff'),t('Предложи план рабочего дня с блоками для фокусной работы и перерывами. Не придумывай встречи.','Draft a workday plan with focus blocks and breaks. Do not invent meetings.'),'09:00','weekdays'),
        item(t('Новости технологий','Tech briefing'),t('Пришли ИТ-новости','Send tech news'),'10:00','weekdays'),
        item(t('История дня','On this day'),t('Найди интересное историческое событие на сегодняшнюю дату и кратко объясни его значение. Приложи ссылку на источник.','Find a historical event on this date, explain its significance and cite the source.'),'13:00','weekdays'),
        item(t('Идея для проекта','Project idea'),t('Придумай небольшой проект на вечер и составь план из пяти шагов. Не повторяй прошлые идеи.','Suggest an evening project and outline five steps. Avoid previous ideas.'),'17:45','weekdays'),
        item(t('Планы на выходные','Weekend plans'),t('Подбери три недорогих занятия на выходной с оценкой времени и списком необходимого.','Suggest three low-cost weekend activities with time estimates and supplies.'),'10:00','weekends'),
        item(t('Список покупок','Shopping list'),t('Составь меню на два дня для двоих и общий список покупок по категориям.','Plan two days of meals for two and group the groceries by category.'),'11:00','weekends'),
        item(t('Разминка для ума','Brain teaser'),t('Придумай короткую логическую задачу. Дай подсказку и отдельно объясни решение.','Create a short logic puzzle, a hint and a separate explanation.'),'12:00','interval',60)
    ];
}

function timestamp() {
    const d = new Date();
    return [d.getFullYear(), d.getMonth()+1, d.getDate(), d.getHours(), d.getMinutes()].map(n=>String(n).padStart(2,'0')).join('-');
}

export function ScheduledTasks({closeAction,onClose,openChat}: {
    openChat:(id:string)=>Promise<boolean>;
    closeAction: {current:(next?:()=>void)=>Promise<void>}; onClose:()=>void;
}) {
    const {t} = useVeraLocale();
    const [tasks,setTasks] = useState<Task[]>();
    const [draft,setDraft] = useState<Task>();
    const [picker,setPicker] = useState(false);
    const [query,setQuery] = useState('');
    const [error,setError] = useState('');
    const [busy,setBusy] = useState(false);
    const [saved,setSaved] = useState(false);
    const [reload,setReload] = useState(0);
    const page = useRef<HTMLDivElement>(null);
    const drawer = useRef<HTMLDivElement>(null);
    const previous = useRef<HTMLElement | null>(null);
    const existing = tasks?.find(task=>task.id===draft?.id);
    const creating = !existing;
    const frequencies = [
        {value:'once',label:t('Один раз','Once')}, {value:'daily',label:t('Ежедневно','Daily')},
        {value:'weekdays',label:t('По будням','Weekdays')}, {value:'weekends',label:t('По выходным','Weekends')},
        {value:'interval',label:t('С интервалом','Interval')}
    ];
    const schedule = (task:Task) => task.recurring==='interval' ? t('Каждые ','Every ')+task.interval_minutes+t(' мин',' min')
        : [frequencies.find(f=>f.value===task.recurring)?.label,task.recurring==='once' && task.target_date,task.time].filter(Boolean).join(' · ');
    const valid = draft && draft.task_text.trim() && (draft.recurring==='interval'
        ? Number.isInteger(draft.interval_minutes) && draft.interval_minutes>0 && draft.interval_minutes<=43200 : draft.time);
    const choices = templates(t).filter(item=>(item.name+' '+item.task_text).toLowerCase().includes(query.trim().toLowerCase()));
    const title = t('Новая регулярная задача','New scheduled task');
    const failed = t('Не удалось загрузить расписание.','Could not load the schedule.');
    useEffect(()=>{
        const controller = new AbortController();
        veraFetch('/api/heartbeat-tasks',{signal:controller.signal}).then(async res=>{
            const data = await res.json();
            if (!res.ok || !Array.isArray(data)) throw Error(failed);
            if (!controller.signal.aborted) setTasks(data);
        }).catch(()=>{if (!controller.signal.aborted) setError(failed)});
        return ()=>controller.abort();
    },[reload,failed]);

    const editing = !!draft;
    useLayoutEffect(()=>{
        if (editing) {
            previous.current = document.activeElement as HTMLElement;
            drawer.current?.focus();
        } else (previous.current?.isConnected ? previous.current : page.current)?.focus();
    },[editing]);
    useLayoutEffect(()=>{
        closeAction.current = async next=>{
            if (busy) return;
            onClose();
            next?.();
        };
        function keyboard(e:KeyboardEvent) {
            if (e.defaultPrevented || document.querySelector('.settings-control-popup')) return;
            if (e.key==='Escape') {
                e.preventDefault();
                if (busy) return;
                if (editing) {setDraft(undefined); setError('');}
                else onClose();
            }
            if (e.key==='Tab') {
                const roots = editing ? [drawer.current] : [page.current,window.innerWidth>=980 ? document.querySelector('.session-window-shell[data-open="true"] > .session-sidebar') : null];
                const controls = roots.flatMap(root=>root ? Array.from(root.querySelectorAll<HTMLElement>('button:enabled,input:enabled,textarea:enabled')).filter(el=>el.offsetWidth) : []);
                if (!controls.length) return;
                if (e.shiftKey && (document.activeElement===controls[0] || document.activeElement===roots[0])) {
                    e.preventDefault(); controls[controls.length-1].focus();
                } else if (!e.shiftKey && document.activeElement===controls[controls.length-1]) {
                    e.preventDefault(); controls[0].focus();
                }
            }
        }
        document.addEventListener('keydown',keyboard);
        return ()=>document.removeEventListener('keydown',keyboard);
    },[editing,busy,onClose,closeAction]);
    function edit(task?:Task) {
        setSaved(false); setError(''); setPicker(false); setQuery('');
        setDraft(task || {id:crypto.randomUUID(),task_text:'',time:'09:00',recurring:'daily',enabled:false,
            notify_only:false,interval_minutes:0,target_date:null,created_at:timestamp()});
    }
    function patch(values:Partial<Task>) {setDraft(old=>old && {...old,...values});}
    async function save(next:Task[]) {
        if (busy) return;
        setBusy(true); setError(''); setSaved(false);
        try {
            const response = await veraFetch('/api/heartbeat-tasks',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({tasks:next})});
            const data = await response.json();
            const list = Array.isArray(data) ? data : data.tasks;
            if (!response.ok || !Array.isArray(list)) throw Error(data.error || t('Сохранение не подтверждено.','Save was not confirmed.'));
            setTasks(list); setDraft(undefined); setSaved(true);
        } catch(e) {setError(String(e));}
        finally {setBusy(false);}
    }
    function commit(enabled:boolean) {
        if (!tasks || !draft || !valid) return;
        const task = {...draft,enabled,agent_task:!draft.notify_only && !draft.monitor && (creating || draft.agent_task || existing.task_text!==draft.task_text.trim()),task_text:draft.task_text.trim(),name:draft.name?.trim() || '',
            created_at:creating ? timestamp() : draft.created_at, target_date:draft.recurring==='once' ? draft.target_date || null : null,
            time:draft.time || '12:00',interval_minutes:draft.recurring==='interval' ? draft.interval_minutes : 0};
        void save(creating ? [...tasks,task] : tasks.map(old=>old.id===task.id ? task : old));
    }
    const add = <button className="settings-add-button schedule-primary" disabled={busy || !tasks || tasks.length>=200} onClick={()=>edit()}><Plus size={16}/>{title}</button>;
    const cancel = ()=>{if (!busy) {setDraft(undefined); setError('');}};
    return <div className="settings-overlay schedule-overlay absolute inset-0">
        <div className="vera-settings settings-workspace schedule-page no-drag-region" id="schedule-page" ref={page} tabIndex={-1}>
            <button className="settings-close-button" disabled={busy} onClick={onClose} aria-label={t('Закрыть расписание','Close schedule')}><X size={18}/></button>
            <div className="schedule-inner">
                <header><h2>{t('Регулярные задачи','Scheduled tasks')}</h2>{!!tasks?.length && add}</header>
                {!draft && error && <p role="alert">{error} {!tasks && <button onClick={()=>{setError('');setReload(n=>n+1)}}>{t('Повторить','Retry')}</button>}</p>}
                {!tasks && !error && <p>{t('Загрузка…','Loading…')}</p>}
                {tasks?.length===0 && <div className="schedule-empty">
                    <strong>{t('Регулярных задач пока нет','No scheduled tasks yet')}</strong>
                    <p>{t('Вера может напомнить о важных делах или выполнить задачу в выбранное время.','Vera can remind you or run a task at a time you choose.')}</p>{add}
                </div>}
                {tasks?.map(task=><div key={task.id} className="schedule-entry">
                    <button className="schedule-edit" disabled={busy} onClick={()=>edit(task)}>
                        <strong>{task.name || task.task_text}</strong>
                        <small>{schedule(task)} · {task.enabled ? t('Включена','Enabled') : t('На паузе','Paused')}</small>
                        {(task.last_error || task.last_result) && <small>{task.last_error || task.last_result}</small>}
                    </button>
                    {!task.notify_only && !task.monitor && task.last_status==='success' &&
                        <button disabled={busy} onClick={async()=>{
                            const opened = await openChat('schedule-'+task.id).catch(()=>false);
                            if (!opened) setError(t('Чат недоступен. Проверьте архив.','Chat unavailable. Check the archive.'));
                        }}>{t('Открыть чат','Open chat')}</button>}
                    <SettingsSwitch compact disabled={busy} checked={task.enabled} label={t('Задача включена','Task enabled')} onChange={enabled=>void save(tasks.map(old=>old===task ? {...old,enabled} : old))}/>
                    <button disabled={busy} aria-label={t('Удалить задачу','Delete task')} onClick={()=>{if(confirm(t('Удалить задачу?','Delete task?'))) void save(tasks.filter(old=>old!==task))}}><Trash2 size={16}/></button>
                </div>)}
                {saved && <small role="status" data-settings-save-state="saved">{t('Расписание сохранено','Schedule saved')}</small>}
            </div>
            {draft && <div className="schedule-shade" onClick={e=>{if(e.target===e.currentTarget)cancel()}}>
                <div role="dialog" aria-modal="true" aria-labelledby="schedule-title" className="schedule-drawer" ref={drawer} tabIndex={-1}>
                    <fieldset disabled={busy}>
                        <header><h3 id="schedule-title">{creating ? title : t('Изменить задачу','Edit task')}</h3>
                            <button onClick={cancel} aria-label={t('Закрыть','Close')}><X size={18}/></button></header>
                        {creating && <><strong>{t('Начать с','Start with')}</strong>
                            <div className="schedule-options">
                                <button aria-pressed={!picker} onClick={()=>setPicker(false)}><File size={18}/>{t('Своя задача','Custom task')}</button>
                                <button aria-pressed={picker} onClick={()=>{setPicker(true);setQuery('')}}><BookOpen size={18}/>{t('Шаблон','Template')}</button>
                            </div></>}
                        {picker ? <>
                            <input autoFocus type="search" placeholder={t('Поиск шаблонов','Search templates')} aria-label={t('Поиск шаблонов','Search templates')} value={query} onChange={e=>setQuery(e.target.value)}/>
                            {!choices.length && <p>{t('Ничего не найдено','No matches')}</p>}
                            {frequencies.map(f=>choices.some(item=>item.recurring===f.value) && <div className="schedule-templates" key={f.value}>
                                <small>{f.label}</small>
                                {choices.filter(item=>item.recurring===f.value).map(item=><button key={item.name} onClick={()=>{patch(item);setPicker(false);drawer.current?.querySelector('fieldset')?.scrollTo(0,0)}}>
                                    <strong>{item.name}</strong><small>{item.task_text}</small></button>)}
                            </div>)}
                        </> : <>
                            <label>{t('Название (необязательно)','Name (optional)')}<input type="text" maxLength={100} value={draft.name || ''} placeholder={t('Утренняя сводка','Morning briefing')} onChange={e=>patch({name:e.target.value})}/></label>
                            <label>{t('Инструкция','Instruction')}<textarea className="settings-task-text" maxLength={600} rows={4} value={draft.task_text} onChange={e=>patch({task_text:e.target.value})} placeholder={t('Что Вера должна сделать или о чём напомнить?','What should Vera do or remind you about?')}/></label>
                            <div className="settings-task-mode"><strong>{t('Тип задачи','Task type')}</strong>
                                <SettingsSelect ariaLabel={t('Тип задачи','Task type')} disabled={!creating} value={draft.monitor?'monitor':draft.notify_only?'reminder':'action'}
                                    options={[{value:'reminder',label:t('Напоминание','Reminder')},{value:'action',label:t('Выполнить задачу','Run a task')},...(draft.monitor?[{value:'monitor',label:t('Наблюдение','Monitoring')}]:[])]}
                                    onChange={mode=>patch({notify_only:mode==='reminder'})}/>
                            </div>
                            {!draft.notify_only && !draft.monitor && (creating || draft.agent_task || existing.task_text!==draft.task_text.trim()) && <p>{t('Результаты появятся в отдельном чате этой задачи. Вера сможет использовать инструменты.', 'Results appear in a dedicated chat. Vera can use tools.')}</p>}
                            <strong>{t('Частота','Frequency')}</strong>
                            <div className="schedule-frequency">
                                <SettingsSelect ariaLabel={t('Повтор','Repeat')} value={draft.recurring} options={frequencies}
                                    onChange={recurring=>patch({recurring,interval_minutes:draft.interval_minutes||60})}/>
                                {draft.recurring==='interval' ? <label>{t('Минут','Minutes')}<input type="number" min={1} max={43200} value={draft.interval_minutes||''} onChange={e=>patch({interval_minutes:Number(e.target.value)})}/></label>
                                    : <input type="time" aria-label={t('Время','Time')} value={draft.time.padStart(5,'0')} onChange={e=>patch({time:e.target.value})}/>}
                                {draft.recurring==='once' && <input type="date" aria-label={t('Дата','Date')} value={draft.target_date||''} onChange={e=>patch({target_date:e.target.value})}/>}
                            </div>
                            <p>{t('Время на этом компьютере. Для запуска Вера должна работать.','Local computer time. Vera must be running.')}</p>
                        </>}
                    </fieldset>
                    <footer>
                        {error && <p role="alert">{error}</p>}
                        <button disabled={busy} onClick={cancel}>{t('Отмена','Cancel')}</button>
                        {creating && <button data-task-pause disabled={busy||picker||!valid} onClick={()=>commit(false)}>{t('Сохранить на паузе','Save paused')}</button>}
                        <button data-task-create className="schedule-primary" disabled={busy||picker||!valid} onClick={()=>commit(creating||draft.enabled)}>{creating?t('Создать задачу','Create task'):t('Сохранить','Save')}</button>
                    </footer>
                </div>
            </div>}
        </div>
    </div>;
}
