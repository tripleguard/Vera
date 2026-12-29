import { ChevronRight, Search, X } from 'lucide-react';
import { SettingsGlyph, type SettingsSection } from './SettingsGlyph';
import { useEffect, useRef, useState } from 'react';
import { useVeraLocale } from '../services/i18n';
import './SettingsWorkspace.css';

type Translate = (ru: string, en?: string) => string;

type Section = {
    id: SettingsSection;
    label: string;
    description: string;
    entries: { label: string; target: string; aliases: string }[];
};

export function settingsCatalog(t: Translate): { label: string; sections: Section[] }[] {
    return [
        { label: t('Приложение', 'Application'), sections: [
            { id: 'appearance', label: t('Оформление', 'Appearance'), description: t('Шрифт и язык интерфейса.', 'Interface font and language.'),
                entries: [{ label: t('Шрифт интерфейса', 'Interface font'), target: 'settings-interface-font', aliases: 'шрифт гарнитура font system системный Inter Segoe Arial Tahoma Verdana Calibri' },
                    { label: t('Язык интерфейса', 'Interface language'), target: 'settings-language', aliases: 'locale русский english' }] },
            { id: 'schemes', label: t('Цветовая схема', 'Color scheme'), description: t('Светлые и тёмные темы Веры.', 'Light and dark color palettes.'),
                entries: [{ label: t('Каталог тем', 'Theme catalog'), target: 'settings-themes', aliases: 'skin colours colors palette светлая тёмная цветовая тема сакура dark light' }] },
            { id: 'chat', label: t('Чат', 'Chat'), description: t('Размер текста, интервалы и логи.', 'Type size, spacing and logs.'),
                entries: [{ label: t('Размер текста', 'Text size'), target: 'settings-chat-font', aliases: 'шрифт масштаб font typography zoom' },
                    { label: t('Плотность сообщений', 'Message density'), target: 'settings-chat-density', aliases: 'compact компактный spacing' },
                    { label: t('Показывать логи при запуске', 'Show logs on startup'), target: 'settings-chat-logs', aliases: 'logs debug trace инструмент tool терминал' }] },
            { id: 'general', label: t('Общие', 'General'), description: t('Мини-Вера на рабочем столе.', 'Mini Vera on your desktop.'),
                entries: [{ label: t('Плавающий виджет и автономность', 'Floating widget and autonomy'), target: 'settings-general', aliases: 'pet анимация мини-вера' },
                    { label: t('Общие настройки виджета', 'Widget settings'), target: 'settings-general', aliases: 'виджет widget' }] },
            { id: 'about', label: t('О программе', 'About'), description: t('Версия Vera, обновления и помощь.', 'Vera version, updates and help.'),
                entries: [{ label: t('Версия приложения', 'Application version'), target: 'settings-about-version', aliases: 'vera обновления релиз github version update release notes' },
                    { label: t('Документация и поддержка', 'Documentation and support'), target: 'settings-about-help', aliases: 'help issues помощь руководство' },
                    { label: t('Сведения о проекте', 'Project information'), target: 'settings-about-details', aliases: 'лицензия автор сайт исходники MIT license source author website llama.cpp' }] },
        ]},
        { label: t('Агент', 'Agent'), sections: [
            { id: 'model', label: t('Модель', 'Model'), description: t('Ресурсы, контекст и генерация.', 'Resources, context and generation.'),
                entries: [{ label: t('Профиль ресурсов и контекст', 'Resource profile and context'), target: 'settings-model', aliases: 'экономный balanced context ctx память ram автосжатие автоматическое сжатие compact compaction' },
                    { label: t('Изображения и OCR', 'Images and OCR'), target: 'settings-vision', aliases: 'mmproj vision projector' },
                    { label: t('Графический ускоритель и GPU', 'Acceleration and GPU'), target: 'settings-acceleration', aliases: 'cuda vulkan cpu видеокарта offload' },
                    { label: t('Параметры генерации', 'Generation parameters'), target: 'settings-generation', aliases: 'temperature top_p top-p top-k top_k min-p min_p max_tokens repeat_penalty лимит токенов температура повтор' },
                    { label: t('Системный промпт', 'System prompt'), target: 'settings-prompt', aliases: 'инструкции instructions personality' }] },
            { id: 'voice', label: t('Голос', 'Voice'), description: t('Устройства, обращение и озвучивание.', 'Devices, wake name and spoken replies.'),
                entries: [{ label: t('Микрофон', 'Microphone'), target: 'settings-microphone', aliases: 'mic audio microphone ввод' },
                    { label: t('Голосовое обращение и ожидание фразы', 'Wake word and speech timeout'), target: 'settings-voice-activation', aliases: 'activation имя пауза' },
                    { label: t('Устройство вывода', 'Output device'), target: 'settings-voice-output', aliases: 'speaker звук audio' },
                    { label: t('Когда озвучивать ответы', 'When to read replies'), target: 'settings-voice-input', aliases: 'speech output озвучивание режим' },
                    { label: t('Голос и громкость', 'Voice and volume'), target: 'settings-voice-choice', aliases: 'volume уровень' },
                    { label: t('Скорость и качество речи', 'Speech rate and quality'), target: 'settings-tts', aliases: 'tts synthesis Supertonic quality шаги' }] },
            { id: 'memory', label: t('Память', 'Memory'), description: t('Профиль, сохранённые факты и карта связей.', 'Profile, remembered facts and the memory graph.'),
                entries: [{ label: t('Профиль и сохранённые факты', 'Profile and remembered facts'), target: 'settings-memory', aliases: 'memory граф поиск' }] },
        ]},
    ];
}

