import { useEffect, useState } from 'react';

const KEY = 'vera_interface_preferences_v1';
const CHANGE = 'vera-interface-preferences-changed';

type InterfacePreferences = {
    fontSize: 13 | 15 | 17 | 19;
    density: 'compact' | 'default' | 'comfortable';
    logsOnStart: boolean;
};

const DEFAULT: InterfacePreferences = { fontSize: 15, density: 'default', logsOnStart: false };

function read(): InterfacePreferences {
    try {
        const input = JSON.parse(localStorage.getItem(KEY) || '{}');
        return {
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
}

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
        const storage = (event: StorageEvent) => {
            if (event.key !== KEY && event.key !== null) return;
            value = read();
            apply(value);
            changed();
        };
        window.addEventListener(CHANGE, changed);
        window.addEventListener('storage', storage);
        changed();
        return () => {
            window.removeEventListener(CHANGE, changed);
            window.removeEventListener('storage', storage);
        };
    }, []);
    return prefs;
}
