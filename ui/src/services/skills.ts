import { invoke } from '@tauri-apps/api/core';
import { veraFetch } from './agentTransport';
import { tr } from './i18n';

import type { ReviewAction,SkillEntry } from './skillReview';
export * from './skillReview';
type Action = ReviewAction | {type:'inspect';name:string} | {type:'commit'|'cancel';token:string} |
    {type:'session'|'inherit_session';session_id:string} | {type:'set_session';session_id:string;name:string|null;mode?:string|null} |
    {type:'global'} | {type:'set_global';name:string|null;mode?:string|null};

export const SKILL_CATALOG_EVENT = 'vera-skills-changed';
export const skillRequest = <T>(action:Action):Promise<T> => invoke<T>('agent_skill',{action});
export async function listSkills(signal?:AbortSignal):Promise<{skills:SkillEntry[];warnings:string[]}> {
    const response = await veraFetch('/api/skills',{signal});
    if(!response.ok) throw Error('catalog_unavailable');
    const data = await response.json();
    if (!Array.isArray(data?.skills)) throw Error('catalog_unavailable');
    return {skills:data.skills,warnings:Array.isArray(data.warnings)?data.warnings:[]};
}
export function messageForSkillError(error:unknown):string {
    const msg=String(error instanceof Error?error.message:error).toLowerCase();
    // Don't show arbitrary backend text: it can contain a pasted URL, paths or source text.
    if (/cancel.preview_failed/.test(msg)) return tr('Не удалось отменить предпросмотр. Повторите отмену.','Could not revoke the preview. Try cancelling again.');
    if (/stale|expired|invalid.token|unknown.preview/.test(msg)) return tr('Предпросмотр устарел. Откройте его заново.','This preview expired or changed. Review it again.');
    if (/state_unchanged/.test(msg)) return tr('Изменений нет. Установленная версия уже актуальна.','No changes. The installed version is up to date.');
    if (/collision|already.exists|conflict|duplicate|reserved/.test(msg)) return tr('Это имя уже занято. Для замены откройте установленный навык и выберите «Обновить».','This name is taken. To replace it, open the installed skill and choose Update.');
    if (/rate.limit|\b429\b/.test(msg)) return tr('GitHub ограничил частоту запросов. Попробуйте позже или выберите локальный SKILL.md.','GitHub rate limit reached. Try later or choose a local SKILL.md.');
    if (/size|too.large|too.many|limit.exceeded/.test(msg)) return tr('Источник превышает допустимый размер. Выберите папку одного навыка или небольшой SKILL.md.','This source is too large. Choose one skill folder or a smaller SKILL.md.');
    if (/github|url|network|http|request|offline/.test(msg)) return tr('Не удалось прочитать GitHub. Проверьте ссылку и подключение или выберите локальный файл.','Could not read GitHub. Check the URL and connection, or choose a local file.');
    if (/not.found|no.skill|missing.skill/.test(msg)) return tr('SKILL.md не найден в выбранном источнике.','SKILL.md was not found in this source.');
    if (/invalid|utf|format|metadata|malformed|unsupported/.test(msg)) return tr('Неподдерживаемый источник. Проверьте формат SKILL.md и его метаданные.','Unsupported source. Check the SKILL.md format and metadata.');
    return tr('Не удалось подтвердить результат. Обновите список и проверьте состояние навыка.','The result could not be verified. Refresh the list and check the skill.');
}
