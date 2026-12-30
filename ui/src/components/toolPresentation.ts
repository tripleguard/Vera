import type { ToolStep } from '../services/toolActivity';

export type Kind = 'shell' | 'read' | 'write' | 'browser' | 'other';
const shells = new Set(['shell', 'bash', 'powershell', 'project_terminal', 'run_code']);
const reads = new Set(['read_document', 'read_text_file', 'read_file']);
const writes = new Set(['project_write', 'edit_file', 'write_file']);
export function kind(name: string): Kind {
    if (shells.has(name)) return 'shell';
    if (reads.has(name)) return 'read';
    if (writes.has(name)) return 'write';
    return name === 'browser' || name === 'browser_read' ? 'browser' : 'other';
}
const names: Record<string, [string,string]> = {
    shell: ['Оболочка','Shell'], read: ['Чтение','Read'], write: ['Запись','Write'], browser: ['Браузер','Browser'],
    web_search: ['Поиск в интернете','Web search'], search_local_files: ['Поиск файлов','File search'],
    find_local_path: ['Поиск файла','File search'], project_context: ['Просмотр проекта','Inspect project'],
    project_mkdir: ['Создание папки','Create folder'], memory_save: ['Сохранение в памяти','Save to memory'],
    memory_search: ['Поиск в памяти','Search memory'], session_search: ['Поиск по чатам','Search chats'],
    calculator: ['Вычисление','Calculate'], excel_workbook: ['Таблица','Spreadsheet'], preview_site: ['Предпросмотр','Preview'],
};
const browserActions: Record<string,[string,string]> = {
    open:['Открыть страницу','Open page'], observe:['Прочитать страницу','Read page'], click:['Перейти к элементу','Select element'],
    search:['Поиск на странице','Search page'], fill:['Заполнить поле','Fill field'], back:['Вернуться назад','Go back'],
    scroll:['Прокрутить страницу','Scroll page'], 'scroll:up':['Прокрутить вверх','Scroll up'], 'scroll:down':['Прокрутить вниз','Scroll down'],
};
export function actionTitle(s: ToolStep, en: boolean): string {
    const k=kind(s.name);
    return names[k === 'other' ? s.name : k]?.[+en] ?? s.name.replace(/_/g,' ');
}
export function inputLine(s: ToolStep, en: boolean): string | undefined {
    return kind(s.name) === 'browser' ? browserActions[s.args ?? '']?.[+en] : s.args;
}
export function outputText(s: ToolStep): string | undefined {
    if (!s.result) return undefined;
    // Exit status is receipt metadata in Vera’s shell output; leave actual stdout verbatim.
    if (kind(s.name)==='shell') return s.result.replace(/^exit=-?\d+(?:\r?\n|$)/, '');
    // Generated header contains an opaque implementation ID, not content from the page.
    if (kind(s.name)==='browser') return s.result.replace(/^(.*?)[ \t]+\(browser-[\w-]{16}\)(?=\r?\n|$)/, '$1');
    return s.result;
}
export function exitCode(s: ToolStep) {
    const m=kind(s.name)==='shell' && /^exit=(-?\d+)(?:\r?\n|$)/.exec(s.result ?? '');
    return m ? Number(m[1]) : undefined;
}
function inflect(n: number, forms: [string,string,string]) {
    const ten=n%10, hundred=n%100;
    return forms[hundred>=11 && hundred<=14 ? 2 : ten===1 ? 0 : ten>=2 && ten<=4 ? 1 : 2];
}
export function summary(steps: readonly ToolStep[], en: boolean) {
    // Count calls, not guessed unique paths or successful writes. History receipts carry no filenames.
    const counts=new Map<Kind,{n:number,ok:boolean,files:Set<string>}>();
    for(const s of steps){
        const k=kind(s.name), v=counts.get(k) ?? {n:0,ok:true,files:new Set<string>()};
        v.n++; v.ok &&= s.outcome==='ok';
        if((k==='read'||k==='write')&&s.args&&!s.historical)v.files.add(s.args.toLowerCase());
        counts.set(k,v);
    }
    return Array.from(counts,([k,{n,ok,files}])=>{
        // Different confirmed basenames imply different named files. A repeated basename
        // could refer to one file or several directories: in that case report operations.
        if(ok && (k==='read'||k==='write') && files.size===n) {
            return {verb:en ? k==='read'?'Read':'Wrote' : k==='read'?'Прочитано':'Записано',
                item:n+' '+(en ? n===1?'file':'files' : inflect(n,['файл','файла','файлов']))};
        }
        if(en) {
            const noun={shell:'command',read:'read',write:'write',browser:'browser action',other:'action'}[k];
            return {verb:ok?(k==='shell'?'Ran':'Completed'):'',item:n+' '+noun+(n===1?'':'s')};
        }
        const noun: Record<Kind,[string,string,string]>={shell:['команда','команды','команд'], read:['чтение','чтения','чтений'],
            write:['запись','записи','записей'], browser:['действие в браузере','действия в браузере','действий в браузере'],other:['действие','действия','действий']};
        return {verb:ok?'Выполнено':'',item:n+' '+inflect(n,noun[k])};
    });
}