const paths = {
    about: 'M12 2.5a9.5 9.5 0 1 1 0 19 9.5 9.5 0 0 1 0-19ZM12 11v5m0-9v.3',
    chat: 'M6 4h12a3 3 0 0 1 3 3v8a3 3 0 0 1-3 3H9l-6 4V7a3 3 0 0 1 3-3Z',
    schemes: 'M4 5h16v14H4zM4 10h16m-11 0v9m6-9v9',
    appearance: 'M12 12C-1 13 3 2 9 7C9 0 19 2 16 9C24 7 22 17 16 15C20 22 10 24 10 17C4 22 0 13 12 12ZM12 10a2 2 0 1 0 .01 4A2 2 0 0 0 12 10',
    memory: 'M6 3.5h12a2 2 0 0 1 2 2V20H6a2.5 2.5 0 0 1-2.5-2.5V6A2.5 2.5 0 0 1 6 3.5ZM4 16q1-1 2-1h14M11 4v7l3-2 3 2V4',
    general: 'M3 7h3m6 0h9M3 17h9m6 0h3M9 3.5 12.5 7 9 10.5 5.5 7ZM15 13.5l3.5 3.5-3.5 3.5-3.5-3.5Z',
    model: 'M2 8l7 3 7-8-1 8 7-2-5 5-4 6-4-5-7-7ZM9 11l4 9 2-9-6 4m7-12-3 10',
    voice: 'M2 12h2q1 0 1-2c1-7 2-7 3 2s2 11 3 0 2-11 3 0 2 9 3 2 2-7 2-4q0 2 3 2',
};

export type SettingsSection = keyof typeof paths;

export function SettingsGlyph({ section }: { section: SettingsSection }) {
    return (
        <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor"
            strokeWidth="1.65" strokeLinejoin="round" strokeLinecap="round" aria-hidden="true">
            <path d={paths[section]} />
        </svg>
    );
}
