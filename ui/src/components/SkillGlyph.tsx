import type { ReactNode } from 'react';

function monogram(name: string): string {
    const words = name.split(/[-_\s]+/u).filter(Boolean);
    const initials = words.length > 1
        ? words.slice(0, 2).map(word => Array.from(word)[0]).join('')
        : name;
    return Array.from(initials.toUpperCase()).slice(0, 2).join('');
}

export function SkillGlyph({ name, size = 24 }: { name: string; size?: number }) {
    let drawing: ReactNode;
    switch (name) {
        case 'browser':
            drawing = <>
                <path d="M3.3 8.7h17.4M3.3 16.9V6.4a2 2 0 0 1 2-2h13.4a2 2 0 0 1 2 2v5.3M3.3 16.9a2 2 0 0 0 2 2h7.1" />
                <path d="M6.3 6.6h1.6m2.5 0h1.6M13.2 11.6l7.2 4.1-3.1.8-1 3.2z" />
            </>;
            break;
        case 'documents':
            drawing = <>
                <path d="M12 20.5H6.5A1.5 1.5 0 0 1 5 19V5A1.5 1.5 0 0 1 6.5 3.5H14l5 5v4M14 3.5v5h5" />
                <path d="M8.2 11h6.6M8.2 14h3.5M13 20.6l.7-3.3 5.3-5.3 2.3 2.3-5.3 5.3zM17.9 13.1l2.3 2.3" />
            </>;
            break;
        case 'presentations':
            drawing = <>
                <rect x="3.1" y="4.3" width="17.8" height="13" rx="2" />
                <path d="M12 17.3v3.2M8.4 20.5h7.2M6.9 13.8v-2.7M10 13.8V8.2m3.1 5.6v-4M16.1 8.6h1.9m-1.9 3.2h1.9" />
            </>;
            break;
        case 'code-interpreter':
            drawing = <>
                <rect x="3.1" y="4.5" width="17.8" height="15" rx="2.2" />
                <path d="M3.1 8.4h17.8M7 11.5l3 2.8-3 2.8m5.5 0h4.8" />
            </>;
            break;
        default:
            drawing = <>
                <rect x="3.6" y="3.6" width="16.8" height="16.8" rx="4" />
                <text x="12" y="12.4" dominantBaseline="middle" textAnchor="middle"
                    fontSize="8.5" fontWeight="650" stroke="none" fill="currentColor">
                    {monogram(name)}
                </text>
            </>;
    }

    return (
        <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor"
            strokeWidth="1.55" strokeLinecap="round" strokeLinejoin="round"
            aria-hidden="true" focusable="false" data-skill-glyph={name}>
            {drawing}
        </svg>
    );
}
