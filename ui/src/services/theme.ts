import { useCallback, useEffect, useLayoutEffect, useState } from 'react';
import { defaultTheme, resolveTheme, themeInfo, themeTokens, type VeraThemeId } from './themePalette';
export type { VeraThemeId } from './themePalette';
const THEME_STORAGE_KEY = 'vera_theme';

export function useVeraTheme() {
    const desktop = window.veraDesktop;
    const [currentThemeId, setThemeState] = useState<VeraThemeId>(() => {
        const saved = localStorage.getItem(THEME_STORAGE_KEY);
        return resolveTheme(saved);
    });


    const currentTheme = themeInfo(currentThemeId);
    const isLightMode = currentTheme.mode === 'light';

    useLayoutEffect(() => {
        if (currentThemeId !== defaultTheme || localStorage.getItem(THEME_STORAGE_KEY) !== null) {
            localStorage.setItem(THEME_STORAGE_KEY, currentThemeId);
        }
        const root = document.documentElement;
        for (const [key,value] of Object.entries(themeTokens(currentThemeId))) {
            root.style.setProperty('--vera-workspace-' + key, value);
        }
        root.dataset.veraMode = isLightMode ? 'light' : 'dark';
        root.style.colorScheme = root.dataset.veraMode;
        root.dataset.veraTheme = currentThemeId;
        document.body.classList.toggle('light-mode', isLightMode);
    }, [currentThemeId, isLightMode]);

    useEffect(() => {
        const handleStorage = (event: StorageEvent) => {
            if (event.key !== THEME_STORAGE_KEY) {
                return;
            }
            const nextThemeId = resolveTheme(event.newValue);
            setThemeState(nextThemeId);
        };

        window.addEventListener('storage', handleStorage);
        return () => window.removeEventListener('storage', handleStorage);
    }, []);

    useEffect(() => {
        if (!desktop) {
            return;
        }

        const onThemeChanged = (_event: unknown, themeId: VeraThemeId) => {
            const nextThemeId = resolveTheme(themeId);
            setThemeState(nextThemeId);
        };

        desktop.on('theme-changed', onThemeChanged);
        // Only the chat initializes the native background; a late-opening widget
        // must not overwrite the saved selection or echo changes back.
        const initial = resolveTheme(localStorage.getItem(THEME_STORAGE_KEY));
        if (!location.hash.startsWith('#/widget') && initial !== defaultTheme) {
            desktop.send('theme-updated', initial);
        }
        return () => {
            desktop.removeListener('theme-changed', onThemeChanged);
        };
    }, [desktop]);

    const setCurrentThemeId = useCallback((id: VeraThemeId) => {
        const next = resolveTheme(id);
        setThemeState(next);
        desktop?.send('theme-updated', next);
    }, [desktop]);

    return { currentThemeId, setCurrentThemeId, isLightMode };
}