export function SettingsNavigation({active,onSelect}:{active:string;onSelect:(id:string)=>void}) {
    const { t } = useVeraLocale();
    return <nav className="settings-nav settings-window-nav" aria-label={t('Разделы настроек','Settings sections')}>
        {settingsCatalog(t).map(group=><section key={group.label}>
            <h3>{group.label}</h3>
            {group.sections.map(({id,label})=><button type="button" key={id} className="settings-home-row settings-nav-item"
                aria-current={active === id ? 'page' : undefined} data-section={id} onClick={()=>onSelect(id)}>
                <span className="settings-home-icon"><SettingsGlyph section={id}/></span>{label}
            </button>)}
        </section>)}
    </nav>;
}

export function SettingsSearch({ onSelect, localModel }: {
    onSelect: (id: string, target?: string) => void;
    localModel: boolean;
}) {
    const { t } = useVeraLocale();
    const [query, setQuery] = useState('');
    const search = useRef<HTMLInputElement>(null);
    const shell = useRef<HTMLDivElement>(null);
    useEffect(() => {
        const focusSearch = (event: KeyboardEvent) => {
            if (event.ctrlKey && event.code === 'KeyK' && !event.altKey && !event.shiftKey) {
                event.preventDefault();
                search.current?.scrollIntoView({block:"center"});
                search.current?.select();
            }
        };
        document.addEventListener('keydown', focusSearch);
        return () => document.removeEventListener('keydown', focusSearch);
    }, []);
    const groups = settingsCatalog(t);
    const words = query.trim().toLocaleLowerCase().split(/\s+/).filter(Boolean);
    const results = words.length ? groups.flatMap(group => group.sections.flatMap(section =>
        section.entries.filter(entry => (localModel || entry.target !== 'settings-acceleration') && words.every(word =>
            [section.label, section.description, entry.label, entry.aliases].join(' ').toLocaleLowerCase().includes(word)))
            .map(entry => ({ section, entry })))) : [];
    function choose(id: string, target?: string) {
        setQuery('');
        onSelect(id, target);
        search.current?.blur();
    }
    useEffect(() => {
        if (!query) return;
        const outside = (ev: PointerEvent) => { if (!shell.current?.contains(ev.target as Node)) setQuery(''); };
        document.addEventListener('pointerdown', outside);
        return () => document.removeEventListener('pointerdown', outside);
    }, [query]);
    return <div ref={shell} className="settings-search-shell">
        <div className="settings-search-wrap">
            <Search size={16} aria-hidden="true"/>
            <input ref={search} type="search" className="settings-search" value={query} spellCheck={false}
                aria-label={t('Поиск настроек', 'Search settings')} placeholder={t('Найти настройку', 'Find a setting')}
                onChange={event => setQuery(event.target.value)}
                onKeyDown={event => {
                    if (event.key === 'Enter' && results.length) {
                        event.preventDefault();
                        choose(results[0].section.id, results[0].entry.target);
                    } else if (event.key === 'Escape' && query) {
                        event.preventDefault();
                        event.stopPropagation();
                        setQuery('');
                    }
                }}/>
            {!query && <kbd aria-hidden="true">Ctrl K</kbd>}
            {query && <button type="button" className="settings-search-clear" aria-label={t('Очистить поиск', 'Clear search')}
                onClick={() => { setQuery(''); search.current?.focus(); }}><X size={14}/></button>}
        </div>
        {words.length > 0 && <div className="settings-search-results" aria-live="polite">
            <div className="settings-search-label">{t('Результаты поиска', 'Search results')}</div>
            {results.map(({ section, entry }) => <button key={section.id + entry.label} type="button" className="settings-search-result"
                onClick={() => choose(section.id, entry.target)}>
                <span>{entry.label}<small>{section.label}</small></span><ChevronRight size={14} aria-hidden="true"/>
            </button>)}
            {!results.length && <p>{t('Ничего не найдено. Попробуйте другое слово.', 'No settings found. Try a different word.')}</p>}
        </div>}
    </div>;
}
