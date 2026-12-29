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
            { id: 'appearance', label: t('Оформление', 'Appearance'), description: t('Цвета, язык и оформление рабочего пространства.', 'Colors, language and workspace appearance.'),
                entries: [{ label: t('Цветовая тема', 'Color theme'), target: 'settings-themes', aliases: 'skin colours dark светлая тёмная сакура' },
                    { label: t('Язык интерфейса', 'Interface language'), target: 'settings-language', aliases: 'locale русский english' }] },
            { id: 'chat', label: t('Чат', 'Chat'), description: t('Читаемость сообщений и отображение работы Веры.', 'Message readability and agent activity display.'),
                entries: [{ label: t('Размер текста', 'Text size'), target: 'settings-chat-font', aliases: 'шрифт масштаб font typography zoom' },
                    { label: t('Плотность сообщений', 'Message density'), target: 'settings-chat-density', aliases: 'compact компактный spacing' },
                    { label: t('Показывать логи при запуске', 'Show logs on startup'), target: 'settings-chat-logs', aliases: 'logs debug trace инструмент tool терминал' }] },
            { id: 'general', label: t('Общие', 'General'), description: t('Поведение мини-Веры на рабочем столе.', 'Mini-Vera behavior on your desktop.'),
                entries: [{ label: t('Плавающий виджет и автономность', 'Floating widget and autonomy'), target: 'settings-general', aliases: 'pet анимация мини-вера' },
                    { label: t('Общие настройки виджета', 'Widget settings'), target: 'settings-general', aliases: 'виджет widget' }] },
        ]},
        { label: t('Агент', 'Agent'), sections: [
            { id: 'model', label: t('Модель', 'Model'), description: t('Локальные ресурсы, контекст, генерация и системные инструкции.', 'Local resources, context, generation and system instructions.'),
                entries: [{ label: t('Профиль ресурсов и контекст', 'Resource profile and context'), target: 'settings-model', aliases: 'экономный balanced context ctx память ram автосжатие автоматическое сжатие compact compaction' },
                    { label: t('Изображения и OCR', 'Images and OCR'), target: 'settings-vision', aliases: 'mmproj vision projector' },
                    { label: t('Графический ускоритель и GPU', 'Acceleration and GPU'), target: 'settings-acceleration', aliases: 'cuda vulkan cpu видеокарта offload' },
                    { label: t('Параметры генерации', 'Generation parameters'), target: 'settings-generation', aliases: 'temperature top_p top-p top-k top_k min-p min_p max_tokens repeat_penalty лимит токенов температура повтор' },
                    { label: t('Системный промпт', 'System prompt'), target: 'settings-prompt', aliases: 'инструкции instructions personality' }] },
            { id: 'voice', label: t('Голос', 'Voice'), description: t('Микрофон, распознавание речи, синтез и громкость.', 'Microphone, speech recognition, synthesis and volume.'),
                entries: [{ label: t('Микрофон и распознавание', 'Microphone and recognition'), target: 'settings-voice-input', aliases: 'mic audio microphone' },
                    { label: t('Голосовое обращение и ожидание фразы', 'Wake word and speech timeout'), target: 'settings-voice-activation', aliases: 'activation имя пауза' },
                    { label: t('Устройство вывода', 'Output device'), target: 'settings-voice-output', aliases: 'speaker звук audio' },
                    { label: t('Озвучивание, громкость и скорость', 'Speech, volume and speed'), target: 'settings-tts', aliases: 'tts synthesis Supertonic качество' }] },
            { id: 'memory', label: t('Память', 'Memory'), description: t('Профиль, сохранённые факты и карта связей.', 'Profile, remembered facts and the memory graph.'),
                entries: [{ label: t('Профиль и сохранённые факты', 'Profile and remembered facts'), target: 'settings-memory', aliases: 'memory граф поиск' }] },
        ]},
    ];
}

export function SettingsHome({ onSelect }: { onSelect: (id: string, target?: string) => void }) {
    const { t } = useVeraLocale();
    const groups = settingsCatalog(t);
    return <nav className="settings-nav settings-home" aria-label={t('Разделы настроек', 'Settings sections')}>
        {groups.map(group => <section key={group.label} className="settings-home-group">
            <h3>{group.label}</h3>
            <div className="settings-page-card">
                {group.sections.map(({ id, label, description }) =>
                    <button key={id} type="button" className="settings-nav-item settings-home-row" data-section={id}
                        aria-label={label} onClick={() => onSelect(id)}>
                        <span className="settings-home-icon"><SettingsGlyph section={id}/></span>
                        <span className="settings-row-copy"><strong>{label}</strong><small>{description}</small></span>
                        <ChevronRight className="settings-home-chevron" size={17} aria-hidden="true"/>
                    </button>)}
            </div>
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
