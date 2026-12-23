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
    identity: 'Личность',
    contact: 'Контакты',
    preference: 'Предпочтения',
    project: 'Проекты',
    fact: 'Факты',
};

const sourceLabels: Record<string, string> = {
    user: 'пользователь',
    legacy: 'старый файл',
    unknown: 'неизвестно',
    test: 'тест',
};

export function getCategoryLabel(category: string): string {
    return categoryLabels[category] || category;
}

export function getMemorySourceLabel(source: string | undefined): string {
    return sourceLabels[source || 'unknown'] || source || 'неизвестно';
}

export function formatFactDate(timestamp: number | undefined): string {
    if (!timestamp) return '';
    return new Date(timestamp * 1000).toLocaleDateString('ru-RU', {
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
        throw new Error(detail?.error || 'Не удалось сохранить изменение памяти.');
    }
}

