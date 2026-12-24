import { tr } from "./i18n";
import { useEffect, useRef, useState } from 'react';

export type VeraThemeId = 'obsidian' | 'daylight' | 'terminal' | 'sakura' | 'graphite' | 'aurora';

export const VERA_THEMES: Array<{
    id: VeraThemeId;
    name: string;
    description: string;
    mode: 'dark' | 'light';
    swatches: string[];
}> = [
        { id: 'obsidian', get name() { return tr("Обсидиан") }, get description() { return tr("Тёмный нейтральный") }, mode: 'dark', swatches: ['#181818', '#202020', '#e4e2dc'] },
        { id: 'daylight', get name() { return tr("Дневной") }, get description() { return tr("Светлый нейтральный") }, mode: 'light', swatches: ['#ffffff', '#fafaf9', '#292927'] },
        { id: 'terminal', get name() { return tr("Терминал") }, get description() { return tr("Тёмный с оливковым") }, mode: 'dark', swatches: ['#121614', '#1b211e', '#abc7ac'] },
        { id: 'sakura', get name() { return tr("Сакура") }, get description() { return tr("Светлый с розовым") }, mode: 'light', swatches: ['#fffaf8', '#fdf4f3', '#8f4e60'] },
        { id: 'graphite', get name() { return tr("Графит") }, get description() { return tr("Тёмный с песочным") }, mode: 'dark', swatches: ['#242526', '#2b2c2d', '#e1be91'] },
        { id: 'aurora', get name() { return tr("Аврора") }, get description() { return tr("Тёмный с голубым") }, mode: 'dark', swatches: ['#192027', '#212a33', '#abc6da'] },
    ];

const THEME_STORAGE_KEY = 'vera_theme';

function getThemeById(themeId: string | null | undefined) {
    return VERA_THEMES.find(theme => theme.id === themeId) || VERA_THEMES[0];
}

export function useVeraTheme() {
    const desktop = window.veraDesktop;
    const [currentThemeId, setCurrentThemeId] = useState<VeraThemeId>(() => {
        const saved = localStorage.getItem(THEME_STORAGE_KEY);
        return getThemeById(saved).id;
    });
    const skipNextThemeBroadcastRef = useRef(false);

    const currentTheme = getThemeById(currentThemeId);
    const isLightMode = currentTheme.mode === 'light';

    useEffect(() => {
        if (currentThemeId !== VERA_THEMES[0].id || localStorage.getItem(THEME_STORAGE_KEY) !== null) {
            localStorage.setItem(THEME_STORAGE_KEY, currentThemeId);
        }
        document.documentElement.dataset.veraTheme = currentThemeId;
        document.body.classList.toggle('light-mode', isLightMode);
        if (skipNextThemeBroadcastRef.current) {
            skipNextThemeBroadcastRef.current = false;
            return;
        }
        if (desktop) {
            desktop.send('theme-updated', currentThemeId);
        }
    }, [currentThemeId, isLightMode, desktop]);

    useEffect(() => {
        const handleStorage = (event: StorageEvent) => {
            if (event.key !== THEME_STORAGE_KEY) {
                return;
            }
            const nextThemeId = getThemeById(event.newValue).id;
            setCurrentThemeId(prev => (prev === nextThemeId ? prev : nextThemeId));
        };

        window.addEventListener('storage', handleStorage);
        return () => window.removeEventListener('storage', handleStorage);
    }, []);

    useEffect(() => {
        if (!desktop) {
            return;
        }

        const onThemeChanged = (_event: unknown, themeId: VeraThemeId) => {
            const nextThemeId = getThemeById(themeId).id;
            setCurrentThemeId(previous => {
                if (previous === nextThemeId) return previous;
                skipNextThemeBroadcastRef.current = true;
                return nextThemeId;
            });
        };

        desktop.on('theme-changed', onThemeChanged);
        return () => {
            desktop.removeListener('theme-changed', onThemeChanged);
        };
    }, [desktop]);

    return { currentThemeId, setCurrentThemeId, isLightMode };
}
