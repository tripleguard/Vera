import { useEffect, useState } from 'react';

const KEY = 'vera_interface_preferences_v1';
const CHANGE = 'vera-interface-preferences-changed';

// These are trusted, offline font families. Missing OS faces use Vera Inter.
export const UI_FONT_FAMILIES = ['inter', 'system', 'arial', 'tahoma', 'verdana', 'calibri'] as const;
export type UIFontFamily = (typeof UI_FONT_FAMILIES)[number];
export const isUIFontFamily = (family: unknown): family is UIFontFamily =>
    typeof family === "string" && UI_FONT_FAMILIES.some(id => id === family);

type InterfacePreferences = {
    fontFamily: UIFontFamily;
    fontSize: 13 | 15 | 17 | 19;
    density: 'compact' | 'default' | 'comfortable';
    logsOnStart: boolean;
};

const DEFAULT: InterfacePreferences = { fontFamily: 'inter', fontSize: 15, density: 'default', logsOnStart: false };

function read(): InterfacePreferences {
    try {
        const input = JSON.parse(localStorage.getItem(KEY) || '{}');
        return {
            fontFamily: isUIFontFamily(input?.fontFamily) ? input.fontFamily : DEFAULT.fontFamily,
            fontSize: [13, 15, 17, 19].includes(input?.fontSize) ? input.fontSize : DEFAULT.fontSize,
            density: ['compact', 'default', 'comfortable'].includes(input?.density) ? input.density : DEFAULT.density,
            logsOnStart: input?.logsOnStart === true,
        };
    } catch { return DEFAULT; }
}

let value = read();
function apply(prefs: InterfacePreferences) {
    document.documentElement.style.setProperty('--vera-chat-font-size', `${prefs.fontSize}px`);
    document.documentElement.dataset.veraChatDensity = prefs.density;
    document.documentElement.dataset.veraUiFont = prefs.fontFamily;
}

// Apply the persisted preference before the first App render.
apply(value);
// Both chat and mini widget share the same origin. One listener applies profile
// changes even in a renderer with no React settings component mounted.
window.addEventListener('storage', (event: StorageEvent) => {
    if (event.key !== KEY && event.key !== null) return;
    value = read();
    apply(value);
    window.dispatchEvent(new Event(CHANGE));
});

export function setInterfacePreference<K extends keyof InterfacePreferences>(key: K, next: InterfacePreferences[K]) {
    const updated = { ...value, [key]: next };
    // Persist before publishing. A storage error does not silently pretend the preference was saved.
    localStorage.setItem(KEY, JSON.stringify(updated));
    value = updated;
    apply(value);
    window.dispatchEvent(new Event(CHANGE));
}

export function useInterfacePreferences() {
    const [prefs, setPrefs] = useState(value);
    useEffect(() => {
        apply(value);
        const changed = () => setPrefs(value);
        window.addEventListener(CHANGE, changed);
        changed();
        return () => {
            window.removeEventListener(CHANGE, changed);
        };
    }, []);
    return prefs;
}
