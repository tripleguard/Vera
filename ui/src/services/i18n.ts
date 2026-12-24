import { useSyncExternalStore } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { english } from './uiStrings';

export type VeraLocale = 'ru' | 'en';
const key = 'vera.interface.language';
const valid = (value: unknown): value is VeraLocale => value === 'en' || value === 'ru';
function cached(): VeraLocale {
    try { return localStorage.getItem(key) === 'en' ? 'en' : 'ru'; } catch { return 'ru'; }
}
let locale = cached();
let pending = false;
let failed = false;
let revision = 0;
const listeners = new Set<() => void>();
document.documentElement.lang = locale;
function announce() {
    document.documentElement.lang = locale;
    revision++;
    for (const listener of listeners) listener();
}
function apply(next: VeraLocale) {
    locale = next;
    try { localStorage.setItem(key, next); } catch { /* Native profile is authoritative. */ }
    announce();
}
export const getVeraLocale = (): VeraLocale => locale;
export const intlLocale = (): 'ru-RU' | 'en-US' => locale === 'en' ? 'en-US' : 'ru-RU';
export function tr(ru: string, en?: string): string {
    return locale === 'en' ? en ?? english[ru] ?? ru : ru;
}
// Only call with product-authored templates. Substitutions remain opaque user data.
export function fmt(ru: string, values: readonly unknown[], en?: string): string {
    return tr(ru, en).replace(/\{(\d+)\}/g, (_match, n: string) => String(values[Number(n)] ?? ''));
}
export function localLabel<T>(value: T): T {
    return (typeof value === 'string' ? tr(value) : value) as T;
}
const subscribe = (fn: () => void) => { listeners.add(fn); return () => { listeners.delete(fn); }; };
export function useVeraLocale() {
    useSyncExternalStore(subscribe, () => revision, () => 0);
    return { locale, t: tr, saving: pending, saveError: failed };
}
export async function setVeraLocale(next: VeraLocale): Promise<boolean> {
    if (!valid(next) || pending) return false;
    if (next === locale && !failed) return true;
    pending = true;
    failed = false;
    announce();
    try {
        const saved = await invoke<string>('agent_profile', {action: {type: 'set_language', language: next}});
        if (saved !== next) throw new Error('Language was not saved');
        apply(next);
        return true;
    } catch { failed = true; return false; }
    finally { pending = false; announce(); }
}
export async function syncVeraLocale() {
    // Widget does not receive profile IPC permissions. It observes the shared cache.
    if (location.hash.startsWith('#/widget')) return;
    const before = revision;
    try {
        const saved = await invoke<string>('agent_profile', {action: {type: 'language'}});
        if (valid(saved) && before === revision && !pending) apply(saved);
    } catch { /* The chat can start even when the native agent is unavailable. */ }
}
window.addEventListener('storage', e => {
    if (e.key === key && valid(e.newValue) && e.newValue !== locale) {
        locale = e.newValue;
        announce();
    }
});
