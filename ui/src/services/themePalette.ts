import catalog from './themeCatalog.json';

export type VeraThemeId = keyof typeof catalog;
export type ThemeMode = 'light' | 'dark';
type Seed = { ru: string; en: string; mode: string; bg: string; ink: string; accent: string; exact?: Record<string, string> };
const entries = catalog as Record<VeraThemeId, Seed>;
export const themeIds = Object.keys(catalog) as VeraThemeId[];
export const defaultTheme: VeraThemeId = 'obsidian';
export function resolveTheme(value: unknown): VeraThemeId {
    return typeof value === 'string' && Object.prototype.hasOwnProperty.call(entries, value) ? value as VeraThemeId : defaultTheme;
}
export function themeInfo(id: VeraThemeId) { return entries[id]; }

// Fixed color values also work for consumers outside CSS (notably xterm).
function mix(from: string, to: string, weight: number) {
    const a = parseInt(from.slice(1),16), b = parseInt(to.slice(1),16);
    const channel = (shift: number) => Math.round(((a >> shift) & 255) * (1-weight) + ((b >> shift) & 255) * weight);
    return '#' + ((1 << 24) + (channel(16) << 16) + (channel(8) << 8) + channel(0)).toString(16).slice(1);
}
export function themeTokens(id: VeraThemeId): Record<string,string> {
    const {bg, ink, accent, mode, exact} = entries[id];
    const dark = mode === 'dark';
    return {
        'main-bg': bg, title: ink, accent,
        ...(exact ?? {
            'sidebar-bg': dark ? mix(bg,'#000000',.16) : mix(bg,ink,.035),
            'panel-soft': mix(bg,dark ? ink : accent,dark ? .045 : .035),
            line: mix(bg,ink,.14), text: mix(bg,ink,.88), subtle: mix(bg,ink,dark ? .73 : .79),
            hover: mix(bg,accent,dark ? .10 : .075), active: mix(bg,accent,dark ? .16 : .105),
            'input-bg': dark ? mix(bg,ink,.044) : mix(bg,'#ffffff',.42),
            'input-line': mix(bg,ink,.28),
        }),
    };
}
