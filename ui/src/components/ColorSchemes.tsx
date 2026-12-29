import { useEffect, useState, type CSSProperties } from 'react';
import { Check, Search } from 'lucide-react';
import { useVeraLocale } from '../services/i18n';
import { themeIds, themeInfo, themeTokens, type ThemeMode, type VeraThemeId } from '../services/themePalette';
import './ColorSchemes.css';

const normalize = (s: string) => s.trim().toLowerCase().replace(/ё/g, 'е');
// Derived once for each visited scheme, not on each search keystroke.
const previews = new Map<VeraThemeId,CSSProperties>();
function preview(id: VeraThemeId) {
    const cached = previews.get(id);
    if (cached) return cached;
    const p = themeTokens(id);
    const style = {
        '--sample-bg': p['main-bg'], '--sample-ink': p.title, '--sample-muted': p.subtle,
        '--sample-accent': p.accent, '--sample-active': p.active, '--sample-line': p['input-line'],
    } as CSSProperties;
    previews.set(id,style);
    return style;
}
export function ColorSchemes({ value, onChange }: { value: VeraThemeId; onChange: (id: VeraThemeId) => void }) {
    const {locale,t} = useVeraLocale();
    const [mode,setMode] = useState<ThemeMode>(themeInfo(value).mode === 'light' ? 'light' : 'dark');
    const [query,setQuery] = useState('');
    useEffect(() => { setMode(themeInfo(value).mode === 'light' ? 'light' : 'dark'); },[value]);
    const q = normalize(query);
    const matches = themeIds.filter(id => {
        const s = themeInfo(id);
        return s.mode === mode && (!q || [id,s.ru,s.en].some(label=>normalize(label).includes(q)));
    });
    return <div className="palette-browser" id="settings-themes">
        <div className="palette-tools">
            <label className="palette-search"><Search size={14} aria-hidden="true"/>
                <input type="search" value={query} onChange={e=>setQuery(e.currentTarget.value)}
                    aria-label={t('Поиск цветовых схем','Search color schemes')} placeholder={t('Поиск тем…','Search themes…')}/>
            </label>
            <div className="palette-modes" role="group" aria-label={t('Вид схемы','Scheme brightness')}>
                {(['light','dark'] as const).map(key=><button type="button" key={key} data-mode={key}
                    aria-pressed={mode===key} onClick={()=>setMode(key)}>{key==='light' ? t('Светлые','Light') : t('Тёмные','Dark')}</button>)}
            </div>
        </div>
        <p className="palette-count" aria-live="polite">
            {mode==='light' ? t('Светлые темы','Light themes') : t('Тёмные темы','Dark themes')} <span>{matches.length}</span>
        </p>
        <div className="palette-grid">{matches.map(id=><button key={id} type="button" data-theme-id={id}
            className="palette-choice" aria-pressed={id===value} onClick={()=>onChange(id)}>
            <span className="palette-sample" style={preview(id)} aria-hidden="true">
                <i/><i/><span className="palette-chips"><i/><i/><i/><i/></span>
                {id===value && <Check size={14} strokeWidth={2}/>}
            </span>
            <span className="palette-name">{themeInfo(id)[locale]}</span>
        </button>)}</div>
        {!matches.length && <div className="palette-empty"><p>{t('Нет тем по этому запросу.','No themes match this search.')}</p>
            <button type="button" onClick={()=>setQuery('')}>{t('Сбросить поиск','Clear search')}</button></div>}
    </div>;
}
