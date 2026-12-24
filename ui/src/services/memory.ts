import { tr, intlLocale } from "./i18n";
export interface MemoryFact {
    id: string;
    text: string;
    category: string;
    pinned: boolean;
    timestamp?: number;
    source?: string;
}

export interface MemoryPayload {
    profile: Record<string, string>;
    facts: MemoryFact[];
    categories: string[];
}

const categoryLabels: Record<string, string> = {
    get identity() { return tr("Личность") },
    get contact() { return tr("Контакты") },
    get preference() { return tr("Предпочтения") },
    get project() { return tr("Проекты") },
    get fact() { return tr("Факты") },
};

const sourceLabels: Record<string, string> = {
    get user() { return tr("пользователь") },
    get legacy() { return tr("старый файл") },
    get unknown() { return tr("неизвестно") },
    get test() { return tr("тест") },
};

export function getCategoryLabel(category: string): string {
    return categoryLabels[category] || category;
}

export function getMemorySourceLabel(source: string | undefined): string {
    return sourceLabels[source || 'unknown'] || source || tr("неизвестно");
}

export function formatFactDate(timestamp: number | undefined): string {
    if (!timestamp) return '';
    return new Date(timestamp * 1000).toLocaleDateString(intlLocale(), {
        day: '2-digit',
        month: '2-digit',
        year: '2-digit',
    });
}
import { veraFetch } from './agentTransport';

export async function mutateMemory(resource: string, init: RequestInit) {
    const response = await veraFetch(`/api/memory/${resource}`, init);
    if (!response.ok) {
        const detail = await response.json().catch(() => null);
        throw new Error(detail?.error || tr("Не удалось сохранить изменение памяти."));
    }
}

