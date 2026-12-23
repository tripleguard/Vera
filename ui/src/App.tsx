import { SettingsGlyph, type SettingsSection } from './components/SettingsGlyph';
import { SkillGlyph } from './components/SkillGlyph';
import { VeraWordmark } from './components/VeraWordmark';
import { WorkspaceFileMenu, WorkspaceFileNameDialog, type WorkspaceFileMenuPosition, type WorkspaceFileTarget } from './components/WorkspaceFileMenu';
import { useSyncExternalStore, useEffect, useState, useRef, useCallback, useMemo, useLayoutEffect, useId, memo, lazy, Suspense, type ReactNode } from 'react';
import { motion, AnimatePresence } from 'framer-motion';
import { Zap, X, ExternalLink, FolderOpen, FileText, FileStack, FilePlus2, Mic, MicOff, ArrowUp, Check, ChevronDown, ChevronRight, Pin, Trash2, Search, Plus, Save, PanelRight, PanelLeft, Volume2, Globe2, Minus, Maximize2, Minimize2, TerminalSquare, UploadCloud, Folder, File as FileIcon, RefreshCw, BookOpen, Wrench, Settings, Square } from 'lucide-react';
import ReactMarkdown from 'react-markdown';
import { version as appVersion } from '../package.json';
import { attachmentImage, connectAgent, type AgentConnection, veraFetch, WORKSPACE_DIRECTORY_STORAGE_KEY, type AttachmentRef } from './services/agentTransport';
import type { BrowserRequest } from './services/browser';
import { useVeraTheme, VERA_THEMES, type VeraThemeId } from './services/theme';
import { formatFactDate, getCategoryLabel, getMemorySourceLabel, mutateMemory, type MemoryFact, type MemoryPayload } from './services/memory';
import { SessionPanelWindow } from './components/SessionPanelWindow';
import {
    createSession,
    getSession,
    listSessions,
    loadSessionMessages,
    type TaskPlanView,
    type StoredMessage,
} from './services/sessionService';
import { ACTIVE_SESSION_EVENT, ACTIVE_SESSION_STORAGE_KEY, SESSIONS_REV_EVENT, SESSIONS_REV_STORAGE_KEY, bumpSessionsRevision, readActiveSessionId, writeActiveSessionId } from './services/sessionSync';

const ipcRenderer = window.veraDesktop || null;
const WorkspaceTerminal = lazy(() => import('./components/WorkspaceTerminal'));
const WorkspaceBrowser = lazy(() => import('./components/WorkspaceBrowser'));
const NotesView = lazy(() => import('./components/NotesView'));
const MemoryMap = lazy(() => import('./components/MemoryMap'));

const RUNTIME_MODEL_STORAGE_KEY = 'vera_runtime_model_name';
const WORKSPACE_PANEL_WIDTH_STORAGE_KEY = 'vera_workspace_panel_width';
const WORKSPACE_MIN_PANEL_WIDTH = 300;
const WORKSPACE_MIN_CHAT_WIDTH = 300;
const WORKSPACE_PANEL_WIDTH_PROPERTY = '--vera-workspace-panel-width';
const WORKSPACE_FILE_DRAG_TYPE = 'application/x-vera-workspace-file';
const IMAGE_MODE_OPTIONS = [
    { value: 'auto', label: 'Авто', description: 'Изображение для vision-модели, OCR для текстовой' },
    { value: 'ocr', label: 'Только текст — OCR', description: 'Прочитать надписи средствами Windows' },
    { value: 'vision', label: 'Изображение — vision', description: 'Передать картинку модели без OCR' },
    { value: 'both', label: 'Изображение и OCR', description: 'Картинка и отдельно распознанные надписи' },
];
const THINKING_LEVELS = [
    { value: 'auto', label: 'Авто', description: 'Без размышлений' },
    { value: 'low', label: 'Минимум', description: 'До 768 токенов' },
    { value: 'medium', label: 'Среднее', description: 'До 1024 токенов' },
    { value: 'high', label: 'Высокое', description: 'До 2048 токенов' },
];
const VISION_SUPPORT_OPTIONS = [
    { value: 'auto', label: 'Определять автоматически', description: 'По проектору или сведениям сервера' },
    { value: 'disabled', label: 'Текстовая модель', description: 'Надписи на картинках доступны через OCR' },
    { value: 'enabled', label: 'Модель поддерживает изображения', description: 'Для серверов без сведений о возможностях' },
];

type WorkspacePanelMode = 'files' | 'terminal' | 'browser';

type WorkspaceEntry = {
    name: string;
    path: string;
    isDirectory: boolean;
    size: number;
};

type ProjectEntry = {
    name: string;
    path: string;
    size: number;
    updatedAt: number;
};

type SkillEntry = {
    name: string;
    title: string;
    description: string;
    allowed_tools: string[];
    source: 'builtin' | 'user';
    activation: string;
    model_profile: string;
};

type ParsedMessage = {
    cleanText: string;
    sources: string[];
    docPath: string | null;
};

const TOOL_ACTIVITY_LABELS: Record<string, string> = {
    project_context: 'Проверяет окружение проекта',
    project_terminal: 'Работает в терминале проекта',
    preview_click: 'Проверяет кнопку сайта',
    project_write: 'Записывает файл проекта',
    project_mkdir: 'Создаёт папку проекта',
    preview_site: 'Проверяет сайт в браузере',
    powershell: 'Выполняет команду PowerShell',
    web_search: 'Ищет в интернете',
    browser: 'Работает во встроенном браузере',
    reminders: 'Обновляет напоминания и таймеры',
    heartbeat: 'Обновляет периодические задачи',
    power: 'Управляет питанием',
    system_sound: 'Управляет звуком',
    window: 'Управляет окнами',
    recycle_bin: 'Работает с корзиной',
    create_presentation: 'Создаёт презентацию',
    create_document: 'Создаёт документ',
    create_source: 'Создаёт исходный файл',
    run_source: 'Выполняет Python-файл',
    check_source: 'Проверяет синтаксис',
    code_interpreter: 'Выполняет код',
    read_document: 'Читает документ',
    memory_save: 'Сохраняет в память',
    memory_search: 'Ищет в памяти',
    calculator: 'Вычисляет',
    read_text_file: 'Читает текстовый файл',
    create_text_file: 'Создаёт текстовый файл',
    recognize_image_text: 'Распознаёт текст на изображении',
    find_local_path: 'Проверяет путь',
    open_local_path: 'Открывает файл или папку',
    search_apps: 'Ищет приложение',
    search_local_files: 'Ищет локальные файлы',
    resolve_alias: 'Проверяет алиас',
    weather: 'Получает погоду',
    currency: 'Проверяет курс валют',
    extract_web_page: 'Читает страницу',
    telegram: 'Работает с Telegram',
    open_app: 'Открывает приложение',
    close_app: 'Закрывает приложение',
    manage_files: 'Работает с файлами',
};

function getToolActivityLabel(toolName: string): string {
    return TOOL_ACTIVITY_LABELS[toolName] || `Выполняет: ${toolName.replace(/_/g, ' ')}`;
}

async function loadSkillCatalog(signal?: AbortSignal): Promise<SkillEntry[]> {
    const response = await veraFetch('/api/skills', { signal });
    const payload = await response.json();
    if (!response.ok) throw new Error(payload?.error || 'Не удалось загрузить навыки.');
    return Array.isArray(payload?.skills) ? payload.skills : [];
}

function parseMessage(text: string): ParsedMessage {
    const sources: string[] = [];
    let cleanText = text || '';
    let docPath: string | null = null;

    const docPathRe = /(Презентация создана|Документ сохранен|Документ сохранён|Файл создан):\s*([A-Z]:\\.*?\.(?:pptx|docx|xlsx|pdf|txt|md|csv|json))/i;
    const docMatch = /^(Файл создан): ([A-Z]:\\[^\r\n]+\.(?:txt|md|docx|xlsx|pptx|py))$/i.exec(cleanText)
        || docPathRe.exec(cleanText)
        || /(?:Markdown создан|Документ Word создан|Excel таблица создана):\s*([A-Z]:\\.*?\.(?:docx|xlsx|txt|md))/i.exec(cleanText);
    if (docMatch) {
        docPath = (docMatch[2] || docMatch[1]).trim();
    }

    const sourceBlockRe = /\s*\((?:источники?|sources?):\s*([^)]+)\)/gi;
    let blockMatch: RegExpExecArray | null = null;
    while ((blockMatch = sourceBlockRe.exec(cleanText)) !== null) {
        const urls = (blockMatch[1] || '').match(/https?:\/\/[^\s,)]+/g);
        if (urls) {
            for (const url of urls) {
                if (!sources.includes(url)) sources.push(url);
            }
        }
    }
    cleanText = cleanText.replace(sourceBlockRe, '');

    const standAloneUrls = cleanText.match(/https?:\/\/[^\s,)]+/g);
    if (standAloneUrls) {
        for (const url of standAloneUrls) {
            if (!sources.includes(url)) sources.push(url);
        }
        // Do not show raw URLs in assistant text; show them only as source buttons.
        cleanText = cleanText.replace(/https?:\/\/[^\s,)]+/g, '');
    }

    cleanText = cleanText
        .replace(/[ \t]{2,}/g, ' ')
        .replace(/\n{3,}/g, '\n\n')
        .trim();

    return { cleanText, sources, docPath };
}

function getDomain(url: string): string {
    try {
        return new URL(url).hostname.replace('www.', '');
    } catch {
        return url.slice(0, 30);
    }
}

function getFileExtension(fileName: string | undefined): string {
    if (!fileName) return 'ФАЙЛ';
    const parts = fileName.split('.');
    if (parts.length < 2) return 'ФАЙЛ';
    return parts[parts.length - 1].toUpperCase();
}

function getImageMimeType(fileName: string): string {
    const extension = fileName.split('.').pop()?.toLowerCase();
    const imageTypes: Record<string, string> = {
        avif: 'image/avif',
        bmp: 'image/bmp',
        gif: 'image/gif',
        heic: 'image/heic',
        heif: 'image/heif',
        jpeg: 'image/jpeg',
        jpg: 'image/jpeg',
        png: 'image/png',
        svg: 'image/svg+xml',
        webp: 'image/webp',
    };
    return extension ? imageTypes[extension] || '' : '';
}

function isImageFile(file: File): boolean {
    return file.type.startsWith('image/') || Boolean(getImageMimeType(file.name));
}

function formatFileSize(bytes: number | undefined): string {
    if (!bytes || bytes <= 0) return '';
    if (bytes < 1024) return `${bytes} Б`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(bytes < 10 * 1024 ? 1 : 0)} КБ`;
    return `${(bytes / (1024 * 1024)).toFixed(bytes < 10 * 1024 * 1024 ? 1 : 0)} МБ`;
}

interface AudioDeviceSelector {
    name: string;
    host_api: string;
}

interface AudioDeviceInfo extends AudioDeviceSelector {
    index: number;
    direction: 'input' | 'output';
    channels: number;
    default_samplerate: number;
    is_default: boolean;
}

interface ActiveAudioDevice extends Partial<AudioDeviceSelector> {
    default_samplerate?: number;
    fallback_reason?: string | null;
    error?: string;
}

interface AudioDevicesPayload {
    inputs: AudioDeviceInfo[];
    outputs: AudioDeviceInfo[];
    selected?: {
        input?: AudioDeviceSelector | null;
        output?: AudioDeviceSelector | null;
    };
    active?: {
        input?: ActiveAudioDevice;
        output?: ActiveAudioDevice;
    };
    error?: string;
}

function CodeBlock({ code, language, isLightMode }: { code: string, language: string, isLightMode: boolean }) {
    const [copied, setCopied] = useState(false);

    const handleCopy = async () => {
        try {
            await navigator.clipboard.writeText(code);
            setCopied(true);
            window.setTimeout(() => setCopied(false), 1200);
        } catch {
            setCopied(false);
        }
    };

    return (
        <div className={`rounded-xl border overflow-hidden ${isLightMode ? 'border-gray-200 bg-gray-50' : 'border-white/10 bg-black/30'}`}>
            <div className={`flex items-center justify-between px-3 py-2 text-[11px] ${isLightMode ? 'bg-gray-100 text-gray-500' : 'bg-black/30 text-white/50'}`}>
                <span className="uppercase tracking-wide">{language}</span>
                <button
                    onClick={handleCopy}
                    className={`px-2 py-1 rounded-md transition-colors ${isLightMode
                        ? 'hover:bg-gray-200 text-gray-600'
                        : 'hover:bg-white/10 text-white/70'
                        }`}
                    title="Скопировать код"
                >
                    {copied ? 'Скопировано' : 'Копировать'}
                </button>
            </div>
            <pre className={`m-0 p-3 overflow-x-auto text-[13px] leading-relaxed ${isLightMode ? 'text-gray-800' : 'text-gray-100'}`}>
                <code>{code}</code>
            </pre>
        </div>
    );
}

function AssistantMessageText({ text, isLightMode }: { text: string, isLightMode: boolean }) {
    const markdownComponents = useMemo(() => ({
        pre: ({ children }: any) => <>{children}</>,
        p: ({ children }: any) => <p className="whitespace-pre-wrap leading-relaxed mb-2 last:mb-0">{children}</p>,
        strong: ({ children }: any) => <strong className="font-semibold">{children}</strong>,
        em: ({ children }: any) => <em className="italic">{children}</em>,
        ul: ({ children }: any) => <ul className="list-disc pl-5 space-y-1 my-2">{children}</ul>,
        ol: ({ children }: any) => <ol className="list-decimal pl-5 space-y-1 my-2">{children}</ol>,
        li: ({ children }: any) => <li className="leading-relaxed">{children}</li>,
        blockquote: ({ children }: any) => (
            <blockquote className={`border-l-2 pl-3 italic my-2 ${isLightMode ? 'border-gray-300 text-gray-700' : 'border-white/20 text-white/70'}`}>
                {children}
            </blockquote>
        ),
        a: ({ href, children }: any) => (
            <a
                href={href}
                onClick={(e: React.MouseEvent<HTMLAnchorElement>) => {
                    if (href && ipcRenderer) {
                        e.preventDefault();
                        void ipcRenderer.openExternal(href);
                    }
                }}
                className="message-link underline underline-offset-2"
            >
                {children}
            </a>
        ),
        code: ({ inline, className, children }: any) => {
            const raw = String(children ?? '').replace(/\n$/, '');
            if (inline) {
                return (
                    <code className={`px-1 py-0.5 rounded text-[13px] ${isLightMode ? 'bg-gray-100 text-gray-800' : 'bg-white/10 text-gray-100'}`}>
                        {raw}
                    </code>
                );
            }
            const langMatch = /language-([a-zA-Z0-9_+.-]+)/.exec(className || '');
            return (
                <CodeBlock
                    code={raw}
                    language={langMatch?.[1] || 'text'}
                    isLightMode={isLightMode}
                />
            );
        },
    }), [isLightMode]);

    return (
        <div className="space-y-2">
            <ReactMarkdown
                components={markdownComponents}
            >
                {text}
            </ReactMarkdown>
        </div>
    );
}

function formatProcessingDuration(ms: number): string {
    if (ms < 1000) return 'менее 1 сек';
    const seconds = Math.round(ms / 1000);
    const minutes = Math.floor(seconds / 60);
    return minutes ? `${minutes} мин ${seconds % 60} сек` : `${seconds} сек`;
}

function ThinkingBlock({ thoughts, streaming, durationMs }: {
    thoughts: string;
    streaming?: boolean;
    durationMs?: number;
}) {
    const [isExpanded, setIsExpanded] = useState(false);
    const id = useId();
    const body = thoughts.replace(/^\s*(?:#{1,6}[ \t]+)?(?:\*\*|__)?thinking[ \t]+process(?:\*\*|__)?[ \t]*(?::[ \t]*(?:\*\*|__)?[ \t]*|(?=\r?\n|$))(?:[ \t]*\r?\n)*/i, '');
    const prefix = streaming && body.length < 48
        ? body.trimStart().replace(/^(?:#{1,6}[ \t]+)?(?:\*{1,2}|_{1,2})?/, '').toLowerCase() : null;
    if (!body.trim() || (prefix !== null && 'thinking process'.startsWith(prefix))) return null;
    const label = streaming ? 'Думает…' : durationMs === undefined
        ? 'Ход мысли'
        : `Обработка заняла ${formatProcessingDuration(durationMs)}`;

    return (
        <div className="reasoning-disclosure">
            <button
                type="button"
                id={`${id}-toggle`}
                onClick={(e) => {
                    e.stopPropagation();
                    setIsExpanded(open => !open);
                }}
                className="reasoning-toggle"
                aria-expanded={isExpanded}
                aria-controls={`${id}-content`}
            >
                <span>{label}</span>
                <ChevronRight className="reasoning-chevron" size={14} aria-hidden="true" />
            </button>
            <div
                id={`${id}-content`}
                className="reasoning-content"
                role="region"
                aria-labelledby={`${id}-toggle`}
                hidden={!isExpanded}
                tabIndex={0}
            >
                {isExpanded ? body : null}
            </div>
        </div>
    );
}

function SettingsToggle({
    checked,
    disabled,
    onChange,
    label,
    description,
}: {
    checked: boolean;
    disabled?: boolean;
    onChange: (checked: boolean) => void;
    label: string;
    description?: string;
}) {
    return (
        <button
            type="button"
            role="switch"
            aria-checked={checked}
            disabled={disabled}
            onClick={() => onChange(!checked)}
            className={`settings-toggle-row ${checked ? 'active' : ''}`}
        >
            <span className="settings-toggle-copy">
                <strong>{label}</strong>
                {description && <span>{description}</span>}
            </span>
            <span className="settings-switch" aria-hidden="true">
                <span className="settings-switch-thumb" />
            </span>
        </button>
    );
}

type SettingsChoice = {
    value: string;
    label: string;
    description?: string;
};

function useDropdownMenu() {
    const [open, setOpen] = useState(false);
    const rootRef = useRef<HTMLDivElement>(null);

    useEffect(() => {
        if (!open) return;
        const closeOnOutsideClick = (event: PointerEvent) => {
            if (!rootRef.current?.contains(event.target as Node)) setOpen(false);
        };
        const closeOnEscape = (event: KeyboardEvent) => {
            if (event.key === 'Escape') {
                event.preventDefault();
                event.stopImmediatePropagation();
                setOpen(false);
                rootRef.current?.querySelector<HTMLButtonElement>('button')?.focus();
            }
        };
        document.addEventListener('pointerdown', closeOnOutsideClick);
        document.addEventListener('keydown', closeOnEscape, true);
        return () => {
            document.removeEventListener('pointerdown', closeOnOutsideClick);
            document.removeEventListener('keydown', closeOnEscape, true);
        };
    }, [open]);

    return { open, setOpen, rootRef };
}

function SettingsChoiceMenu({
    value,
    options,
    ariaLabel,
    onChange,
}: {
    value: string;
    options: SettingsChoice[];
    ariaLabel: string;
    onChange: (value: string) => void;
}) {
    const { open, setOpen, rootRef } = useDropdownMenu();
    const menuId = useId();
    const [activeIndex, setActiveIndex] = useState(0);
    const selected = options.find(option => option.value === value) || options[0];

    const choose = (nextValue: string) => {
        onChange(nextValue);
        setOpen(false);
        rootRef.current?.querySelector<HTMLButtonElement>('button')?.focus();
    };

    useEffect(() => {
        if (open) setActiveIndex(Math.max(0, options.findIndex(option => option.value === value)));
    }, [open, value, options]);

    useEffect(() => {
        if (open) rootRef.current?.querySelectorAll<HTMLButtonElement>('[role="option"]')[activeIndex]?.focus();
    }, [open, activeIndex, rootRef]);

    return (
        <div className={`audio-device-menu settings-choice-menu ${open ? 'open' : ''}`} ref={rootRef}
            onKeyDown={event => {
                if (event.key === 'Tab' && open) {
                    setOpen(false);
                    rootRef.current?.querySelector<HTMLButtonElement>('button')?.focus();
                }
                if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) return;
                event.preventDefault();
                if (!open) { setOpen(true); return; }
                setActiveIndex(index => event.key === 'Home' ? 0 : event.key === 'End' ? options.length - 1
                    : (index + (event.key === 'ArrowDown' ? 1 : -1) + options.length) % options.length);
            }}>
            <button
                type="button"
                className="audio-device-trigger"
                aria-label={ariaLabel}
                aria-haspopup="listbox"
                aria-expanded={open}
                aria-controls={open ? menuId : undefined}
                onClick={() => setOpen(current => !current)}
            >
                <span className="audio-device-trigger-copy">
                    <strong>{selected.label}</strong>
                    {selected.description && <span>{selected.description}</span>}
                </span>
                <ChevronDown size={16} />
            </button>
            {open && (
                <div id={menuId} className="audio-device-options" role="listbox" aria-label={ariaLabel}>
                    {options.map((option, index) => {
                        const isSelected = option.value === selected.value;
                        return (
                            <button
                                key={option.value}
                                type="button"
                                role="option"
                                aria-selected={isSelected}
                                tabIndex={index === activeIndex ? 0 : -1}
                                className={isSelected ? 'selected' : ''}
                                onClick={() => choose(option.value)}
                            >
                                <span className="audio-device-option-main">
                                    <strong>{option.label}</strong>
                                    {option.description && <span>{option.description}</span>}
                                </span>
                            </button>
                        );
                    })}
                </div>
            )}
        </div>
    );
}

function AudioDeviceMenu({
    devices,
    value,
    systemLabel,
    disabled,
    onChange,
}: {
    devices: AudioDeviceInfo[];
    value?: AudioDeviceSelector | null;
    systemLabel: string;
    disabled?: boolean;
    onChange: (selector: AudioDeviceSelector | null) => void;
}) {
    const { open, setOpen, rootRef } = useDropdownMenu();
    const selected = value
        ? devices.find(device => (
            device.name === value.name && device.host_api === value.host_api
        )) || value
        : null;

    const choose = (selector: AudioDeviceSelector | null) => {
        onChange(selector);
        setOpen(false);
    };

    return (
        <div className={`audio-device-menu ${open ? 'open' : ''}`} ref={rootRef}>
            <button
                type="button"
                className="audio-device-trigger"
                aria-haspopup="listbox"
                aria-expanded={open}
                disabled={disabled}
                onClick={() => setOpen(current => !current)}
            >
                <span className="audio-device-trigger-copy">
                    <strong>{selected?.name || systemLabel}</strong>
                    <span>{selected ? selected.host_api : 'Автоматический выбор Windows'}</span>
                </span>
                <ChevronDown size={16} />
            </button>
            {open && (
                <div className="audio-device-options" role="listbox">
                    <button
                        type="button"
                        role="option"
                        aria-selected={!value}
                        className={!value ? 'selected' : ''}
                        onClick={() => choose(null)}
                    >
                        <span className="audio-device-option-main">
                            <strong>{systemLabel}</strong>
                            <span>Следовать настройкам Windows</span>
                        </span>
                    </button>
                    {devices.map(device => {
                        const isSelected = value?.name === device.name
                            && value?.host_api === device.host_api;
                        return (
                            <button
                                key={`${device.host_api}:${device.index}`}
                                type="button"
                                role="option"
                                aria-selected={isSelected}
                                className={isSelected ? 'selected' : ''}
                                onClick={() => choose({ name: device.name, host_api: device.host_api })}
                            >
                                <span className="audio-device-option-main">
                                    <strong>{device.name}</strong>
                                    <span>
                                        {device.host_api} · {Math.round(device.default_samplerate / 1000)} кГц
                                        {device.is_default ? ' · системное' : ''}
                                    </span>
                                </span>
                            </button>
                        );
                    })}
                </div>
            )}
        </div>
    );
}

function SettingsModal({
    pendingLlama,
    isOpen,
    onClose,
    currentThemeId,
    onThemeChange,
    initialSection,
}: {
    isOpen: boolean;
    onClose: () => void;
    currentThemeId: VeraThemeId;
    onThemeChange: (themeId: VeraThemeId) => void;
    initialSection?: string;
    pendingLlama?: string;
}) {
    const [config, setConfig] = useState<any>(null);
    const [tasks, setTasks] = useState<any[]>([]);
    const [memory, setMemory] = useState<MemoryPayload | null>(null);
    const [settingsRuntimeInfo, setSettingsRuntimeInfo] = useState<RuntimeInfo | null>(null);
    const [imageCapability, setImageCapability] = useState<{ vision: boolean | null; warning?: string } | null>(null);
    const [audioDevices, setAudioDevices] = useState<AudioDevicesPayload | null>(null);
    const [audioTest, setAudioTest] = useState<{ kind: 'input' | 'output'; text: string } | null>(null);
    const [testingAudio, setTestingAudio] = useState<'input' | 'output' | null>(null);
    const [applyingAudio, setApplyingAudio] = useState<'input' | 'output' | null>(null);
    const [profileDrafts, setProfileDrafts] = useState<Record<string, string>>({});
    const [memoryView, setMemoryView] = useState<'map' | 'list'>('map');
    const [memorySearch, setMemorySearch] = useState('');
    const [memoryCategory, setMemoryCategory] = useState('all');
    const [loading, setLoading] = useState(false);
    const [message, setMessage] = useState('');
    const [configLoaded, setConfigLoaded] = useState(false);
    const [configDirty, setConfigDirty] = useState(false);
    const [tasksDirty, setTasksDirty] = useState(false);
    const [promptSettings, setPromptSettings] = useState<{
        content: string; default_content: string; is_custom: boolean; max_chars: number;
    } | null>(null);
    const [promptDraft, setPromptDraft] = useState('');
    const [promptCustom, setPromptCustom] = useState(false);
    const [promptError, setPromptError] = useState('');
    const [promptLoading, setPromptLoading] = useState(false);
    const promptDirty = promptSettings !== null && (
        promptDraft !== promptSettings.content || promptCustom !== promptSettings.is_custom
    );
    const [activeSettingsSection, setActiveSettingsSection] = useState('appearance');
    const [widgetVisible, setWidgetVisibleState] = useState(true);
    const [widgetAutonomy, setWidgetAutonomy] = useState(false);
    const [widgetAutonomySaving, setWidgetAutonomySaving] = useState(false);
    const settingsContentRef = useRef<HTMLDivElement>(null);
    const settingsDialogRef = useRef<HTMLDivElement>(null);
    const closeButtonRef = useRef<HTMLButtonElement>(null);
    const closeSettingsRef = useRef(onClose);
    const unsavedSettingsRef = useRef(false);
    const savingSettingsRef = useRef(false);
    closeSettingsRef.current = onClose;
    savingSettingsRef.current = loading;
    unsavedSettingsRef.current = configDirty || tasksDirty || promptDirty;

    const settingsSections = ([
        { id: 'appearance', label: 'Оформление' },
        { id: 'memory', label: 'Память' },
        { id: 'general', label: 'Общие' },
        { id: 'model', label: 'Модель' },
        { id: 'voice', label: 'Голос' },
        { id: 'automation', label: 'Автоматизация' },
    ] satisfies { id: SettingsSection; label: string }[]).filter(section => ['appearance', 'memory', 'general', 'model', 'voice'].includes(section.id));

    const goToSettingsSection = (sectionId: string) => {
        setActiveSettingsSection(sectionId);
        if (settingsContentRef.current) settingsContentRef.current.scrollTop = 0;
    };

    const closeSettings = () => {
        if (loading) return;
        if ((configDirty || tasksDirty || promptDirty) && !window.confirm('Есть несохранённые изменения. Закрыть настройки без сохранения?')) return;
        onClose();
    };

    const loadPromptSettings = useCallback(async (signal?: AbortSignal) => {
        setPromptLoading(true);
        setPromptError('');
        setPromptSettings(null);
        try {
            const response = await veraFetch('/api/system-prompt', { signal });
            const data = await response.json();
            if (!response.ok) throw new Error(data.error || 'Не удалось загрузить промпт.');
            if (signal?.aborted) return;
            setPromptSettings(data);
            setPromptDraft(data.content);
            setPromptCustom(data.is_custom);
        } catch (error: any) {
            if (!signal?.aborted) setPromptError(error.message);
        } finally {
            if (!signal?.aborted) setPromptLoading(false);
        }
    }, []);

    useEffect(() => {
        if (!isOpen) return;
        const controller = new AbortController();
        void loadPromptSettings(controller.signal);
        return () => controller.abort();
    }, [isOpen, loadPromptSettings]);

    useEffect(() => {
        if (!isOpen) return;
        const controller = new AbortController();
        setImageCapability(null);
        void veraFetch('/api/image-options', { signal: controller.signal })
            .then(response => response.json())
            .then(data => {
                if (!controller.signal.aborted)
                    setImageCapability({
                        vision: typeof data.vision === 'boolean' ? data.vision : null,
                        warning: typeof data.warning === 'string' ? data.warning : undefined,
                    });
            }).catch(() => {
                if (!controller.signal.aborted) setImageCapability({ vision: null });
            });
        return () => controller.abort();
    }, [isOpen]);

    useEffect(() => {
        if (!isOpen) return;
        const previousFocus = document.activeElement as HTMLElement | null;
        closeButtonRef.current?.focus({ preventScroll: true });
        const onKeyDown = (event: KeyboardEvent) => {
            if (event.key === 'Escape') {
                event.preventDefault();
                if (savingSettingsRef.current) return;
                if (unsavedSettingsRef.current && !window.confirm('Есть несохранённые изменения. Закрыть настройки без сохранения?')) return;
                closeSettingsRef.current();
            } else if (event.key === 'Tab' && settingsDialogRef.current) {
                const controls = Array.from(settingsDialogRef.current.querySelectorAll<HTMLElement>(
                    'button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'
                )).filter(element => element.getClientRects().length > 0);
                if (!controls.length) return;
                const first = controls[0];
                const last = controls[controls.length - 1];
                if (event.shiftKey && document.activeElement === first) {
                    event.preventDefault();
                    last.focus();
                } else if (!event.shiftKey && document.activeElement === last) {
                    event.preventDefault();
                    first.focus();
                }
            }
        };
        document.addEventListener('keydown', onKeyDown);
        return () => {
            document.removeEventListener('keydown', onKeyDown);
            previousFocus?.focus();
        };
    }, [isOpen]);

    useEffect(() => {
        if (isOpen) {
            setActiveSettingsSection(initialSection || 'appearance');
            setMessage('');
            setConfigLoaded(false);
            setConfigDirty(false);
            setTasksDirty(false);
            setConfig({ model: {}, audio: {}, tts: {} });
            setSettingsRuntimeInfo(null);
            setAudioDevices(null);
            setAudioTest(null);
            Promise.all([
                veraFetch('/api/config').then(res => res.json()),
                veraFetch('/api/heartbeat-tasks').then(res => res.json()),
                veraFetch('/api/memory').then(res => res.json()),
                veraFetch('/api/runtime-info')
                    .then(res => res.ok ? res.json() : null)
                    .catch(() => null),
                ipcRenderer
                    ? ipcRenderer.invoke('get-widget-visibility').catch(() => true)
                    : Promise.resolve(true),
            ])
                .then(([cfgData, tasksData, memoryData, runtimeData, currentWidgetVisible]) => {
                    const normalizedConfig = {
                        ...cfgData,
                        ...({
                            activation_word: cfgData?.activation_word ?? 'Вера',
                            silence_timeout: cfgData?.silence_timeout ?? 2,
                        }),
                        audio: {
                            input_device: null,
                            output_device: null,
                            ...(cfgData?.audio || {}),
                        },
                        tts: {
                            ...(cfgData?.tts || {}),
                            speak_responses: cfgData?.tts?.speak_responses || 'voice_only',
                        },
                        model: {
                            ...(cfgData?.model || {}),
                        },
                    };
                    initialDevice.current = normalizedConfig.model?.device;
                    setConfig(normalizedConfig);
                    setConfigLoaded(true);
                    setTasks(Array.isArray(tasksData) ? tasksData : []);
                    setMemory({
                        profile: memoryData?.profile || {},
                        facts: Array.isArray(memoryData?.facts) ? memoryData.facts : [],
                        categories: Array.isArray(memoryData?.categories) ? memoryData.categories : [],
                    });
                    if (memoryData?.error) setMessage(memoryData.error);
                    if (runtimeData) {
                        setSettingsRuntimeInfo(runtimeData);
                    }

                    setWidgetVisibleState(currentWidgetVisible !== false);
                    setProfileDrafts(memoryData?.profile || {});
                })
                .catch(err => setMessage('Ошибка загрузки настроек: ' + err.message));
        }
    }, [initialSection, isOpen]);

    useEffect(() => {
        if (!isOpen || activeSettingsSection !== 'voice') return;
        const request = new AbortController();
        void veraFetch('/api/audio/devices', { signal: request.signal })
            .then(response => response.json())
            .then(result => {
                if (!request.signal.aborted) setAudioDevices(result);
            })
            .catch(error => {
                if (!request.signal.aborted) setAudioDevices({ inputs: [], outputs: [], error: String(error) });
            });
        return () => request.abort();
    }, [activeSettingsSection, isOpen]);

    useEffect(() => {
        if (!ipcRenderer) return;
        const handleWidgetVisibilityChanged = (_event: unknown, visible: boolean) => {
            setWidgetVisibleState(visible !== false);
        };
        ipcRenderer.on('widget-visibility-changed', handleWidgetVisibilityChanged);
        const handleWidgetAutonomyChanged = (_event: unknown, enabled: boolean) => setWidgetAutonomy(enabled);
        ipcRenderer.on('widget-autonomy-changed', handleWidgetAutonomyChanged);
        return () => {
            ipcRenderer.removeListener('widget-visibility-changed', handleWidgetVisibilityChanged);
            ipcRenderer.removeListener('widget-autonomy-changed', handleWidgetAutonomyChanged);
        };
    }, []);

    const initialDevice = useRef<string | undefined>(undefined);
    const [probeFailed, setProbeFailed] = useState(false);
    const [accelerator, setAccelerator] = useState<{
        active: string | null; driver: string | null; build: number | null; installed: boolean;
    } | null>(null);
    const [cudaPackage, setCudaPackage] = useState<{tag: string; bytes: number} | null>(null);
    const [cudaBusy, setCudaBusy] = useState(false);
    const [cudaMessage, setCudaMessage] = useState('');
    const [customDevice, setCustomDevice] = useState(false);
    useEffect(() => {
        if (!isOpen) setCustomDevice(false);
        if (!isOpen || activeSettingsSection !== 'model' || !configLoaded || config?.model?.use_external_server) return;
        let cancelled = false;
        setProbeFailed(false);
        void veraFetch('/api/llama-device')
            .then(async response => {
                const status = await response.json();
                if (!response.ok) throw new Error();
                if (!cancelled) setAccelerator(status);
            }).catch(() => { if (!cancelled) { setAccelerator(null); setProbeFailed(true); } });
        return () => { cancelled = true; };
    }, [isOpen, activeSettingsSection, configLoaded, config?.model?.use_external_server]);

    if (!isOpen) return null;

    const device = config?.model?.device || 'auto';
    const manual = customDevice || !['auto', 'none', 'vulkan', 'cuda'].includes(device);
    const missingCuda = !config?.model?.use_external_server && device === 'cuda' && initialDevice.current !== 'cuda' && (!accelerator?.installed || !accelerator.driver);
    const cudaAction = async () => {
        setCudaBusy(true);
        setCudaMessage(cudaPackage ? 'Скачиваю и проверяю файлы CUDA…' : 'Проверяю совместимые версии…');
        try {
            const response = await veraFetch('/api/llama-update' +
                (cudaPackage ? '/install' : '') + '?engine=cuda', cudaPackage ? {
                method: 'POST', headers: { 'Content-Type': 'application/json' },
                body: JSON.stringify({ tag: cudaPackage.tag })
            } : {});
            const result: LlamaUpdateInfo = await response.json();
            if (!response.ok || result.status === 'error') throw new Error(result.error || 'Не удалось получить CUDA.');
            if (result.installed) {
                setAccelerator(previous => previous && { ...previous, installed: true });
                setCudaPackage(null);
                setCudaMessage('CUDA установлена. Для применения сохраните выбор и перезапустите Веру.');
            } else if (result.update_available) {
                if (!result.latest?.tag || typeof result.latest.bytes !== 'number' || result.latest.bytes <= 0) {
                    throw new Error('В релизе CUDA отсутствуют данные о загрузке.');
                }
                setCudaPackage({ tag: result.latest.tag, bytes: result.latest.bytes });
                setCudaMessage('Доступна сборка ' + result.latest.tag + '.');
            } else {
                setCudaPackage(null);
                setCudaMessage(noLlamaUpdateMessage(result, 'llama.cpp для CUDA'));
            }
        } catch (error) {
            setCudaPackage(null);
            setCudaMessage(error instanceof Error ? error.message : String(error));
        } finally { setCudaBusy(false); }
    };

    const llamaCppBuild = accelerator?.build ?? settingsRuntimeInfo?.llama_cpp?.build;
    const llamaCppRawVersion = String(settingsRuntimeInfo?.llama_cpp?.raw || '').split('\n')[0].trim();
    const llamaCppVersionLabel = typeof llamaCppBuild === 'number' && Number.isFinite(llamaCppBuild)
        ? `b${llamaCppBuild}`
        : (llamaCppRawVersion || (settingsRuntimeInfo ? 'Не определена' : 'Проверяю...'));

    const handleSave = async () => {
        const numericDrafts = [
            config?.silence_timeout,
            config?.model?.ctx_size,
            config?.model?.temperature,
            config?.model?.top_p,
            config?.tts?.volume,
            config?.tts?.speed,
            config?.tts?.total_steps,
        ];
        if (numericDrafts.includes('')) {
            setMessage('Заполните очищенные числовые поля.');
            return;
        }
        if (!configLoaded) {
            setMessage('Настройки агента пока недоступны. Дождитесь подключения к серверу.');
            return;
        }
        if (promptDirty && (!promptDraft.trim() || promptDraft.length > (promptSettings?.max_chars ?? 16000))) {
            setMessage('Ошибка: промпт должен содержать текст и укладываться в лимит символов.');
            return;
        }
        setLoading(true);
        try {
            let restart = configDirty;
            if (promptDirty) {
                const response = await veraFetch('/api/system-prompt', {
                    method: 'POST',
                    headers: { 'Content-Type': 'application/json' },
                    body: JSON.stringify({ content: promptCustom ? promptDraft : null }),
                });
                const data = await response.json();
                if (!response.ok) throw new Error(data.error || 'Не удалось сохранить промпт.');
                setPromptSettings(data);
                setPromptDraft(data.content);
                setPromptCustom(data.is_custom);
            }
            if (configDirty) {
                const response = await veraFetch('/api/config', {
                    method: 'POST',
                    headers: { 'Content-Type': 'application/json' },
                    body: JSON.stringify(config)
                });
                {
                    const saved = await response.json();
                    if (!response.ok) throw new Error(saved.error || 'Не удалось сохранить настройки.');
                    restart = saved.restart_required === true;
                }
                setConfigDirty(false);
            }
            if (tasksDirty) {
                const response = await veraFetch('/api/heartbeat-tasks', {
                    method: 'POST',
                    headers: { 'Content-Type': 'application/json' },
                    body: JSON.stringify({ tasks: tasks })
                });
                if (!response.ok) throw new Error(`Сервер не сохранил задачи (HTTP ${response.status}).`);
                setTasksDirty(false);
            }
            setLoading(false);
            if (restart) {
                setMessage('Настройки сохранены. Приложение перезапустится для их применения.');
                window.setTimeout(() => {
                    onClose();
                    if (ipcRenderer) ipcRenderer.send('restart-app');
                    else window.location.reload();
                }, 400);
            } else {
                setMessage(configDirty ? 'Настройки сохранены.' :
                    promptDirty ? 'Промпт сохранён. Применится со следующего запроса.' : 'Задачи сохранены.');
            }

        } catch (err: any) {
            setMessage('Ошибка сохранения: ' + err.message);
            setLoading(false);
        }
    };

    const handleChange = (section: string, field: string, value: any, type: string, markDirty = true) => {
        let val = value;
        if (type === 'number' || type === 'float') {
            if (value === '') {
                val = '';
            } else {
                const parsed = type === 'number' ? Number.parseInt(value, 10) : Number.parseFloat(value);
                val = Number.isFinite(parsed) ? parsed : value;
            }
        } else if (type === 'boolean') {
            val = value === 'true' || value === true;
        }

        setConfig((prev: any) => {
            const newConfig = { ...prev };
            if (section) {
                newConfig[section] = { ...newConfig[section], [field]: val };
            } else {
                newConfig[field] = val;
            }
            return newConfig;
        });
        if (markDirty) setConfigDirty(true);
    };

    const applyWidgetVisibility = async (visible: boolean) => {
        const previous = widgetVisible;
        setWidgetVisibleState(visible);
        if (!ipcRenderer) return;
        try {
            const result = await ipcRenderer.invoke(
                'set-widget-visibility',
                visible,
            ) as { visible?: boolean };
            setWidgetVisibleState(result?.visible !== false);
        } catch (error: any) {
            setWidgetVisibleState(previous);
            setMessage(`Не удалось изменить видимость виджета: ${error.message}`);
        }
    };

    const applyWidgetAutonomy = async (enabled: boolean) => {
        if (!ipcRenderer) return;
        setWidgetAutonomySaving(true);
        try {
            setWidgetAutonomy(await ipcRenderer.invoke<boolean>('set-widget-autonomy', enabled));
        } catch (error) {
            setMessage(`Не удалось изменить активность мини-Веры: ${String(error)}`);
        } finally {
            setWidgetAutonomySaving(false);
        }
    };

    const handleAddTask = () => {
        const now = new Date();
        const pad = (n: number) => n.toString().padStart(2, '0');
        const created_at = `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}-${pad(now.getHours())}-${pad(now.getMinutes())}`;

        setTasks(prev => [...prev, {
            task_text: "Новая задача",
            time: "12:00",
            recurring: "daily",
            created_at: created_at,
            last_run: null,
            enabled: true,
            target_date: null,
            interval_minutes: 0
        }]);
        setTasksDirty(true);
    };

    const handleTaskChange = (index: number, field: string, value: any) => {
        setTasks(prev => {
            const newTasks = [...prev];
            newTasks[index] = { ...newTasks[index], [field]: value };
            return newTasks;
        });
        setTasksDirty(true);
    };

    const handleRemoveTask = (index: number) => {
        setTasks(prev => prev.filter((_, i) => i !== index));
        setTasksDirty(true);
    };

    const handleToggleFactPin = async (fact: MemoryFact) => {
        const nextPinned = !fact.pinned;
        setMemory(prev => prev ? {
            ...prev,
            facts: prev.facts.map(item => item.id === fact.id ? { ...item, pinned: nextPinned } : item),
        } : prev);
        try {
            await mutateMemory(`facts/${encodeURIComponent(fact.id)}`, {
                method: 'PATCH',
                headers: { 'Content-Type': 'application/json' },
                body: JSON.stringify({ pinned: nextPinned }),
            });
        } catch (err: any) {
            setMessage('Ошибка памяти: ' + err.message);
            setMemory(prev => prev ? {
                ...prev,
                facts: prev.facts.map(item => item.id === fact.id ? { ...item, pinned: fact.pinned } : item),
            } : prev);
        }
    };

    const handleDeleteFact = async (fact: MemoryFact) => {
        const previous = memory;
        setMemory(prev => prev ? {
            ...prev,
            facts: prev.facts.filter(item => item.id !== fact.id),
        } : prev);
        try {
            await mutateMemory(`facts/${encodeURIComponent(fact.id)}`, {
                method: 'DELETE',
            });
        } catch (err: any) {
            setMessage('Ошибка памяти: ' + err.message);
            setMemory(previous);
        }
    };

    const filteredMemoryFacts = (memory?.facts || []).filter(fact => {
        const query = memorySearch.trim().toLowerCase();
        const matchesSearch = !query || fact.text.toLowerCase().includes(query) || fact.category.toLowerCase().includes(query) || getCategoryLabel(fact.category).toLowerCase().includes(query);
        const matchesCategory = memoryCategory === 'all' || fact.category === memoryCategory;
        return matchesSearch && matchesCategory;
    });

    const handleProfileDraftChange = (key: string, value: string) => {
        setProfileDrafts(prev => ({ ...prev, [key]: value }));
    };

    const handleSaveProfileField = async (key: string) => {
        const value = (profileDrafts[key] || '').trim();
        if (!value) {
            setMessage('Поле профиля не может быть пустым.');
            return;
        }

        const previousProfile = memory?.profile || {};
        setMemory(prev => prev ? {
            ...prev,
            profile: { ...prev.profile, [key]: value },
        } : prev);

        try {
            await mutateMemory(`profile/${encodeURIComponent(key)}`, {
                method: 'PATCH',
                headers: { 'Content-Type': 'application/json' },
                body: JSON.stringify({ value }),
            });
        } catch (err: any) {
            setMessage('Ошибка профиля: ' + err.message);
            setMemory(prev => prev ? { ...prev, profile: previousProfile } : prev);
            setProfileDrafts(previousProfile);
        }
    };

    const handleDeleteProfileField = async (key: string) => {
        const previousProfile = memory?.profile || {};
        setMemory(prev => {
            if (!prev) return prev;
            const nextProfile = { ...prev.profile };
            delete nextProfile[key];
            return { ...prev, profile: nextProfile };
        });
        setProfileDrafts(prev => {
            const next = { ...prev };
            delete next[key];
            return next;
        });

        try {
            await mutateMemory(`profile/${encodeURIComponent(key)}`, {
                method: 'DELETE',
            });
        } catch (err: any) {
            setMessage('Ошибка профиля: ' + err.message);
            setMemory(prev => prev ? { ...prev, profile: previousProfile } : prev);
            setProfileDrafts(previousProfile);
        }
    };

    const profileEntries = Object.entries(memory?.profile || {});
    const ttsVolumePercent = Math.round(
        Math.max(0, Math.min(100, Number(config?.tts?.volume ?? 50))),
    );

    const handleTtsVolumePercent = (value: number) => {
        const percent = Math.max(0, Math.min(100, Number.isFinite(value) ? value : 0));
        handleChange('tts', 'volume', Math.round(percent), 'number');
        handleChange('tts', 'volume_scale', 'percent_v2', 'string');
    };

    const applyAudioDevice = async (
        kind: 'input' | 'output',
        selector: AudioDeviceSelector | null,
    ) => {
        const field = `${kind}_device`;
        const previous = config.audio?.[field] || null;
        handleChange('audio', field, selector, 'object', false);
        setApplyingAudio(kind);
        setAudioTest(null);
        try {
            const response = await veraFetch('/api/audio/device', {
                method: 'POST',
                headers: { 'Content-Type': 'application/json' },
                body: JSON.stringify({ kind, device: selector }),
            });
            const payload = await response.json();
            if (!response.ok) throw new Error(payload?.error || 'Устройство не применено');
            setAudioDevices(current => current ? {
                ...current,
                selected: { ...current.selected, [kind]: selector },
                active: { ...current.active, [kind]: payload.active },
            } : current);
            const label = payload.active?.name || (kind === 'input' ? 'системный микрофон' : 'системный выход');
            setAudioTest({
                kind,
                text: payload.warning || `${kind === 'input' ? 'Микрофон' : 'Выход'} переключён: ${label}`,
            });
        } catch (error: any) {
            handleChange('audio', field, previous, 'object', false);
            setAudioTest({ kind, text: `Ошибка: ${error.message}` });
        } finally {
            setApplyingAudio(null);
        }
    };

    const runAudioTest = async (kind: 'input' | 'output') => {
        setTestingAudio(kind);
        setAudioTest(null);
        try {
            const response = await veraFetch(`/api/audio/test-${kind}`, {
                method: 'POST',
            });
            const payload = await response.json();
            if (!response.ok) throw new Error(payload?.error || 'Проверка не выполнена');
            const text = kind === 'input'
                ? (payload.signal_detected
                    ? `Микрофон работает · пик ${Math.round(Number(payload.peak || 0) * 100)}%`
                    : 'Сигнал не обнаружен. Скажите что-нибудь громче и повторите проверку.')
                : 'Тестовая фраза отправлена на выбранное устройство.';
            setAudioTest({ kind, text });
        } catch (error: any) {
            setAudioTest({ kind, text: `Ошибка: ${error.message}` });
        } finally {
            setTestingAudio(null);
        }
    };

    return (
        <div className="settings-overlay absolute inset-0 flex items-center justify-center text-[var(--vera-text)]">
            <motion.div
                ref={settingsDialogRef}
                role="dialog"
                aria-modal="true"
                aria-labelledby="vera-settings-title"
                initial={{ opacity: 0 }}
                animate={{ opacity: 1 }}
                exit={{ opacity: 0 }}
                className="vera-settings w-full h-full flex flex-col overflow-hidden"
            >
                {/* Header */}
                <div className="settings-header flex items-center justify-between px-5 border-b no-drag-region">
                    <div className="text-lg font-medium flex items-center gap-2">
                        Vera
                    </div>
                    <button ref={closeButtonRef} onClick={closeSettings} aria-label="Закрыть настройки" className="settings-close-button">
                        <X size={20} />
                    </button>
                </div>

                <div className="settings-layout min-h-0 flex-1 no-drag-region">
                    <aside className="settings-nav">
                        <div className="settings-nav-label">Разделы</div>
                        {settingsSections.map(({ id, label }) => (
                            <button
                                key={id}
                                type="button"
                                onClick={() => goToSettingsSection(id)}
                                aria-current={activeSettingsSection === id ? 'page' : undefined}
                                className={`settings-nav-item ${activeSettingsSection === id ? 'active' : ''}`}
                            >
                                <SettingsGlyph section={id} />
                                <span>{label}</span>
                            </button>
                        ))}
                    </aside>

                    {/* Body (Scrollable fields) */}
                    <div ref={settingsContentRef} className="settings-content flex-1 overflow-y-auto p-6 space-y-8">
                    {!config ? (
                        <div className="flex h-32 items-center justify-center opacity-50">
                            Загрузка...
                        </div>
                    ) : (
                        <div className="space-y-6">
                            <header className="settings-intro">
                                <h2 id="vera-settings-title">Настройки</h2>
                                <p>{({
                                    appearance: 'Выберите цветовую тему для чата и рабочих панелей.',
                                    memory: 'Просматривайте и редактируйте то, что Вера о вас помнит.',
                                    general: 'Настройте поведение приложения и мини-Веры.',
                                    model: 'Выберите модель и укажите, какие ресурсы она может использовать.',
                                    voice: 'Настройте микрофон, распознавание речи и озвучивание ответов.',
                                    automation: 'Управляйте расписанием и повторяющимися задачами.',
                                } as Record<string, string>)[activeSettingsSection]}</p>
                            </header>
                            <section id="settings-appearance" className={`settings-anchor ${activeSettingsSection === 'appearance' ? 'active' : ''}`}>
                                <h3 className="settings-section-title">Оформление</h3>
                                <div className="theme-list">
                                    {VERA_THEMES.map(theme => (
                                        <button
                                            key={theme.id}
                                            type="button"
                                            onClick={() => onThemeChange(theme.id)}
                                            aria-pressed={currentThemeId === theme.id}
                                            className={`theme-option ${currentThemeId === theme.id ? 'active' : ''}`}
                                        >
                                            <span className="theme-swatches" aria-hidden="true">
                                                {theme.swatches.map(color => <i key={color} style={{ backgroundColor: color }} />)}
                                            </span>
                                            <span className="theme-caption">{theme.name}<small>{theme.description}</small></span>
                                            {currentThemeId === theme.id && <Check size={17} aria-label="Выбрано" />}
                                        </button>
                                    ))}
                                </div>
                            </section>

                            <div className="settings-separator" />

                            <section id="settings-memory" className={`settings-anchor ${activeSettingsSection === 'memory' ? 'active' : ''}`}>
                                <div className="flex flex-wrap items-center justify-between gap-3 mb-4">
                                    <h3 className="settings-section-title mb-0 flex items-center gap-2">
                                        Память
                                    </h3>
                                    <div className="memory-view-switch" role="group" aria-label="Вид памяти">
                                        <button type="button" aria-pressed={memoryView === 'map'} onClick={() => setMemoryView('map')}>Карта</button>
                                        <button type="button" aria-pressed={memoryView === 'list'} onClick={() => setMemoryView('list')}>Список</button>
                                    </div>
                                </div>
                                {activeSettingsSection === 'memory' && memoryView === 'map' && (
                                    <Suspense fallback={<div className="memory-empty">Загрузка карты…</div>}>
                                        {memory ? <MemoryMap memory={memory} /> : <div className="memory-empty">Загрузка памяти…</div>}
                                    </Suspense>
                                )}
                                {activeSettingsSection === 'memory' && memoryView === 'list' && (
                                    <div>
                                        {profileEntries.length > 0 && (
                                            <div className="memory-profile-grid">
                                                {profileEntries.map(([key, value]) => (
                                                    <div key={key} className="memory-profile-item">
                                                        <span>{key}</span>
                                                        <div className="memory-profile-edit-row">
                                                            <input
                                                                type="text"
                                                                value={profileDrafts[key] ?? value}
                                                                onChange={e => handleProfileDraftChange(key, e.target.value)}
                                                                className="memory-profile-input"
                                                            />
                                                            <button
                                                                type="button"
                                                                onClick={() => handleSaveProfileField(key)}
                                                                className="memory-icon-button"
                                                                title="Сохранить поле"
                                                            >
                                                                <Save size={14} />
                                                            </button>
                                                            <button
                                                                type="button"
                                                                onClick={() => handleDeleteProfileField(key)}
                                                                className="memory-icon-button danger"
                                                                title="Удалить поле"
                                                            >
                                                                <Trash2 size={14} />
                                                            </button>
                                                        </div>
                                                    </div>
                                                ))}
                                            </div>
                                        )}
                                        <div className="memory-toolbar">
                                            <div className="memory-search">
                                                <Search size={16} aria-hidden="true" />
                                                <input
                                                    type="text"
                                                    value={memorySearch}
                                                    onChange={e => setMemorySearch(e.target.value)}
                                                    placeholder="Поиск по фактам"
                                                    aria-label="Поиск по фактам"
                                                    className="memory-search-input"
                                                />
                                            </div>
                                            <div className="memory-category-filter">
                                                <SettingsChoiceMenu
                                                    value={memoryCategory}
                                                    onChange={setMemoryCategory}
                                                    ariaLabel="Категория памяти"
                                                    options={[{ value: 'all', label: 'Все категории' },
                                                        ...(memory?.categories || []).map(category => ({ value: category, label: getCategoryLabel(category) }))]}
                                                />
                                            </div>
                                        </div>
                                        <div className="memory-facts-list">
                                            {!memory ? (
                                                <div className="memory-empty">Загрузка памяти...</div>
                                            ) : filteredMemoryFacts.length === 0 ? (
                                                <div className="memory-empty">Факты не найдены</div>
                                            ) : (
                                                filteredMemoryFacts.map(fact => (
                                                    <div key={fact.id} className={`memory-fact ${fact.pinned ? 'pinned' : ''}`}>
                                                        <div className="min-w-0 flex-1">
                                                            <div className="flex flex-wrap items-center gap-2 mb-1">
                                                                <span className="memory-category">{getCategoryLabel(fact.category)}</span>
                                                                {fact.pinned && <span className="memory-pinned">закреплено</span>}
                                                                {fact.source && <span className="memory-meta">источник: {getMemorySourceLabel(fact.source)}</span>}
                                                                {fact.timestamp && <span className="memory-meta">{formatFactDate(fact.timestamp)}</span>}
                                                            </div>
                                                            <div className="text-sm leading-relaxed">{fact.text}</div>
                                                        </div>
                                                        <div className="flex items-center gap-1">
                                                            <button
                                                                type="button"
                                                                onClick={() => handleToggleFactPin(fact)}
                                                                className="memory-icon-button"
                                                                title={fact.pinned ? 'Открепить' : 'Закрепить'}
                                                            >
                                                                <Pin size={14} />
                                                            </button>
                                                            <button
                                                                type="button"
                                                                onClick={() => handleDeleteFact(fact)}
                                                                className="memory-icon-button danger"
                                                                title="Удалить"
                                                            >
                                                                <Trash2 size={14} />
                                                            </button>
                                                        </div>
                                                    </div>
                                                ))
                                            )}
                                        </div>
                                    </div>
                                )}
                            </section>

                            <div className="settings-separator" />
                            {/* General */}
                            <section id="settings-general" className={`settings-anchor ${activeSettingsSection === 'general' ? 'active' : ''}`}>
                                <h3 className="settings-section-title">Общие</h3>
                                <div className="space-y-4">
                                    <SettingsToggle
                                        checked={widgetVisible}
                                        onChange={applyWidgetVisibility}
                                        label="Показывать плавающий виджет"
                                        description="Щелчок открывает чат, правый щелчок запускает пробежку."
                                    />
                                    <SettingsToggle
                                        checked={widgetAutonomy}
                                        disabled={widgetAutonomySaving}
                                        onChange={applyWidgetAutonomy}
                                        label="Самостоятельные занятия мини-Веры"
                                        description="В свободное время Вера бегает, прыгает и иногда дремлет."
                                    />
                                    <div>
                                        <label className="block text-sm opacity-80 mb-1">{'Имя для голосового обращения'}</label>
                                        <input
                                            type="text"
                                            value={config.activation_word || ''}
                                            onChange={e => handleChange('', 'activation_word', e.target.value, 'string')}
                                            className="w-full bg-black/30 border border-white/10 rounded-lg px-3 py-2 text-sm focus:outline-none focus:border-white/30"
                                        />
                                    </div>
                                    <div>
                                        <label className="block text-sm opacity-80 mb-1">{'Ожидание фразы после обращения (сек)'}</label>
                                        <input
                                            type="number"
                                            min={0}
                                            step={0.1}
                                            value={config.silence_timeout ?? 0}
                                            onChange={e => handleChange('', 'silence_timeout', e.target.value, 'float')}
                                            className="w-full bg-black/30 border border-white/10 rounded-lg px-3 py-2 text-sm focus:outline-none focus:border-white/30"
                                        />
                                    </div>
                                </div>
                            </section>

                            <div className="h-px bg-white/5 w-full" />

                            {/* LLM Model */}
                            <section id="settings-model" className={`settings-anchor ${activeSettingsSection === 'model' ? 'active' : ''}`}>
                                <h3 className="settings-section-title">Модель</h3>
                                <div className="space-y-4">
                                    <div>
                                        <label className="block text-sm opacity-80 mb-1">Профиль ресурсов</label>
                                        <SettingsChoiceMenu
                                            ariaLabel="Профиль ресурсов"
                                            value={config.ui?.performance_mode === 'economy' ? 'economy' : 'balanced'}
                                            options={[
                                                { value: 'balanced', label: 'Сбалансированный' },
                                                { value: 'economy', label: 'Экономный' },
                                            ]}
                                            onChange={value => handleChange('ui', 'performance_mode', value, 'string')}
                                        />
                                        <p className="text-xs opacity-65 mt-1">В экономном режиме модель, озвучивание и поиск файлов используют меньше потоков. Нужен перезапуск.</p>
                                    </div>
                                    <div>
                                        <label className="block text-sm opacity-80 mb-1">Размер контекста</label>
                                        <input
                                            type="number"
                                            value={config.model?.ctx_size ?? 0}
                                            onChange={e => handleChange('model', 'ctx_size', e.target.value, 'number')}
                                            className="w-full bg-black/30 border border-white/10 rounded-lg px-3 py-2 text-sm focus:outline-none focus:border-white/30"
                                        />
                                    </div>
                                    <details className="settings-group">
                                        <summary>Изображения и OCR</summary>
                                        <p className="text-xs opacity-75" aria-live="polite">
                                            {!imageCapability ? 'Проверяю возможности текущей модели…'
                                                : imageCapability.vision === true ? 'Сейчас доступен визуальный анализ изображений.'
                                                : imageCapability.vision === false ? 'Сейчас доступно чтение надписей через OCR, без визуального анализа.'
                                                : 'Сервер не сообщил поддержку vision. Выберите тип модели вручную, если он вам известен.'}
                                        </p>
                                        {imageCapability?.warning && <p className="text-xs opacity-75">{imageCapability.warning}</p>}
                                        <SettingsChoiceMenu
                                            value={config.model?.vision_support || 'auto'}
                                            options={VISION_SUPPORT_OPTIONS}
                                            ariaLabel="Поддержка изображений моделью"
                                            onChange={value => handleChange('model', 'vision_support', value, 'string')}
                                        />
                                        <SettingsChoiceMenu
                                            value={config.attachments?.image_mode || 'auto'}
                                            options={IMAGE_MODE_OPTIONS}
                                            ariaLabel="Обработка изображений по умолчанию"
                                            onChange={value => handleChange('attachments', 'image_mode', value, 'string')}
                                        />
                                        <p className="text-xs opacity-70">OCR читает текст. Для анализа объектов нужна мультимодальная модель, а локально ещё и проектор. В режиме «Авто» серверу с неизвестными возможностями передаётся только текст OCR.</p>
                                        {!config.model?.use_external_server && <>
                                            <label className="block text-sm opacity-80">Путь к проектору (mmproj)
                                                <input type="text" value={config.model?.vision_projector_path || ('')}
                                                    onChange={e => handleChange('model', 'vision_projector_path', e.target.value, 'string')}
                                                    className="settings-text-input" placeholder="auto или полный путь к совместимому .gguf" />
                                            </label>
                                            <SettingsChoiceMenu value={config.model?.vision_projector_offload || 'cpu'}
                                                options={[
                                                    { value: 'cpu', label: 'Projector на CPU', description: 'Сохранять видеопамять для основной модели' },
                                                    { value: 'gpu', label: 'Projector на GPU', description: 'Если хватает VRAM вместе с моделью и контекстом' },
                                                ]}
                                                ariaLabel="Устройство визуального кодирования"
                                                onChange={value => handleChange('model', 'vision_projector_offload', value, 'string')} />
                                            <div className="grid grid-cols-2 gap-3">
                                                {([['threads', 'Потоки генерации'], ['threads_batch', 'Потоки обработки контекста']] as const).map(([key, label]) => (
                                                    <label key={key} className="text-xs">{label}
                                                        <input type="number" min="0" step="1" value={config.model?.[key] || 0}
                                                            onChange={e => handleChange('model', key, e.target.value, 'number')}
                                                            className="settings-text-input" />
                                                    </label>
                                                ))}
                                            </div>
                                            <p className="text-xs opacity-65">0 — по профилю ресурсов. Изменения проектора и потоков применяются после перезапуска. Выбор «Текстовая модель» исключает загрузку проектора.</p>
                                        </>}
                                    </details>
                                    {!config.model?.use_external_server && <details className="settings-group">
                                        <summary>Устройство и KV-кэш</summary>
                                        <label className="block text-sm opacity-80 mb-1">Версия llama.cpp</label>
                                        <div className="text-sm font-medium text-[color:var(--vera-text)]">
                                            {pendingLlama ? `Сейчас ${llamaCppVersionLabel} · после перезапуска ${pendingLlama}` : llamaCppVersionLabel}
                                        </div>
                                        {<div className="space-y-2 mt-3">
                                            <div className="flex items-center justify-between gap-2 text-sm">
                                                <span>Движок модели</span>
                                                {accelerator?.active && <span className="text-xs opacity-70">Сейчас · {accelerator.active}</span>}
                                            </div>
                                            <SettingsChoiceMenu ariaLabel="Движок модели" value={manual ? 'custom' : device}
                                                options={[
                                                    { value: 'auto', label: 'Авто', description: 'Vulkan, при недоступности — процессор' },
                                                    { value: 'vulkan', label: 'Vulkan', description: 'AMD, Intel и NVIDIA' },
                                                    { value: 'cuda', label: 'CUDA', description: 'Только NVIDIA · отдельная установка' },
                                                    { value: 'none', label: 'CPU', description: 'Только процессор' },
                                                    { value: 'custom', label: 'Вручную', description: 'Выбрать конкретный адаптер' },
                                                ]}
                                                onChange={value => {
                                                    setCustomDevice(value === 'custom');
                                                    if (value !== 'custom') handleChange('model', 'device', value, 'string');
                                                }} />
                                            {!manual && device === 'cuda' && <>
                                                <p className="text-xs opacity-75" role="status">{cudaMessage || (!accelerator
                                                    ? (probeFailed ? 'Не удалось проверить драйвер NVIDIA.' : 'Проверяю драйвер NVIDIA…') : !accelerator.driver
                                                    ? 'Драйвер NVIDIA не найден. Выберите Vulkan или CPU.'
                                                    : 'Драйвер поддерживает CUDA ' + accelerator.driver + (accelerator.installed ? ' · установлена' : ' · требуется загрузка'))}</p>
                                                {accelerator?.driver && <button type="button" className="settings-footer-button secondary"
                                                    disabled={cudaBusy} onClick={() => void cudaAction()}>
                                                    {cudaBusy ? 'Подождите…' : cudaPackage
                                                        ? 'Скачать CUDA · ' + Math.ceil(cudaPackage.bytes / 1048576) + ' МиБ'
                                                        : accelerator.installed ? 'Проверить обновления CUDA' : 'Проверить размер загрузки'}
                                                </button>}
                                            </>}
                                        </div>}
                                        {(manual) && <>
                                        <label className="mt-3 block text-sm opacity-80">Устройство для модели
                                            <input type="text" value={config.model?.device ?? 'auto'}
                                                onChange={e => handleChange('model', 'device', e.target.value, 'string')}
                                                className="settings-text-input" placeholder="auto, none, Vulkan1" />
                                        </label>
                                        <p className="text-xs opacity-65">auto — автовыбор, none — только CPU. Имя GPU берётся из списка llama-server --list-devices.</p>
                                        </>}
                                        <SettingsChoiceMenu value={config.model?.kv_cache || 'f16'}
                                            options={[
                                                { value: 'f16', label: 'KV-кэш F16', description: 'Стандартный вариант' },
                                                { value: 'q8_0', label: 'KV-кэш Q8', description: 'Экономит память на совместимом устройстве' },
                                            ]}
                                            ariaLabel="Точность KV-кэша модели"
                                            onChange={value => handleChange('model', 'kv_cache', value, 'string')} />
                                        <p className="text-xs opacity-65">Устройство и KV-кэш применяются после перезапуска.</p>
                                    </details>}
                                    <details className="settings-group">
                                        <summary>Параметры генерации</summary>
                                        <div className="grid grid-cols-2 gap-4">
                                            <div>
                                                <label className="block text-sm opacity-80 mb-1">Температура</label>
                                                <input
                                                    type="number" step="0.1"
                                                    value={config.model?.temperature ?? 0}
                                                    onChange={e => handleChange('model', 'temperature', e.target.value, 'float')}
                                                    className="w-full bg-black/30 border border-white/10 rounded-lg px-3 py-2 text-sm focus:outline-none focus:border-white/30"
                                                />
                                            </div>
                                            <div>
                                                <label className="block text-sm opacity-80 mb-1">Разнообразие (Top-p)</label>
                                                <input
                                                    type="number" step="0.05"
                                                    value={config.model?.top_p ?? 0}
                                                    onChange={e => handleChange('model', 'top_p', e.target.value, 'float')}
                                                    className="w-full bg-black/30 border border-white/10 rounded-lg px-3 py-2 text-sm focus:outline-none focus:border-white/30"
                                                />
                                            </div>
                                        </div>

                                    </details>
                                    <div className="space-y-4">
                                        <SettingsToggle
                                            checked={config.model?.use_external_server}
                                            onChange={checked => handleChange('model', 'use_external_server', checked, 'boolean')}
                                            label="Внешний LLM-сервер"
                                            description="Ollama, LM Studio или другой OpenAI-совместимый API"
                                        />
                                        {config.model?.use_external_server && (
                                            <div className="space-y-3">
                                                <div>
                                                <label className="block text-sm opacity-80 mb-1">API Base URL</label>
                                                <input
                                                    type="text"
                                                    value={config.model?.external_api_url || ''}
                                                    onChange={e => handleChange('model', 'external_api_url', e.target.value, 'string')}
                                                    placeholder="http://127.0.0.1:11434/v1"
                                                    className="w-full bg-black/30 border border-white/10 rounded-lg px-3 py-2 text-sm focus:outline-none focus:border-white/30"
                                                />
                                                <p className="text-xs opacity-70 mt-1">
                                                    Например: http://localhost:11434/v1 (Ollama) или http://localhost:1234/v1 (LM Studio)
                                                </p>
                                                </div>
                                                <div>
                                                    <label htmlFor="external-model-id" className="block text-sm opacity-80 mb-1">ID модели на сервере</label>
                                                    <input
                                                        id="external-model-id"
                                                        type="text"
                                                        value={config.model?.external_model || ''}
                                                        onChange={e => handleChange('model', 'external_model', e.target.value, 'string')}
                                                        placeholder="Автоматически по списку сервера"
                                                        className="w-full bg-black/30 border border-white/10 rounded-lg px-3 py-2 text-sm focus:outline-none focus:border-white/30"
                                                    />
                                                    <p className="text-xs opacity-70 mt-1">
                                                        Оставьте поле пустым для выбора первой доступной модели. Для конкретной модели скопируйте её ID из списка сервера.
                                                    </p>
                                                </div>
                                            </div>
                                        )}
                                    </div>
                                </div>
                                <details id="settings-prompt" className="model-system-prompt settings-group">
                                    <summary>Системный промпт</summary>
                                    {promptLoading ? <p role="status">Загружаю инструкции…</p> : promptError ? (
                                        <div className="prompt-load-error" role="alert">
                                            <p>{promptError}</p>
                                            <button type="button" className="settings-footer-button secondary" onClick={() => void loadPromptSettings()}>Повторить загрузку</button>
                                        </div>
                                    ) : promptSettings && (<>
                                        <div className="prompt-editor-shell">
                                            <div className="prompt-editor-toolbar">
                                                <label htmlFor="system-prompt-editor"><FileText size={15} aria-hidden="true" />Инструкции для модели</label>
                                                <span className={`prompt-mode-badge ${promptCustom ? 'custom' : ''}`}>{promptCustom ? 'Свой промпт' : 'По умолчанию'}</span>
                                            </div>
                                            <textarea
                                                id="system-prompt-editor"
                                                className="prompt-editor"
                                                value={promptDraft}
                                                disabled={loading}
                                                maxLength={promptSettings.max_chars}
                                                spellCheck={false}
                                                aria-describedby="system-prompt-count"
                                                aria-invalid={!promptDraft.trim()}
                                                placeholder="Опишите, какой должна быть Vera и как ей отвечать…"
                                                onChange={event => {
                                                    setPromptDraft(event.target.value);
                                                    setPromptCustom(true);
                                                    setMessage('');
                                                }}
                                            />
                                            <div className="prompt-editor-status">
                                                <span>{promptDirty ? 'Есть несохранённые изменения' : 'Применяется к новым запросам'}</span>
                                                <span id="system-prompt-count">{promptDraft.length.toLocaleString('ru-RU')} / {promptSettings.max_chars.toLocaleString('ru-RU')}</span>
                                            </div>
                                        </div>
                                        {!promptDraft.trim() && <p className="prompt-validation" role="alert">Введите инструкции или восстановите промпт по умолчанию.</p>}
                                        <div className="prompt-editor-actions">
                                            <button
                                                type="button"
                                                className="settings-footer-button secondary"
                                                disabled={loading || (!promptCustom && promptDraft === promptSettings.default_content)}
                                                onClick={() => {
                                                    setPromptDraft(promptSettings.default_content);
                                                    setPromptCustom(false);
                                                    setMessage('Промпт по умолчанию подготовлен. Нажмите «Сохранить», чтобы применить.');
                                                }}
                                            ><RefreshCw size={14} aria-hidden="true" />Вернуть по умолчанию</button>
                                            {promptDirty && <button
                                                type="button"
                                                className="prompt-undo-button"
                                                disabled={loading}
                                                onClick={() => {
                                                    setPromptDraft(promptSettings.content);
                                                    setPromptCustom(promptSettings.is_custom);
                                                    setMessage('');
                                                }}
                                            >Отменить изменения</button>}
                                        </div>
                                    </>)}
                                </details>
                            </section>

                            <section id="settings-voice" className={`settings-anchor ${activeSettingsSection === 'voice' ? 'active' : ''}`}>
                                <h3 className="settings-section-title">Голос и аудио</h3>
                                <div className="space-y-4">
                                    <SettingsToggle
                                        checked={config.audio?.voice_enabled !== false}
                                        onChange={checked => handleChange('audio', 'voice_enabled', checked, 'boolean')}
                                        label="Голосовой режим"
                                        description={'Включает приём голосовых запросов и позволяет озвучивать ответы.'}
                                    />
                                    {<SettingsToggle
                                        checked={config.audio?.wake_enabled === true}
                                        onChange={checked => handleChange('audio', 'wake_enabled', checked, 'boolean')}
                                        label="Фоновая активация по имени"
                                        description="Скажите «Вера» или «Вера, стоп», чтобы прервать ответ. После обращения по имени Вера ждёт следующую фразу."
                                    />}
                                    <div className="grid grid-cols-2 gap-4">
                                        <div>
                                            <label className="block text-sm opacity-80 mb-1">Микрофон</label>
                                            <AudioDeviceMenu
                                                devices={audioDevices?.inputs || []}
                                                value={config.audio?.input_device}
                                                systemLabel="Системный микрофон"
                                                disabled={applyingAudio !== null}
                                                onChange={selector => void applyAudioDevice('input', selector)}
                                            />
                                        </div>
                                        <div>
                                            <label className="block text-sm opacity-80 mb-1">Устройство вывода</label>
                                            <AudioDeviceMenu
                                                devices={audioDevices?.outputs || []}
                                                value={config.audio?.output_device}
                                                systemLabel="Системный выход"
                                                disabled={applyingAudio !== null}
                                                onChange={selector => void applyAudioDevice('output', selector)}
                                            />
                                        </div>
                                    </div>
                                    {audioDevices?.error && (
                                        <p className="text-xs text-red-300">Не удалось получить список устройств: {audioDevices.error}</p>
                                    )}
                                    {(audioDevices?.active?.input?.fallback_reason || audioDevices?.active?.output?.fallback_reason) && (
                                        <div className="rounded-lg border border-amber-300/20 bg-amber-300/5 px-3 py-2 text-xs text-amber-100/80 space-y-1">
                                            {audioDevices.active.input?.fallback_reason && <p>{audioDevices.active.input.fallback_reason}</p>}
                                            {audioDevices.active.output?.fallback_reason && <p>{audioDevices.active.output.fallback_reason}</p>}
                                        </div>
                                    )}
                                    <div className="flex flex-wrap items-center gap-2">
                                        <button
                                            type="button"
                                            onClick={() => runAudioTest('input')}
                                            disabled={testingAudio !== null || applyingAudio !== null}
                                            className="settings-add-button disabled:opacity-40"
                                        >
                                            <Mic size={13} />
                                            {testingAudio === 'input' ? 'Слушаю 2 секунды…' : 'Проверить микрофон'}
                                        </button>
                                        <button
                                            type="button"
                                            onClick={() => runAudioTest('output')}
                                            disabled={testingAudio !== null || applyingAudio !== null}
                                            className="settings-add-button disabled:opacity-40"
                                        >
                                            <Volume2 size={13} />
                                            {testingAudio === 'output' ? 'Запускаю…' : 'Проверить звук'}
                                        </button>
                                        {audioTest && (
                                            <span className={`text-xs ${audioTest.text.startsWith('Ошибка:') ? 'text-red-300' : 'opacity-60'}`}>
                                                {audioTest.text}
                                            </span>
                                        )}
                                    </div>
                                    <p className="device-save-note">
                                        {'Выбор сохранится сразу и вступит в силу при следующем включении устройства.'}
                                    </p>
                                    <div>
                                        <label className="block text-sm opacity-80 mb-1">Когда озвучивать ответы</label>
                                        <SettingsChoiceMenu
                                            value={config.tts?.speak_responses || 'voice_only'}
                                            ariaLabel="Когда озвучивать ответы"
                                            options={[
                                                { value: 'voice_only', label: 'Только на голосовые запросы', description: 'Озвучивать ответы после голосового обращения' },
                                                { value: 'all', label: 'На голосовые и текстовые запросы', description: 'Озвучивать каждый ответ агента' },
                                                { value: 'off', label: 'Не озвучивать ответы', description: 'Ответы остаются только в чате' },
                                            ]}
                                            onChange={value => handleChange('tts', 'speak_responses', value, 'string')}
                                        />
                                    </div>
                                    <div className="tts-volume-card">
                                        <div className="tts-volume-header">
                                            <div>
                                                <strong>Громкость голоса</strong>
                                            </div>
                                            <div className="tts-volume-value">
                                                <input
                                                    type="number"
                                                    min="0"
                                                    max="100"
                                                    step="1"
                                                    value={ttsVolumePercent}
                                                    onChange={e => handleTtsVolumePercent(Number(e.target.value))}
                                                    aria-label="Громкость голоса в процентах"
                                                />
                                                <span>%</span>
                                            </div>
                                        </div>
                                        <div className="tts-volume-slider-row">
                                            <Volume2 size={18} />
                                            <input
                                                type="range"
                                                min="0"
                                                max="100"
                                                step="1"
                                                value={ttsVolumePercent}
                                                onChange={e => handleTtsVolumePercent(Number(e.target.value))}
                                                className="tts-volume-slider"
                                                style={{ '--tts-volume': `${ttsVolumePercent}%` } as React.CSSProperties}
                                            />
                                        </div>
                                        <div className="tts-volume-presets">
                                            {[
                                                { label: 'Тихо', value: 25 },
                                                { label: 'Обычно', value: 50 },
                                                { label: 'Громко', value: 70 },
                                            ].map(preset => (
                                                <button
                                                    key={preset.value}
                                                    type="button"
                                                    onClick={() => handleTtsVolumePercent(preset.value)}
                                                    className={Math.abs(ttsVolumePercent - preset.value) <= 2 ? 'active' : ''}
                                                >
                                                    {preset.label}
                                                </button>
                                            ))}
                                        </div>

                                    </div>
                                    <div className="grid grid-cols-2 gap-4">
                                        <div>
                                            <label className="block text-sm opacity-80 mb-1">Скорость речи</label>
                                            <input
                                                type="number" min={0.7} max="2" step="0.05"
                                                value={config.tts?.speed ?? 1.15}
                                                onChange={e => handleChange('tts', 'speed', e.target.value, 'float')}
                                                className="w-full bg-black/30 border border-white/10 rounded-lg px-3 py-2 text-sm focus:outline-none focus:border-white/30"
                                            />
                                        </div>
                                        <div>
                                            <label className="block text-sm opacity-80 mb-1">Голос</label>
                                            <SettingsChoiceMenu
                                                value={['Lily', 'F1', 'F2', 'F3', 'F4', 'F5'].includes(config.tts?.voice_name) ? config.tts.voice_name : 'Lily'}
                                                ariaLabel="Голос"
                                                options={[
                                                    { value: 'Lily', label: 'Вера', description: 'Рекомендуется' },
                                                    { value: 'F1', label: 'Алиса', description: 'Женский голос' },
                                                    { value: 'F2', label: 'Мира', description: 'Женский голос' },
                                                    { value: 'F3', label: 'София', description: 'Женский голос' },
                                                    { value: 'F4', label: 'Ника', description: 'Женский голос' },
                                                    { value: 'F5', label: 'Ева', description: 'Женский голос' },
                                                ]}
                                                onChange={value => handleChange('tts', 'voice_name', value, 'string')}
                                            />
                                        </div>
                                        <div>
                                            <label className="block text-sm opacity-80 mb-1">Качество синтеза</label>
                                            <input
                                                type="number" min="1" max="10"
                                                value={config.tts?.total_steps ?? 5}
                                                onChange={e => handleChange('tts', 'total_steps', e.target.value, 'number')}
                                                className="w-full bg-black/30 border border-white/10 rounded-lg px-3 py-2 text-sm focus:outline-none focus:border-white/30"
                                            />
                                        </div>
                                    </div>
                                </div>
                            </section>

                            <div className="h-px bg-white/5 w-full" />

                            {/* Periodic Tasks */}
                            <section id="settings-automation" className={`settings-anchor ${activeSettingsSection === 'automation' ? 'active' : ''}`}>
                                <div className="flex items-center justify-between mb-4">
                                    <h3 className="settings-section-title mb-0">Периодические задачи</h3>
                                    <button
                                        onClick={handleAddTask}
                                        className="settings-add-button"
                                    >
                                        <Plus size={13} />
                                        Добавить задачу
                                    </button>
                                </div>
                                <div className="space-y-4">
                                    {tasks.map((task, idx) => (
                                        <div key={idx} className={`settings-task-card ${task.enabled ? 'active' : ''}`}>
                                            <div className="flex items-center justify-between gap-2">
                                                <input
                                                    type="text"
                                                    value={task.task_text}
                                                    onChange={e => handleTaskChange(idx, 'task_text', e.target.value)}
                                                    className="flex-1 bg-black/30 border border-white/10 rounded-lg px-3 py-2 text-sm focus:outline-none focus:border-white/30"
                                                    placeholder="Текст задачи (например, выпей воду)"
                                                />
                                                <div className="flex items-center gap-2">
                                                    <button
                                                        type="button"
                                                        role="switch"
                                                        aria-checked={task.enabled}
                                                        onClick={() => handleTaskChange(idx, 'enabled', !task.enabled)}
                                                        className={`settings-switch compact ${task.enabled ? 'active' : ''}`}
                                                        title={task.enabled ? 'Отключить задачу' : 'Включить задачу'}
                                                    >
                                                        <span className="settings-switch-thumb" />
                                                    </button>
                                                    <button
                                                        onClick={() => handleRemoveTask(idx)}
                                                        className="p-1.5 opacity-50 hover:opacity-100 hover:bg-red-500/20 text-red-400 rounded-lg transition-all"
                                                        title="Удалить задачу"
                                                    >
                                                        <X size={16} />
                                                    </button>
                                                </div>
                                            </div>
                                            <div className="settings-task-schedule-row">
                                                <div className="settings-select-shell compact">
                                                    <select
                                                        value={task.recurring}
                                                        onChange={e => handleTaskChange(idx, 'recurring', e.target.value)}
                                                        className="settings-select-control"
                                                    >
                                                        <option value="once">Один раз</option>
                                                        <option value="daily">Ежедневно</option>
                                                        <option value="weekdays">По будням</option>
                                                        <option value="weekends">По выходным</option>
                                                        <option value="interval">С интервалом</option>
                                                    </select>
                                                </div>

                                                {task.recurring !== 'interval' && (
                                                    <input
                                                        type="time"
                                                        value={task.time ? task.time.split(':').map((p: string) => p.padStart(2, '0')).join(':') : ''}
                                                        onChange={e => handleTaskChange(idx, 'time', e.target.value)}
                                                        className="bg-black/30 border border-white/10 rounded-lg px-2 py-1.5 text-sm focus:outline-none focus:border-white/30"
                                                    />
                                                )}

                                                {task.recurring === 'once' && (
                                                    <input
                                                        type="date"
                                                        value={task.target_date || ''}
                                                        onChange={e => handleTaskChange(idx, 'target_date', e.target.value)}
                                                        className="bg-black/30 border border-white/10 rounded-lg px-2 py-1.5 text-sm focus:outline-none focus:border-white/30"
                                                    />
                                                )}

                                                {task.recurring === 'interval' && (
                                                    <div className="settings-interval-input">
                                                        <input
                                                            type="number"
                                                            min="1"
                                                            value={task.interval_minutes}
                                                            onChange={e => handleTaskChange(idx, 'interval_minutes', parseInt(e.target.value) || 0)}
                                                            className="settings-interval-number"
                                                        />
                                                        <span>минут</span>
                                                    </div>
                                                )}
                                            </div>
                                        </div>
                                    ))}
                                    {tasks.length === 0 && (
                                        <div className="text-sm opacity-50 px-2 py-4 border border-dashed border-white/10 rounded-lg text-center">
                                            Нет активных задач
                                        </div>
                                    )}
                                </div>
                            </section>

                        </div>
                    )}
                    </div>
                </div>

                {/* Footer */}
                <div className="settings-footer no-drag-region">
                    <div className={`settings-message ${/^(?:ошибка|не удалось|заполните)/i.test(message) ? 'error' : ''}`} role={/^(?:ошибка|не удалось|заполните)/i.test(message) ? 'alert' : 'status'}>
                        {message}
                    </div>
                    <div className="flex gap-2">
                        <button onClick={closeSettings} disabled={loading} className="settings-footer-button secondary">
                            Закрыть
                        </button>
                        <button
                            onClick={handleSave}
                            disabled={loading || cudaBusy || missingCuda || !configLoaded || (!configDirty && !tasksDirty && !promptDirty) || (promptDirty && !promptDraft.trim())}
                            className="settings-footer-button primary"
                        >
                            {loading ? 'Сохранение...' : 'Сохранить'}
                        </button>
                    </div>
                </div>
            </motion.div>
        </div>
    );
}

export default function App() {
    const { currentThemeId, setCurrentThemeId, isLightMode } = useVeraTheme();
    return <ChatView currentThemeId={currentThemeId} onThemeChange={setCurrentThemeId} isLightMode={isLightMode} />;
}

interface Message {
    role: string;
    text: string;
    storedId?: number;
    streamKey?: string;
    thoughts?: string;
    processingDurationMs?: number;
    file?: string;
    fileSize?: number;
    imagePreview?: string;
    imageAttachment?: AttachmentRef;
    streaming?: boolean;
    tokensPerSecond?: number;
}

function readAssistantMetadata(metadata: unknown): Pick<Message, 'thoughts' | 'processingDurationMs' | 'tokensPerSecond'> {
    if (!metadata || typeof metadata !== 'object') return {};
    const { thoughts, processing_duration_ms: duration, tokens_per_second: rate } = metadata as Record<string, unknown>;
    return {
        thoughts: typeof thoughts === 'string' && thoughts.trim() ? thoughts : undefined,
        processingDurationMs: typeof duration === 'number' && Number.isFinite(duration) && duration >= 0 ? duration : undefined,
        tokensPerSecond: typeof rate === 'number' && Number.isFinite(rate) && rate > 0 ? rate : undefined,
    };
}

function storedMessageToUi(item: StoredMessage): Message {
    return {
        storedId: item.id,
        role: item.role,
        text: item.metadata?.has_user_text === false ? '' : item.content,
        ...(item.role === 'assistant' ? readAssistantMetadata(item.metadata) : {}),
        file: typeof item.metadata?.file_name === 'string' ? item.metadata.file_name : undefined,
        fileSize: typeof item.metadata?.file_size === 'number' ? item.metadata.file_size : undefined,
        imagePreview: typeof item.metadata?.image_preview_data_url === 'string'
            ? item.metadata.image_preview_data_url
            : undefined,
        imageAttachment: readAttachmentRef(item.session_id, item.metadata),
    };
}

function readAttachmentRef(sessionId: string | null, metadata?: Record<string, unknown>): AttachmentRef | undefined {
    if (sessionId && (metadata?.attachment_kind === 'image' || metadata?.is_image === true)
        && typeof metadata.attachment_id === 'string') {
        return { sessionId, attachmentId: metadata.attachment_id };
    }
}

function mergeAssistantMessage(messages: Message[], message: Message): Message[] {
    if (message.storedId != null && messages.some(item => item.storedId === message.storedId)) {
        return messages.filter(item => !(item.streaming && item.streamKey === message.streamKey));
    }
    const index = messages.findIndex(item => item.streaming && item.streamKey === message.streamKey);
    if (index < 0) return [...messages, message];
    const next = [...messages];
    next[index] = message;
    return next;
}

interface LogEntry {
    id: number;
    time: string;
    level: 'info' | 'success' | 'error';
    text: string;
    detail?: string;
}

interface RuntimeInfo {
    version: string;
    model_name: string;
    model_path?: string;
    llama_cpp?: {
        build?: number | null;
        raw?: string;
        path?: string;
        error?: string;
    };
}

type AgentComponentName = 'llm' | 'tts' | 'stt' | 'audio';

interface AgentComponentState {
    status: 'starting' | 'ready' | 'degraded' | 'error' | 'disabled';
    error?: string | null;
}

interface AgentRuntimeState {
    ready: boolean;
    mode: 'starting' | 'full' | 'text_only';
    components: Record<AgentComponentName, AgentComponentState>;
    voiceActive?: boolean;
    voiceBackground?: boolean;
    voiceWaitingForName?: boolean;
}

const AGENT_COMPONENT_LABELS: Record<AgentComponentName, string> = {
    llm: 'LLM',
    tts: 'синтез речи (Supertonic)',
    stt: 'распознавание речи (STT)',
    audio: 'аудиовход',
};

function formatAgentRuntimeTitle(runtime: AgentRuntimeState | null): string {
    if (!runtime) return 'Состояние компонентов ещё не получено';
    return (Object.keys(runtime.components) as AgentComponentName[])
        .map(name => {
            const component = runtime.components[name];
            const error = component.error ? ` — ${component.error}` : '';
            return `${AGENT_COMPONENT_LABELS[name]}: ${component.status}${error}`;
        })
        .join('\n');
}

interface LlamaUpdateInfo {
    status: string;
    update_available: boolean;
    current?: {
        build?: number | null;
        raw?: string;
    };
    latest?: {
        tag?: string;
        build?: number | null;
        bytes?: number;
    } | null;
    latest_release?: {
        tag: string;
        build: number;
    };
    reason?: 'up_to_date' | 'no_compatible_update';
    installed?: boolean;
    error?: string;
}

function noLlamaUpdateMessage(data: LlamaUpdateInfo, name = 'llama.cpp'): string {
    const build = data.current?.build != null ? `b${data.current.build}` : data.latest?.tag;
    const version = build ? ` ${build}` : '';
    if (data.reason === 'no_compatible_update') {
        const upstream = data.latest_release?.tag ? ` Последний релиз GitHub — ${data.latest_release.tag}.` : '';
        return `Установлена версия ${name}${version}. Более новой совместимой сборки пока нет.${upstream}`;
    }
    return `Установлена актуальная версия ${name}${version}.`;
}

function SourceChips({ sources }: { sources: string[] }) {
    if (!sources.length) return null;
    const hosts = sources.map(getDomain);
    const counts = new Map<string, number>();
    return (
        <div className="source-chip-wrap" role="group" aria-label="Источники">
            <Globe2 size={14} aria-hidden="true" />
            {sources.map((url, i) => {
                const host = hosts[i];
                const index = (counts.get(host) ?? 0) + 1;
                counts.set(host, index);
                const weather = host === 'api.open-meteo.com';
                const label = weather ? 'Open-Meteo' : host;
                return (
                    <button key={url} type="button" title={url}
                        className={weather ? 'source-chip weather-source' : 'source-chip'}
                        aria-label={`Открыть источник ${label}, ${url}`}
                        onClick={() => void ipcRenderer?.openExternal(url)}>
                        <span dir="auto">{label}{index > 1 ? ' · ' + index : ''}</span>
                        <ExternalLink size={11} aria-hidden="true" />
                    </button>
                );
            })}
        </div>
    );
}

type MessageProps = {
    msg: Message;
    isLightMode: boolean;
    onImageOpen: (src: string, alt?: string, attachment?: AttachmentRef) => void;
    onImageContextMenu: (event: React.MouseEvent, src: string) => void;
};

const MessageBubble = memo(function MessageBubble({
    msg,
    isLightMode,
    onImageOpen,
    onImageContextMenu,
}: MessageProps) {
    const parsedMessage = useMemo(
        () => (msg.role === 'assistant' ? parseMessage(msg.text) : null),
        [msg.role, msg.text],
    );
    const [preview, setPreview] = useState<(AttachmentRef & { src: string }) | null>(null);
    const pictureRow = useRef<HTMLDivElement>(null);
    const sessionId = msg.imageAttachment?.sessionId;
    const attachmentId = msg.imageAttachment?.attachmentId;
    useEffect(() => {
        if (msg.imagePreview || !sessionId || !attachmentId || !pictureRow.current) return;
        const row = pictureRow.current;
        let current = true;
        const observer = new IntersectionObserver(entries => {
            if (!entries.some(entry => entry.isIntersecting)) return;
            observer.disconnect();
            void attachmentImage({ sessionId, attachmentId }).then(source => {
                if (current) setPreview({ sessionId, attachmentId, src: source });
            }).catch(() => undefined);
        });
        observer.observe(row);
        return () => {
            current = false;
            observer.disconnect();
        };
    }, [attachmentId, msg.imagePreview, sessionId]);
    const imagePreview = msg.imagePreview || (preview && preview.sessionId === sessionId
        && preview.attachmentId === attachmentId ? preview.src : '');

    if (msg.role === 'user') {
        return (
            <div className="user-message-stack" ref={pictureRow}>
                {imagePreview && (
                    <button
                        type="button"
                        className="user-message-image-button"
                        onClick={() => onImageOpen(imagePreview, msg.file || 'Прикреплённое изображение', msg.imageAttachment)}
                        onContextMenu={event => onImageContextMenu(event, imagePreview)}
                        title="Открыть изображение"
                    >
                        <img
                            src={imagePreview}
                            alt={msg.file || 'Прикреплённое изображение'}
                            className="user-message-image"
                        />
                    </button>
                )}
                {msg.file && !imagePreview && (
                    <div className="user-message-file">
                        <div className="user-message-file-icon">
                            <FileText size={18} />
                        </div>
                        <div className="attachment-body">
                            <div className="attachment-name" title={msg.file}>{msg.file}</div>
                            <div className="attachment-meta-line">
                                <span className="attachment-badge">{getFileExtension(msg.file)}</span>
                                {msg.fileSize ? <span>{formatFileSize(msg.fileSize)}</span> : null}
                            </div>
                        </div>
                    </div>
                )}
                {msg.text && (
                    <div className={`user-message-text ${isLightMode ? 'light' : ''}`}>
                        {msg.text}
                    </div>
                )}
            </div>
        );
    }

    return (
        <div
            className={`message-bubble role-${msg.role} relative select-text cursor-text`}
        >
            {msg.role === 'system' ? (
                <>
                    {msg.text && <div>{msg.text}</div>}
                </>
            ) : (() => {
                const { cleanText, sources, docPath } = parsedMessage as ParsedMessage;
                return (
                    <>
                        {msg.thoughts && <ThinkingBlock
                            thoughts={msg.thoughts}
                            streaming={msg.streaming && !msg.text}
                            durationMs={msg.processingDurationMs}
                        />}
                        <AssistantMessageText text={cleanText} isLightMode={isLightMode} />
                        <SourceChips sources={sources} />
                        {docPath && (
                            <div className={`flex flex-wrap gap-1.5 mt-2 pt-2 border-t ${isLightMode ? 'border-gray-200' : 'border-white/5'}`}>
                                <button
                                    onClick={async () => {
                                        try {
                                            if (!ipcRenderer) throw new Error('Команда доступна в настольной Vera');
                                            await ipcRenderer.invoke('workspace-reveal-item', docPath);
                                        } catch (error) {
                                            window.alert(
                                                `Не удалось открыть папку: ${
                                                    error instanceof Error ? error.message : String(error)
                                                }`,
                                            );
                                        }
                                    }}
                                    className="message-file-action"
                                    title={docPath}
                                >
                                    <FolderOpen size={12} />
                                    Открыть папку с файлом
                                </button>
                            </div>
                        )}
                        {msg.tokensPerSecond && msg.tokensPerSecond > 0 && (
                            <div className="assistant-speed-meter" title="Скорость генерации по данным модели">
                                {msg.tokensPerSecond.toFixed(1)} ток/с
                            </div>
                        )}
                    </>
                );
            })()}
        </div>
    );
});

const MessageRow = memo(function MessageRow({
    msg,
    isLightMode,
    onImageOpen,
    onImageContextMenu,
}: MessageProps) {
    const rowClassName = `vera-workspace-message-row flex ${msg.role === 'user' ? 'justify-end' : 'justify-start'}`;
    return (
        <div className={rowClassName} data-streaming={msg.streaming || undefined}>
            <MessageBubble
                msg={msg}
                isLightMode={isLightMode}
                onImageOpen={onImageOpen}
                onImageContextMenu={onImageContextMenu}
            />
        </div>
    );
});

async function copyImageToClipboard(src: string): Promise<void> {
    if (ipcRenderer && src.startsWith('data:image/')) {
        await ipcRenderer.invoke('clipboard-write-image', src);
        return;
    }
    try {
        const response = await fetch(src);
        const blob = await response.blob();
        const ClipboardItemCtor = (window as any).ClipboardItem;
        if (!navigator.clipboard || !ClipboardItemCtor) {
            throw new Error('Image clipboard API is unavailable');
        }
        await navigator.clipboard.write([
            new ClipboardItemCtor({ [blob.type || 'image/png']: blob }),
        ]);
    } catch (error) {
        console.warn('Failed to copy image to clipboard', error);
    }
}

function ImagePreviewOverlay({
    image,
    onClose,
    onImageContextMenu,
    children,
}: {
    image: { src: string; alt?: string };
    onClose: () => void;
    onImageContextMenu: (event: React.MouseEvent, src: string) => void;
    children: ReactNode;
}) {
    const dialogRef = useRef<HTMLDialogElement>(null);
    useLayoutEffect(() => {
        const dialog = dialogRef.current;
        if (!dialog) return;
        dialog.showModal();
        return () => dialog.close();
    }, []);
    return (
        <dialog ref={dialogRef} className="image-preview-overlay no-drag-region" aria-label="Просмотр изображения"
            onClick={event => { if (event.target === event.currentTarget) onClose(); }}
            onCancel={event => { event.preventDefault(); onClose(); }}>
            <button type="button" className="image-preview-close" onClick={onClose} title="Закрыть просмотр" aria-label="Закрыть просмотр">
                <X size={20} />
            </button>
            <img
                src={image.src}
                alt={image.alt || 'Изображение'}
                onContextMenu={event => onImageContextMenu(event, image.src)}
            />
            {children}
        </dialog>
    );
}

function ImageContextMenu({
    menu,
    onClose,
}: {
    menu: { x: number; y: number; src: string } | null;
    onClose: () => void;
}) {
    useEffect(() => {
        if (!menu) return;
        const close = () => onClose();
        window.addEventListener('click', close);
        window.addEventListener('keydown', close);
        return () => {
            window.removeEventListener('click', close);
            window.removeEventListener('keydown', close);
        };
    }, [menu, onClose]);

    if (!menu) return null;
    return (
        <div
            className="image-context-menu no-drag-region"
            style={{ left: menu.x, top: menu.y }}
            onClick={event => event.stopPropagation()}
        >
            <button
                type="button"
                onClick={() => {
                    void copyImageToClipboard(menu.src);
                    onClose();
                }}
            >
                Скопировать
            </button>
        </div>
    );
}

type FileMenuEvent = React.MouseEvent<HTMLElement> | React.KeyboardEvent<HTMLElement>;

function isFileMenuKey(event: React.KeyboardEvent) {
    return event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10');
}

function WorkspaceTreeRow({
    entry,
    parentPath,
    depth,
    expandedPaths,
    directoryChildren,
    loadingPaths,
    onToggleDirectory,
    onOpenFile,
    onFileMenu,
}: {
    entry: WorkspaceEntry;
    parentPath: string;
    depth: number;
    expandedPaths: Set<string>;
    directoryChildren: Record<string, WorkspaceEntry[]>;
    loadingPaths: Set<string>;
    onToggleDirectory: (entry: WorkspaceEntry) => void;
    onOpenFile: (entry: WorkspaceEntry) => void;
    onFileMenu: (event: FileMenuEvent, directory: string) => void;
}) {
    const isExpanded = entry.isDirectory && expandedPaths.has(entry.path);
    const isLoading = loadingPaths.has(entry.path);

    const handleDragStart = (event: React.DragEvent<HTMLButtonElement>) => {
        if (entry.isDirectory) {
            event.preventDefault();
            return;
        }
        event.dataTransfer.effectAllowed = 'copy';
        event.dataTransfer.setData(WORKSPACE_FILE_DRAG_TYPE, entry.path);
        event.dataTransfer.setData('text/plain', entry.path);
    };

    return (
        <>
            <button
                type="button"
                className={`workspace-tree-row ${entry.isDirectory ? 'is-directory' : 'is-file'}`}
                style={{ paddingLeft: `${8 + depth * 15}px` }}
                draggable={!entry.isDirectory}
                onDragStart={handleDragStart}
                onClick={() => entry.isDirectory && onToggleDirectory(entry)}
                onDoubleClick={() => !entry.isDirectory && onOpenFile(entry)}
                onContextMenu={event => onFileMenu(event, entry.isDirectory ? entry.path : parentPath)}
                onKeyDown={event => {
                    if (isFileMenuKey(event)) onFileMenu(event, entry.isDirectory ? entry.path : parentPath);
                }}
                title={entry.path}
            >
                <span className="workspace-tree-chevron">
                    {entry.isDirectory && (
                        isLoading
                            ? <RefreshCw size={12} className="workspace-spin" />
                            : isExpanded
                                ? <ChevronDown size={12} />
                                : <ChevronRight size={12} />
                    )}
                </span>
                {entry.isDirectory ? <Folder size={14} /> : <FileIcon size={14} />}
                <span className="workspace-tree-name">{entry.name}</span>
            </button>
            {isExpanded && (directoryChildren[entry.path] || []).map(child => (
                <WorkspaceTreeRow
                    key={child.path}
                    entry={child}
                    parentPath={entry.path}
                    depth={depth + 1}
                    expandedPaths={expandedPaths}
                    directoryChildren={directoryChildren}
                    loadingPaths={loadingPaths}
                    onToggleDirectory={onToggleDirectory}
                    onOpenFile={onOpenFile}
                    onFileMenu={onFileMenu}
                />
            ))}
        </>
    );
}

const directoryEvent = 'vera-workspace-directory-changed';
const currentDirectory = () => localStorage.getItem(WORKSPACE_DIRECTORY_STORAGE_KEY) || '';
function watchDirectory(notify: () => void) {
    window.addEventListener(directoryEvent, notify);
    return () => window.removeEventListener(directoryEvent, notify);
}
function useDirectory() {
    return useSyncExternalStore(watchDirectory, currentDirectory);
}
async function chooseDirectory() {
    if (!ipcRenderer) return;
    const selected = await ipcRenderer.invoke('workspace-select-directory') as string | null;
    if (selected) {
        localStorage.setItem(WORKSPACE_DIRECTORY_STORAGE_KEY, selected);
        window.dispatchEvent(new Event(directoryEvent));
    }
}

function WorkspacePanel({
    mode,
    onModeChange,
    visible,
    browserVisible,
    session,
    onClose,
}: {
    mode: WorkspacePanelMode;
    onModeChange: (mode: WorkspacePanelMode) => void;
    visible: boolean;
    browserVisible: boolean;
    session: string;
    onClose: () => void;
}) {
    const panel = useRef<HTMLElement>(null);
    const drag = useRef<{
        pointer: number;
        startX: number;
        startWidth: number;
        startPreference: string;
        maxWidth: number;
        width: number;
    } | null>(null);
    useLayoutEffect(() => {
        const saved = Number(localStorage.getItem(WORKSPACE_PANEL_WIDTH_STORAGE_KEY) ?? localStorage.getItem('vera_browser_panel_width'));
        if (Number.isFinite(saved) && saved >= WORKSPACE_MIN_PANEL_WIDTH) {
            panel.current?.style.setProperty(WORKSPACE_PANEL_WIDTH_PROPERTY, `${saved}px`);
        }
    }, []);

    const getMaxPanelWidth = (element: HTMLElement, width: number) => {
        const chatWidth = element.previousElementSibling?.getBoundingClientRect().width ?? window.innerWidth - width;
        return Math.max(WORKSPACE_MIN_PANEL_WIDTH, width + chatWidth - WORKSPACE_MIN_CHAT_WIDTH);
    };
    const clampPanelWidth = (width: number, maxWidth: number) =>
        Math.round(Math.max(WORKSPACE_MIN_PANEL_WIDTH, Math.min(maxWidth, width)));
    const rootPath = useDirectory();
    const [rootEntries, setRootEntries] = useState<WorkspaceEntry[]>([]);
    const [directoryChildren, setDirectoryChildren] = useState<Record<string, WorkspaceEntry[]>>({});
    const [expandedPaths, setExpandedPaths] = useState<Set<string>>(new Set());
    const [loadingPaths, setLoadingPaths] = useState<Set<string>>(new Set());
    const [fileError, setFileError] = useState('');
    const [fileMenu, setFileMenu] = useState<WorkspaceFileMenuPosition | null>(null);
    const [createTarget, setCreateTarget] = useState<WorkspaceFileTarget | null>(null);
    const closeFileMenu = useCallback(() => setFileMenu(null), []);
    const closeCreateFile = useCallback(() => setCreateTarget(null), []);
    const [terminalOpened, setTerminalOpened] = useState(mode === 'terminal');
    useEffect(() => {
        if (mode === 'terminal') setTerminalOpened(true);
    }, [mode]);

    useEffect(() => {
        closeFileMenu();
        closeCreateFile();
    }, [rootPath, mode, visible, closeFileMenu, closeCreateFile]);

    const loadDirectory = useCallback(async (directoryPath: string) => {
        if (!ipcRenderer || !directoryPath) return [];
        return await ipcRenderer.invoke('workspace-list-directory', directoryPath) as WorkspaceEntry[];
    }, []);

    const refreshRoot = useCallback(async () => {
        if (!rootPath) return;
        setFileError('');
        setLoadingPaths(previous => new Set(previous).add(rootPath));
        try {
            const entries = await loadDirectory(rootPath);
            setRootEntries(entries);
            setDirectoryChildren({});
            setExpandedPaths(new Set());
        } catch (error) {
            setFileError(error instanceof Error ? error.message : 'Не удалось прочитать папку');
        } finally {
            setLoadingPaths(previous => {
                const next = new Set(previous);
                next.delete(rootPath);
                return next;
            });
        }
    }, [loadDirectory, rootPath]);

    useEffect(() => {
        if (rootPath) {
            refreshRoot();
        }
    }, [refreshRoot, rootPath]);

    useEffect(() => {
        let current = true;
        const refreshFiles = () => {
            if (rootPath) void loadDirectory(rootPath).then(entries => {
                if (current) setRootEntries(entries);
            }).catch(() => { /* Keep the last listing until manual refresh. */ });
        };
        window.addEventListener('vera-workspace-files-changed', refreshFiles);
        return () => {
            current = false;
            window.removeEventListener('vera-workspace-files-changed', refreshFiles);
        };
    }, [loadDirectory, rootPath]);

    const toggleDirectory = async (entry: WorkspaceEntry) => {
        if (expandedPaths.has(entry.path)) {
            setExpandedPaths(previous => {
                const next = new Set(previous);
                next.delete(entry.path);
                return next;
            });
            return;
        }
        if (!directoryChildren[entry.path]) {
            setLoadingPaths(previous => new Set(previous).add(entry.path));
            try {
                const entries = await loadDirectory(entry.path);
                setDirectoryChildren(previous => ({ ...previous, [entry.path]: entries }));
            } catch (error) {
                setFileError(error instanceof Error ? error.message : 'Не удалось прочитать папку');
                return;
            } finally {
                setLoadingPaths(previous => {
                    const next = new Set(previous);
                    next.delete(entry.path);
                    return next;
                });
            }
        }
        setExpandedPaths(previous => new Set(previous).add(entry.path));
    };

    const openFile = async (entry: WorkspaceEntry) => {
        if (!ipcRenderer) return;
        try {
            await ipcRenderer.invoke('workspace-open-file', entry.path);
        } catch (error) {
            setFileError(error instanceof Error ? error.message : 'Не удалось открыть файл');
        }
    };

    const showFileMenu = (event: FileMenuEvent, directory: string) => {
        if (!rootPath || !ipcRenderer) return;
        event.preventDefault();
        event.stopPropagation();
        const anchor = event.currentTarget;
        const rect = anchor.getBoundingClientRect();
        setFileMenu({
            root: rootPath, directory, anchor,
            x: 'clientX' in event ? event.clientX : rect.left + 8,
            y: 'clientY' in event ? event.clientY : rect.bottom,
        });
    };

    const createFile = async (target: WorkspaceFileTarget, name: string) => {
        if (!ipcRenderer || currentDirectory() !== target.root) throw new Error('Рабочая папка изменилась.');
        const created = await ipcRenderer.invoke<WorkspaceEntry>('workspace-create-file', { ...target, name });
        if (currentDirectory() !== target.root) return;
        setFileError('');
        let entries: WorkspaceEntry[];
        try {
            entries = await loadDirectory(target.directory);
        } catch {
            // Creation succeeded. Display the returned file even if the directory cannot be refreshed.
            const previous = target.directory === target.root ? rootEntries : directoryChildren[target.directory] || [];
            entries = [...previous.filter(entry => entry.path !== created.path), created];
            setFileError('Файл создан. Не удалось обновить содержимое папки.');
        }
        if (currentDirectory() !== target.root) return;
        if (target.directory === target.root) {
            setRootEntries(entries);
        } else {
            setDirectoryChildren(previous => ({ ...previous, [target.directory]: entries }));
            setExpandedPaths(previous => new Set(previous).add(target.directory));
        }
    };

    const rootName = rootPath.split(/[\\/]/).filter(Boolean).pop() || rootPath;

    return (
        <aside ref={panel} className="workspace-panel no-drag-region"
            style={{ display: visible ? undefined : 'none' }}>
            <div className="workspace-resize-handle" role="separator" aria-label="Ширина рабочей панели" aria-orientation="vertical" tabIndex={0}
                onPointerDown={event => {
                    if (event.button !== 0 || !panel.current || drag.current) return;
                    event.preventDefault();
                    const { width } = panel.current.getBoundingClientRect();
                    drag.current = {
                        pointer: event.pointerId, startX: event.clientX, startWidth: width, width: Math.round(width),
                        startPreference: panel.current.style.getPropertyValue(WORKSPACE_PANEL_WIDTH_PROPERTY),
                        maxWidth: getMaxPanelWidth(panel.current, width),
                    };
                    event.currentTarget.focus({ preventScroll: true });
                    event.currentTarget.setPointerCapture(event.pointerId);
                    event.currentTarget.dataset.dragging = 'true';
                }}
                onPointerMove={event => {
                    const active = drag.current;
                    if (active?.pointer !== event.pointerId) return;
                    const next = clampPanelWidth(active.startWidth + active.startX - event.clientX, active.maxWidth);
                    if (next === active.width) return;
                    panel.current?.style.setProperty(WORKSPACE_PANEL_WIDTH_PROPERTY, `${next}px`);
                    active.width = next;
                }}
                onLostPointerCapture={event => {
                    const active = drag.current;
                    if (active?.pointer !== event.pointerId) return;
                    drag.current = null;
                    delete event.currentTarget.dataset.dragging;
                    if (active.width === Math.round(active.startWidth)) {
                        panel.current?.style.setProperty(WORKSPACE_PANEL_WIDTH_PROPERTY, active.startPreference);
                        return;
                    }
                    localStorage.setItem(WORKSPACE_PANEL_WIDTH_STORAGE_KEY, String(active.width));
                }}
                onKeyDown={event => {
                    const step = event.key === 'ArrowLeft' ? 24 : event.key === 'ArrowRight' ? -24 : 0;
                    if (!step || !panel.current || drag.current) return;
                    event.preventDefault();
                    const { width } = panel.current.getBoundingClientRect();
                    const next = clampPanelWidth(width + step, getMaxPanelWidth(panel.current, width));
                    if (next === Math.round(width)) return;
                    panel.current.style.setProperty(WORKSPACE_PANEL_WIDTH_PROPERTY, `${next}px`);
                    localStorage.setItem(WORKSPACE_PANEL_WIDTH_STORAGE_KEY, String(next));
                }}>
                <Zap size={14} strokeWidth={1.8} aria-hidden="true" />
            </div>
            <div className="workspace-panel-tabs">
                <button type="button" className={mode === 'files' ? 'active' : ''} onClick={() => onModeChange('files')} title="Файлы">
                    <FolderOpen size={16} />
                </button>
                <button type="button" className={mode === 'terminal' ? 'active' : ''} onClick={() => onModeChange('terminal')} title="CMD">
                    <TerminalSquare size={16} />
                </button>
                {ipcRenderer && <button type="button" className={mode === 'browser' ? 'active' : ''} onClick={() => onModeChange('browser')} title="Браузер" aria-label="Браузер">
                    <Globe2 size={16} />
                </button>}
            </div>

            {mode === 'files' ? (
                <div className="workspace-files-view" onContextMenu={event => showFileMenu(event, rootPath)}>
                    <div className="workspace-panel-heading">
                        <div>
                            <strong>{rootName || 'Файлы'}</strong>
                        </div>
                        <div className="workspace-heading-actions">
                            {rootPath && (
                                <>
                                    <button type="button" onClick={() => setCreateTarget({ root: rootPath, directory: rootPath })}
                                        title="Создать файл" aria-label="Создать файл">
                                        <FilePlus2 size={14} />
                                    </button>
                                    <button type="button" onClick={refreshRoot} title="Обновить">
                                        <RefreshCw size={14} />
                                    </button>
                                    <button
                                        type="button"
                                        onClick={() => ipcRenderer?.invoke('workspace-open-file', rootPath)}
                                        title="Открыть в проводнике"
                                    >
                                        <ExternalLink size={14} />
                                    </button>
                                </>
                            )}
                            <button type="button" onClick={chooseDirectory} title="Выбрать папку">
                                <FolderOpen size={14} />
                            </button>
                        </div>
                    </div>
                    {!rootPath && (
                        <button type="button" className="workspace-select-directory" onClick={chooseDirectory}>
                            <FolderOpen size={18} />
                            <span>Выбрать папку</span>
                        </button>
                    )}
                    {fileError && <div className="workspace-panel-error">{fileError}</div>}
                    <div className="workspace-tree">
                        {rootEntries.map(entry => (
                            <WorkspaceTreeRow
                                key={entry.path}
                                entry={entry}
                                parentPath={rootPath}
                                depth={0}
                                expandedPaths={expandedPaths}
                                directoryChildren={directoryChildren}
                                loadingPaths={loadingPaths}
                                onToggleDirectory={toggleDirectory}
                                onOpenFile={openFile}
                                onFileMenu={showFileMenu}
                            />
                        ))}
                    </div>
                    {rootPath && <div className="workspace-files-hint">Перетащите файл в чат или откройте двойным щелчком</div>}
                    {fileMenu && <WorkspaceFileMenu position={fileMenu} onClose={closeFileMenu}
                        onCreate={() => {
                            setCreateTarget({ root: fileMenu.root, directory: fileMenu.directory });
                            closeFileMenu();
                        }} />}
                </div>
            ) : null}
            {createTarget && <WorkspaceFileNameDialog target={createTarget} onClose={closeCreateFile}
                onCreate={name => createFile(createTarget, name)} />}
            {terminalOpened && (
                <Suspense fallback={<div className="workspace-panel-error">Загрузка терминала...</div>}>
                    <WorkspaceTerminal active={visible && mode === 'terminal'} />
                </Suspense>
            )}
            {mode === 'browser' && (
                <Suspense fallback={<div className="workspace-panel-error">Загрузка панели…</div>}>
                    <WorkspaceBrowser visible={visible && browserVisible} session={session} onClose={onClose} />
                </Suspense>
            )}
        </aside>
    );
}

function ProjectsView({ onClose }: { onClose: () => void }) {
    const [projects, setProjects] = useState<ProjectEntry[]>([]);
    const [loading, setLoading] = useState(true);
    const [error, setError] = useState('');
    const [deletingPath, setDeletingPath] = useState<string | null>(null);

    const refresh = useCallback(async () => {
        if (!ipcRenderer) return;
        setLoading(true);
        setError('');
        try {
            setProjects(await ipcRenderer.invoke('projects-list') as ProjectEntry[]);
        } catch (loadError) {
            setError(loadError instanceof Error ? loadError.message : 'Не удалось загрузить проекты');
        } finally {
            setLoading(false);
        }
    }, []);

    useEffect(() => {
        refresh();
    }, [refresh]);

    const trashProject = useCallback(async (project: ProjectEntry) => {
        if (!ipcRenderer || !window.confirm(`Переместить «${project.name}» в корзину?`)) return;
        setDeletingPath(project.path);
        setError('');
        try {
            await ipcRenderer.invoke('projects-trash', project.path);
            setProjects(current => current.filter(item => item.path !== project.path));
        } catch (deleteError) {
            setError(deleteError instanceof Error ? deleteError.message : 'Не удалось удалить проект');
        } finally {
            setDeletingPath(null);
        }
    }, []);

    return (
        <section className="projects-view no-drag-region">
            {error && <div className="workspace-panel-error">{error}</div>}
            <div className="projects-inline-actions">
                <button type="button" onClick={refresh} title="Обновить"><RefreshCw size={15} /></button>
                <button type="button" onClick={onClose} title="Закрыть"><X size={16} /></button>
            </div>
            {loading ? (
                <div className="projects-empty">Загрузка проектов...</div>
            ) : projects.length === 0 ? (
                <div className="projects-empty">
                    <FileStack size={28} />
                    <strong>Проектов пока нет</strong>
                    <span>Созданные презентации появятся здесь автоматически.</span>
                </div>
            ) : (
                <div className="projects-grid">
                    {projects.map(project => (
                        <article className="project-card" key={project.path}>
                            <div className="project-card-icon"><FileStack size={20} /></div>
                            <div className="project-card-copy">
                                <strong title={project.name}>{project.name.replace(/\.pptx$/i, '')}</strong>
                                <span>{formatFileSize(project.size)} · {new Date(project.updatedAt).toLocaleString('ru-RU')}</span>
                            </div>
                            <div className="project-card-actions">
                                <button type="button" onClick={() => ipcRenderer?.invoke('workspace-open-file', project.path)}>
                                    Открыть
                                </button>
                                <button type="button" onClick={() => ipcRenderer?.invoke('workspace-reveal-item', project.path)}>
                                    В проводнике
                                </button>
                                <button
                                    type="button"
                                    className="danger"
                                    disabled={deletingPath === project.path}
                                    onClick={() => void trashProject(project)}
                                >
                                    <Trash2 size={12} />
                                    {deletingPath === project.path ? 'Удаление...' : 'Удалить'}
                                </button>
                            </div>
                        </article>
                    ))}
                </div>
            )}
        </section>
    );
}

function SkillsView({ onClose }: { onClose: () => void }) {
    const [skills, setSkills] = useState<SkillEntry[]>([]);
    const [loading, setLoading] = useState(true);
    const [error, setError] = useState('');

    const refresh = useCallback(async () => {
        setLoading(true);
        setError('');
        try {
            setSkills(await loadSkillCatalog());
        } catch (loadError) {
            setError(loadError instanceof Error ? loadError.message : 'Не удалось загрузить skills');
        } finally {
            setLoading(false);
        }
    }, []);

    useEffect(() => {
        void refresh();
    }, [refresh]);

    return (
        <section className="skills-view no-drag-region">
            <div className="skills-header">
                <div>
                    <h2>Навыки</h2>
                    <span>{loading ? 'Загрузка...' : `${skills.length} установлено`}</span>
                </div>
                <div className="skills-header-actions">
                    <button type="button" onClick={() => void refresh()} title="Обновить"><RefreshCw size={15} /></button>
                    <button type="button" onClick={onClose} title="Закрыть"><X size={16} /></button>
                </div>
            </div>
            {error && <div className="workspace-panel-error">{error}</div>}
            {loading ? (
                <div className="skills-empty">Загрузка skills...</div>
            ) : skills.length === 0 ? (
                <div className="skills-empty">
                    <BookOpen size={28} />
                    <strong>Установленных skills пока нет</strong>
                    <span>Добавьте навык в папку Vera/skills, чтобы он появился здесь.</span>
                </div>
            ) : (
                <div className="skills-grid">
                    {skills.map(skill => (
                        <article className="skill-card" key={skill.name}>
                            <div className="skill-card-heading">
                                <div className="skill-card-icon"><SkillGlyph name={skill.name} /></div>
                                <div className="skill-card-title">
                                    <strong>{skill.title}</strong>
                                    <code>{skill.name}</code>
                                </div>
                                <span className={`skill-source ${skill.source}`}>
                                    {skill.source === 'user' ? 'Пользовательский' : 'Встроенный'}
                                </span>
                            </div>
                            <p>{skill.description || 'Описание навыка не указано.'}</p>
                            <div className="skill-card-meta">
                                {skill.model_profile && <span>Модель: {skill.model_profile}</span>}
                                {skill.activation && <span>Активация: {skill.activation}</span>}
                            </div>
                            {skill.allowed_tools.length > 0 && (
                                <div className="skill-tools">
                                    <span className="skill-tools-label"><Wrench size={12} /> Инструменты</span>
                                    {skill.allowed_tools.map(tool => <code key={tool}>{tool}</code>)}
                                </div>
                            )}
                        </article>
                    ))}
                </div>
            )}
        </section>
    );
}

function ChatView({
    currentThemeId,
    onThemeChange,
    isLightMode,
}: {
    currentThemeId: VeraThemeId;
    onThemeChange: (themeId: VeraThemeId) => void;
    isLightMode: boolean;
}) {
    const [messages, setMessages] = useState<Message[]>([]);
    const [historyCursor, setHistoryCursor] = useState<number | null>(null);
    const [hasMoreHistory, setHasMoreHistory] = useState(false);
    const [loadingOlder, setLoadingOlder] = useState(false);
    const [activeSessionId, setActiveSessionId] = useState<string | null>(() => readActiveSessionId());
    const [sessionsPanelOpen, setSessionsPanelOpen] = useState(() => window.innerWidth > 820);
    const [sessionTitle, setSessionTitle] = useState<{ id: string; title: string } | null>(null);
    const hideCompactSidebar = () => {
        if (window.innerWidth <= 820) setSessionsPanelOpen(false);
    };
    const workspacePath = useDirectory();
    const workspaceName = workspacePath.split(/[\\/]/).filter(Boolean).pop() || workspacePath;
    const [workspacePanelOpen, setWorkspacePanelOpen] = useState(false);
    const [workspacePanelMode, setWorkspacePanelMode] = useState<WorkspacePanelMode>('files');
    const [workspacePanelOpened, setWorkspacePanelOpened] = useState(false);
    useEffect(() => {
        if (workspacePanelOpen) setWorkspacePanelOpened(true);
    }, [workspacePanelOpen]);
    const [projectsOpen, setProjectsOpen] = useState(false);
    const [skillsOpen, setSkillsOpen] = useState(false);
    const [notesOpen, setNotesOpen] = useState(false);
    const [input, setInput] = useState('');
    const [status, setStatus] = useState('listening');
    const [isSettingsOpen, setIsSettingsOpen] = useState(false);
    const [isConnected, setIsConnected] = useState(false);
    const [isAgentReady, setIsAgentReady] = useState(false);
    const [isSessionHydrated, setIsSessionHydrated] = useState(!activeSessionId);
    const [agentRuntime, setAgentRuntime] = useState<AgentRuntimeState | null>(null);
    const [reminderNotice, setReminderNotice] = useState<{ timer: boolean; background?: boolean; message: string } | null>(null);
    const modelFailure = agentRuntime?.components.llm.status === 'error'
        ? agentRuntime.components.llm.error || 'Не удалось запустить модель.'
        : null;
    const startupFailure = modelFailure;
    const modelStarting = isConnected && !startupFailure && agentRuntime?.components.llm.status === 'starting';
    const composerAvailable = isAgentReady || modelStarting;
    const [isMaximized, setIsMaximized] = useState(false);
    const [logsOpen, setLogsOpen] = useState(false);
    const [logs, setLogs] = useState<LogEntry[]>([]);
    const [settingsInitialSection, setSettingsInitialSection] = useState('appearance');
    const [runtimeInfo, setRuntimeInfo] = useState<RuntimeInfo>(() => ({
        version: appVersion,
        model_name: localStorage.getItem(RUNTIME_MODEL_STORAGE_KEY) || '',
    }));
    const [llamaUpdate, setLlamaUpdate] = useState<LlamaUpdateInfo | null>(null);
    const [llamaUpdating, setLlamaUpdating] = useState(false);
    const [isDraggingFile, setIsDraggingFile] = useState(false);
    const [chatTasks, setChatTasks] = useState<Record<string, { sessionId: string; stopping?: boolean }>>({});
    const stoppingTasksRef = useRef(new Set<string>());
    const runningTaskRef = useRef<string | null>(null);
    const activeTaskId = activeSessionId
        ? Object.keys(chatTasks).find(id => chatTasks[id].sessionId === activeSessionId)
        : undefined;
    const isStopping = Boolean(activeTaskId && chatTasks[activeTaskId]?.stopping);
    const [taskPlan, setTaskPlan] = useState<TaskPlanView | null>(null);
    const [activityLabel, setActivityLabel] = useState<string | null>(null);
    const [previewImage, setPreviewImage] = useState<{ src: string; alt?: string } | null>(null);
    const [imageContextMenu, setImageContextMenu] = useState<{ x: number; y: number; src: string } | null>(null);

    useEffect(() => {
        if (!ipcRenderer) return;
        const handleWindowState = (_event: any, state: { isMaximized: boolean; isFullScreen: boolean }) => {
            setIsMaximized(state.isMaximized || state.isFullScreen);
        };
        ipcRenderer.on('window-state-changed', handleWindowState);
        return () => {
            ipcRenderer.removeListener('window-state-changed', handleWindowState);
        };
    }, []);
    const [thinkingLevel, setThinkingLevel] = useState('auto');
    const agentRef = useRef<AgentConnection | null>(null);
    const activeSessionIdRef = useRef(activeSessionId);
    const sessionHydratedRef = useRef(!activeSessionId);
    const sendInProgressRef = useRef(false);
    const hydratedSessionIdRef = useRef<string | null>(null);
    const sessionLoadGenerationRef = useRef(0);
    const sessionLoadRef = useRef<{ sessionId: string; promise: Promise<void>; answers: Message[] } | null>(null);
    const messagesEndRef = useRef<HTMLDivElement | null>(null);
    const messagesPaneRef = useRef<HTMLDivElement | null>(null);
    const prependScrollRef = useRef<{ height: number; top: number } | null>(null);
    const skipAutoScrollRef = useRef(false);
    const pendingUserMsgs = useRef<Set<string>>(new Set());
    const fileInputRef = useRef<HTMLInputElement | null>(null);
    const composerInputRef = useRef<HTMLInputElement | null>(null);
    const [mentionCaret, setMentionCaret] = useState<number | null>(null);
    const [skillCatalog, setSkillCatalog] = useState<SkillEntry[] | null>(null);
    const [skillCatalogError, setSkillCatalogError] = useState(false);
    const [skillIndex, setSkillIndex] = useState(0);
    const skillListId = useId();
    const skillMention = mentionCaret === null ? null : /(?:^|\s)@([\p{L}\p{N}_-]*)$/u.exec(input.slice(0, mentionCaret));
    const skillQuery = skillMention?.[1].toLowerCase() ?? '';
    const skillMenuOpen = Boolean(skillMention && isSessionHydrated);
    const skillMatches = skillMenuOpen && skillCatalog ? skillCatalog.filter(skill =>
        skill.name.toLowerCase().includes(skillQuery) || skill.title.toLowerCase().includes(skillQuery)) : [];
    const selectedSkillIndex = Math.min(skillIndex, Math.max(0, skillMatches.length - 1));
    useEffect(() => {
        if (!skillMenuOpen) return;
        const controller = new AbortController();
        setSkillCatalogError(false);
        void loadSkillCatalog(controller.signal).then(result => {
            if (!controller.signal.aborted) setSkillCatalog(result);
        }).catch(() => {
            if (!controller.signal.aborted) setSkillCatalogError(true);
        });
        return () => controller.abort();
    }, [skillMenuOpen]);

    useEffect(() => {
        if (skillMenuOpen) document.getElementById(skillListId + '-' + selectedSkillIndex)?.scrollIntoView({ block: 'nearest' });
    }, [skillMenuOpen, skillListId, selectedSkillIndex]);

    const chooseSkill = (skill: SkillEntry) => {
        if (!skillMention || mentionCaret === null) return;
        const start = mentionCaret - skillMention[1].length - 1;
        const before = input.slice(0, start).trim();
        const after = input.slice(mentionCaret).replace(/^[\p{L}\p{N}_-]*/u, '').trim();
        const next = '@' + skill.name + ' ' + [before, after].filter(Boolean).join(' ');
        setInput(next);
        setMentionCaret(null);
        window.requestAnimationFrame(() => {
            composerInputRef.current?.focus();
            composerInputRef.current?.setSelectionRange(next.length, next.length);
        });
    };

    const [attachedFile, setAttachedFile] = useState<File | null>(null);
    const [draftImage, setDraftImage] = useState<{ file: File; src: string } | null>(null);
    const attachmentPreviewUrl = draftImage && draftImage.file === attachedFile ? draftImage.src : null;
    const [voiceStarting, setVoiceStarting] = useState(false);
    const [miniMicRequest, setMiniMicRequest] = useState<number | null>(null);
    const voiceStartRef = useRef(false);
    const [renderWindow, setRenderWindow] = useState(120);
    const streamDraftsRef = useRef(new Map<string, { sessionId: string | null; message: Message }>());
    const closedStreamsRef = useRef(new Set<string>());
    const chunkFlushRafRef = useRef<number | null>(null);
    const ignoreLateChunksRef = useRef(false);
    const logSequenceRef = useRef(0);
    const logsEndRef = useRef<HTMLDivElement | null>(null);
    const dragDepthRef = useRef(0);
    const agentReadyRef = useRef(false);
    const lastModelErrorRef = useRef<string | null>(null);
    const lastVoiceWarningsRef = useRef<string[]>([]);
    const llamaUpdateNotifiedRef = useRef<string | null>(null);
    const llamaUpdateBusyRef = useRef(false);

    useLayoutEffect(() => {
        if (!attachedFile || !isImageFile(attachedFile) || attachedFile.size > 20 * 1024 * 1024) {
            setDraftImage(null);
            return;
        }
        const src = URL.createObjectURL(attachedFile);
        setDraftImage({ file: attachedFile, src });
        return () => {
            URL.revokeObjectURL(src);
            setPreviewImage(current => current?.src === src ? null : current);
            setImageContextMenu(current => current?.src === src ? null : current);
        };
    }, [attachedFile]);

    const appendLog = useCallback((
        text: string,
        level: LogEntry['level'] = 'info',
        detail?: string,
    ) => {
        const entry: LogEntry = {
            id: ++logSequenceRef.current,
            time: new Date().toLocaleTimeString('ru-RU', {
                hour: '2-digit',
                minute: '2-digit',
                second: '2-digit',
            }),
            level,
            text,
            detail,
        };
        setLogs(prev => [...prev.slice(-299), entry]);
    }, []);

    useEffect(() => {
        if (logsOpen) {
            logsEndRef.current?.scrollIntoView({ behavior: 'smooth' });
        }
    }, [logs, logsOpen]);

    useEffect(() => {
        if (!ipcRenderer) return;
        const receiveUpdate = (_event: unknown, data: LlamaUpdateInfo | null) => {
            if (!data || data.status !== 'ok' || llamaUpdateBusyRef.current) return;
            setLlamaUpdate(previous => previous?.installed ? previous : data);
            const tag = data.latest?.tag;
            if (data.update_available && tag && llamaUpdateNotifiedRef.current !== tag) {
                llamaUpdateNotifiedRef.current = tag;
                appendLog(`Доступно обновление llama.cpp ${tag}`, 'info');
            }
        };
        ipcRenderer.on('runtime-update', receiveUpdate);
        return () => { ipcRenderer.removeListener('runtime-update', receiveUpdate); };
    }, [appendLog]);

    useEffect(() => {
        activeSessionIdRef.current = activeSessionId;
        writeActiveSessionId(activeSessionId);
    }, [activeSessionId]);

    const handleMinimize = useCallback(() => {
        if (ipcRenderer) {
            ipcRenderer.send('minimize-chat');
        }
    }, []);

    const handleToggleFullscreen = useCallback(() => {
        if (ipcRenderer) {
            ipcRenderer.send('toggle-chat-fullscreen');
        }
    }, []);

    const handleQuitApp = useCallback(() => {
        if (ipcRenderer) {
            ipcRenderer.send('quit-app');
            return;
        }
        window.close();
    }, []);

    const openSettingsSection = useCallback((section: string) => {
        if (!isConnected) return;
        setSettingsInitialSection(section);
        setIsSettingsOpen(true);
    }, [isConnected]);

    const attachWorkspaceFile = useCallback(async (filePath: string) => {
        if (!ipcRenderer || !filePath) return;
        try {
            const result = await ipcRenderer.invoke<{ name: string; data: ArrayBuffer }>('workspace-read-file', filePath);
            const file = new File([result.data], result.name, {
                type: getImageMimeType(result.name) || 'application/octet-stream',
                lastModified: Date.now(),
            });
            setAttachedFile(file);
            appendLog('Файл прикреплён', 'success', result.name);
        } catch (error) {
            appendLog(
                'Не удалось прикрепить файл',
                'error',
                error instanceof Error ? error.message : String(error),
            );
        }
    }, [appendLog]);

    const handleDragEnter = useCallback((event: React.DragEvent) => {
        event.preventDefault();
        event.stopPropagation();
        const dragTypes = Array.from(event.dataTransfer.types);
        if (!dragTypes.includes('Files') && !dragTypes.includes(WORKSPACE_FILE_DRAG_TYPE)) return;
        dragDepthRef.current += 1;
        setIsDraggingFile(true);
    }, []);

    const handleDragOver = useCallback((event: React.DragEvent) => {
        event.preventDefault();
        event.stopPropagation();
        const dragTypes = Array.from(event.dataTransfer.types);
        if (dragTypes.includes('Files') || dragTypes.includes(WORKSPACE_FILE_DRAG_TYPE)) {
            event.dataTransfer.dropEffect = 'copy';
        }
    }, []);

    const handleDragLeave = useCallback((event: React.DragEvent) => {
        event.preventDefault();
        event.stopPropagation();
        dragDepthRef.current = Math.max(0, dragDepthRef.current - 1);
        if (dragDepthRef.current === 0) {
            setIsDraggingFile(false);
        }
    }, []);

    const handleFileDrop = useCallback((event: React.DragEvent) => {
        event.preventDefault();
        event.stopPropagation();
        dragDepthRef.current = 0;
        setIsDraggingFile(false);
        const workspaceFilePath = event.dataTransfer.getData(WORKSPACE_FILE_DRAG_TYPE);
        if (workspaceFilePath) {
            attachWorkspaceFile(workspaceFilePath);
            return;
        }
        const file = event.dataTransfer.files?.[0];
        if (!file) return;
        setAttachedFile(file);
        appendLog('Файл прикреплён', 'success', file.name);
    }, [appendLog, attachWorkspaceFile]);

    const pushSystemMessage = useCallback((text: string) => {
        setMessages(prev => [...prev, { role: 'system', text }]);
    }, []);

    const focusComposerSoon = useCallback(() => {
        window.setTimeout(() => {
            window.focus();
            composerInputRef.current?.focus({ preventScroll: true });
        }, 0);
    }, []);

    const stopVoice = useCallback(() => {
        agentRef.current?.send({ type: 'voice_stop' });
    }, []);

    const resetToEmptyChat = useCallback((focusComposer = false) => {
        stopVoice();
        ignoreLateChunksRef.current = true;
        if (chunkFlushRafRef.current != null) {
            window.cancelAnimationFrame(chunkFlushRafRef.current);
            chunkFlushRafRef.current = null;
        }
        setStatus('idle');
        setActivityLabel(null);
        runningTaskRef.current = null;
        sessionLoadGenerationRef.current += 1;
        sessionLoadRef.current = null;
        hydratedSessionIdRef.current = null;
        sessionHydratedRef.current = true;
        setIsSessionHydrated(true);
        activeSessionIdRef.current = null;
        setTaskPlan(null);
        setActiveSessionId(null);
        setMessages([]);
        setInput('');
        setAttachedFile(null);
        setRenderWindow(120);
        setHistoryCursor(null);
        setHasMoreHistory(false);
        setLoadingOlder(false);
        if (focusComposer) {
            focusComposerSoon();
        }
    }, [focusComposerSoon, stopVoice]);

    const refreshSessions = useCallback(async () => {
        const next = await listSessions(veraFetch);
        return next;
    }, []);

    const selectSession = useCallback((sessionId: string): Promise<void> => {
        const inFlight = sessionLoadRef.current;
        if (inFlight?.sessionId === sessionId) {
            return inFlight.promise;
        }
        if (activeSessionIdRef.current !== sessionId) stopVoice();

        setProjectsOpen(false);
        setSkillsOpen(false);
        setNotesOpen(false);
        ignoreLateChunksRef.current = true;
        if (chunkFlushRafRef.current != null) {
            window.cancelAnimationFrame(chunkFlushRafRef.current);
            chunkFlushRafRef.current = null;
        }

        setStatus('idle');
        setActivityLabel(null);
        runningTaskRef.current = null;
        const loadGeneration = ++sessionLoadGenerationRef.current;
        hydratedSessionIdRef.current = null;
        sessionHydratedRef.current = false;
        setIsSessionHydrated(false);
        activeSessionIdRef.current = sessionId;
        setTaskPlan(null);
        setActiveSessionId(sessionId);
        bumpSessionsRevision();
        setMessages([]);
        setHistoryCursor(null);
        setHasMoreHistory(false);
        setLoadingOlder(false);

        const answers: Message[] = [];
        let loadPromise: Promise<void>;
        loadPromise = (async () => {
            try {
                const page = await loadSessionMessages(veraFetch, sessionId);
                if (
                    loadGeneration !== sessionLoadGenerationRef.current
                    || activeSessionIdRef.current !== sessionId
                ) {
                    return;
                }
                let history = answers.reduce(mergeAssistantMessage, page.messages.map(storedMessageToUi));
                for (const draft of streamDraftsRef.current.values()) {
                    if (draft.sessionId === sessionId) history = mergeAssistantMessage(history, draft.message);
                }
                setTaskPlan(page.plan ?? null);
                setMessages(history);
                setHistoryCursor(page.next_before_id);
                setHasMoreHistory(page.has_more);
                setRenderWindow(120);
                hydratedSessionIdRef.current = sessionId;
                sessionHydratedRef.current = true;
                setIsSessionHydrated(true);
            } catch (error) {
                if (
                    loadGeneration === sessionLoadGenerationRef.current
                    && activeSessionIdRef.current === sessionId
                ) {
                    hydratedSessionIdRef.current = null;
                    sessionHydratedRef.current = false;
                    setIsSessionHydrated(false);
                }
                throw error;
            } finally {
                if (
                    sessionLoadRef.current?.sessionId === sessionId
                    && sessionLoadGenerationRef.current === loadGeneration
                ) {
                    sessionLoadRef.current = null;
                }
            }
        })();
        sessionLoadRef.current = { sessionId, promise: loadPromise, answers };
        return loadPromise;
    }, [stopVoice]);

    const startNewSession = useCallback(async (selection: number, clearDraft = true) => {
        setProjectsOpen(false);
        setSkillsOpen(false);
        setNotesOpen(false);
        const created = await createSession(veraFetch);
        if (selection !== sessionLoadGenerationRef.current) {
            bumpSessionsRevision();
            return null;
        }
        sessionLoadGenerationRef.current += 1;
        sessionLoadRef.current = null;
        hydratedSessionIdRef.current = created.id;
        sessionHydratedRef.current = true;
        setIsSessionHydrated(true);
        activeSessionIdRef.current = created.id;
        setTaskPlan(null);
        setActiveSessionId(created.id);
        bumpSessionsRevision();
        setMessages([]);
        if (clearDraft) {
            setInput('');
            setAttachedFile(null);
        }
        setRenderWindow(120);
        setHistoryCursor(null);
        setHasMoreHistory(false);
        setLoadingOlder(false);
        return created;
    }, []);

    const openImageContextMenu = useCallback((event: React.MouseEvent, src: string) => {
        event.preventDefault();
        event.stopPropagation();
        setImageContextMenu({
            x: Math.min(event.clientX, window.innerWidth - 170),
            y: Math.min(event.clientY, window.innerHeight - 60),
            src,
        });
    }, []);

    const handleImageOpen = useCallback((src: string, alt?: string, attachment?: AttachmentRef) => {
        setImageContextMenu(null);
        const opened = { src, alt };
        setPreviewImage(opened);
        if (attachment) {
            void attachmentImage(attachment, true).then(full => {
                setPreviewImage(current => current === opened ? { src: full, alt } : current);
            }).catch(() => undefined);
        }
    }, []);

    const closeImagePreview = useCallback(() => {
        setImageContextMenu(null);
        setPreviewImage(null);
    }, []);

    const reconcileActiveSession = useCallback(async () => {
        const currentId = activeSessionIdRef.current;
        if (!currentId) return;
        const generation = sessionLoadGenerationRef.current;
        const items = await refreshSessions();
        const exists = items.some(item => item.id === currentId) || await getSession(veraFetch, currentId);
        if (generation !== sessionLoadGenerationRef.current) return;
        if (!exists) {
            resetToEmptyChat(true);
        } else if (!sessionHydratedRef.current || hydratedSessionIdRef.current !== currentId) {
            await selectSession(currentId);
        }
    }, [refreshSessions, resetToEmptyChat, selectSession]);

    useEffect(() => {
        if (isSettingsOpen || projectsOpen || notesOpen || skillsOpen || previewImage) return;
        const onPaste = (event: ClipboardEvent) => {
            if (event.defaultPrevented) return;
            if (event.target instanceof Element && event.target.closest('input, textarea, [contenteditable], .xterm, [role="dialog"]')
                && !event.target.matches('.vera-workspace-composer-input')) return;
            const clipboard = event.clipboardData;
            if (!clipboard) return;

            const files = Array.from(clipboard.files);
            if (!files.length) {
                for (const item of Array.from(clipboard.items)) {
                    const file = item.getAsFile();
                    if (file) files.push(file);
                }
            }
            const pastedFile = files.find(isImageFile) ?? (undefined);
            if (!pastedFile) return;

            event.preventDefault();
            if (pastedFile.size === 0 || pastedFile.size > 20 * 1024 * 1024) {
                pushSystemMessage('Можно прикрепить непустой файл размером до 20 МиБ.');
                return;
            }
            const isClipboardImage = isImageFile(pastedFile);
            const file = isClipboardImage && (!pastedFile.name || pastedFile.name === 'image.png')
                ? new File(
                    [pastedFile],
                    `clipboard-${new Date().toISOString().replace(/[:.]/g, '-')}.png`,
                    { type: pastedFile.type || 'image/png', lastModified: Date.now() },
                )
                : pastedFile;
            setAttachedFile(file);
            appendLog(
                isClipboardImage ? 'Изображение вставлено из буфера' : 'Файл вставлен из буфера',
                'success',
                file.name,
            );
        };

        window.addEventListener('paste', onPaste);
        return () => window.removeEventListener('paste', onPaste);
    }, [appendLog, isSettingsOpen, projectsOpen, notesOpen, skillsOpen, previewImage, pushSystemMessage]);

    useEffect(() => {
        const applyActiveSession = (nextId: string | null) => {
            if (nextId) {
                if (nextId === activeSessionIdRef.current) return;
                selectSession(nextId).catch(error => {
                    pushSystemMessage(`Ошибка переключения сессии: ${error.message}`);
                });
                return;
            }
            if (activeSessionIdRef.current) {
                resetToEmptyChat(true);
            } else {
                focusComposerSoon();
            }
        };

        const onStorage = (event: StorageEvent) => {
            if (event.key === ACTIVE_SESSION_STORAGE_KEY) {
                applyActiveSession(readActiveSessionId());
            }
            if (event.key === SESSIONS_REV_STORAGE_KEY) {
                reconcileActiveSession().catch(() => undefined);
            }
        };
        const onActiveSession = (event: Event) => {
            applyActiveSession((event as CustomEvent<string | null>).detail);
        };
        const onSessionsRevision = () => {
            reconcileActiveSession().catch(() => undefined);
        };

        window.addEventListener('storage', onStorage);
        window.addEventListener(ACTIVE_SESSION_EVENT, onActiveSession);
        window.addEventListener(SESSIONS_REV_EVENT, onSessionsRevision);
        return () => {
            window.removeEventListener('storage', onStorage);
            window.removeEventListener(ACTIVE_SESSION_EVENT, onActiveSession);
            window.removeEventListener(SESSIONS_REV_EVENT, onSessionsRevision);
        };
    }, [focusComposerSoon, pushSystemMessage, reconcileActiveSession, resetToEmptyChat, selectSession]);

    const reduceMotion = useMemo(() => {
        if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
            return false;
        }
        return window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    }, []);

    const visibleMessages = useMemo(() => {
        if (messages.length <= renderWindow) return messages;
        return messages.slice(-renderWindow);
    }, [messages, renderWindow]);
    const loadOlderMessages = useCallback(async () => {
        if (!activeSessionId || !hasMoreHistory || historyCursor == null || loadingOlder) return;
        const sessionId = activeSessionId;
        const generation = sessionLoadGenerationRef.current;
        setLoadingOlder(true);
        try {
            const page = await loadSessionMessages(veraFetch, sessionId, historyCursor);
            if (generation !== sessionLoadGenerationRef.current || activeSessionIdRef.current !== sessionId) return;
            const pane = messagesPaneRef.current;
            prependScrollRef.current = pane ? { height: pane.scrollHeight, top: pane.scrollTop } : null;
            skipAutoScrollRef.current = true;
            setMessages(previous => [...page.messages.map(storedMessageToUi), ...previous]);
            setRenderWindow(previous => previous + page.messages.length);
            setHistoryCursor(page.next_before_id);
            setHasMoreHistory(page.has_more);
        } catch (error) {
            appendLog(`Не удалось загрузить ранние сообщения: ${String(error)}`, 'error');
        } finally {
            setLoadingOlder(false);
        }
    }, [activeSessionId, appendLog, hasMoreHistory, historyCursor, loadingOlder]);
    const hasActiveStreamingMessage = useMemo(
        () => visibleMessages.some(message => message.role === 'assistant' && message.streaming),
        [visibleMessages],
    );
    const installLlamaUpdate = useCallback(async () => {
        if (!llamaUpdate?.update_available || llamaUpdateBusyRef.current) return;
        const latest = llamaUpdate.latest?.tag || (llamaUpdate.latest?.build ? `b${llamaUpdate.latest.build}` : 'новая сборка');
        const confirmed = window.confirm(
            `Установить llama.cpp ${latest}? Vera применит версию при следующем запуске.`,
        );
        if (!confirmed) return;

        llamaUpdateBusyRef.current = true;
        setLlamaUpdating(true);
        appendLog(`Обновляю llama.cpp до ${latest}`, 'info');
        pushSystemMessage(`Обновляю llama.cpp до ${latest}. Это может занять пару минут.`);
        try {

            const response = await veraFetch('/api/llama-update/install', {
                method: 'POST',
                body: JSON.stringify({ tag: latest }),
            });
            const data: LlamaUpdateInfo = await response.json().catch(() => ({
                status: 'error',
                update_available: true,
                error: `HTTP ${response.status}`,
            }));
            if (!response.ok || data.status === 'error') {
                throw new Error(data.error || 'Не удалось установить обновление.');
            }
            if (data.status === 'busy') {
                throw new Error(data.error || 'Обновление уже выполняется.');
            }
            if (!data.installed && data.update_available) {
                setLlamaUpdate(data);
                pushSystemMessage(`Доступна другая сборка llama.cpp ${data.latest?.tag || ''}. Подтвердите установку ещё раз.`);
                return;
            }
            if (!data.installed && data.update_available === false) {
                appendLog(noLlamaUpdateMessage(data), 'success');
                setLlamaUpdate(data);
                pushSystemMessage(noLlamaUpdateMessage(data));
                return;
            }
            setLlamaUpdate(data);
            {
                appendLog(`llama.cpp ${latest} подготовлен к следующему запуску`, 'success');
                pushSystemMessage(`llama.cpp ${latest} установлен. Перезапустите Vera, чтобы применить новую версию.`);
                return;
            }
        } catch (error: any) {
            const message = error?.message || String(error);
            appendLog('Не удалось обновить llama.cpp', 'error', message);
            pushSystemMessage(`Не удалось обновить llama.cpp: ${message}`);
            window.alert(`Не удалось обновить llama.cpp:\n${message}`);
        } finally {
            llamaUpdateBusyRef.current = false;
            setLlamaUpdating(false);
        }
    }, [appendLog, llamaUpdate, llamaUpdating, pushSystemMessage]);
    const checkRustRuntimeRelease = useCallback(async () => {
        if (llamaUpdateBusyRef.current) return;
        if (llamaUpdate?.installed) {
            if (activeTaskId) {
                pushSystemMessage('Дождитесь завершения ответа перед перезапуском Vera.');
            } else if (ipcRenderer && window.confirm('Перезапустить Vera и применить обновление llama.cpp? Работающие терминалы будут закрыты.')) {
                ipcRenderer.send('restart-app');
            }
            return;
        }
        llamaUpdateBusyRef.current = true;
        setLlamaUpdating(true);
        try {
            const response = await veraFetch('/api/llama-update');
            const data: LlamaUpdateInfo = await response.json();
            if (!response.ok || data.status === 'error') throw new Error(data.error || `HTTP ${response.status}`);
            setLlamaUpdate(data);
            if (!data.update_available) {
                pushSystemMessage(noLlamaUpdateMessage(data));
            }
        } catch (error) {
            const message = error instanceof Error ? error.message : String(error);
            setLlamaUpdate(null);
            pushSystemMessage(`Не удалось проверить релиз llama.cpp. ${message}`);
        } finally {
            llamaUpdateBusyRef.current = false;
            setLlamaUpdating(false);
        }
    }, [activeTaskId, llamaUpdate?.installed, llamaUpdating, pushSystemMessage]);
    const closeStream = useCallback((key: string, taskId: string) => {
        streamDraftsRef.current.delete(key);
        if (!taskId) return;
        const closed = closedStreamsRef.current;
        closed.add(taskId);
        if (closed.size > 256) closed.delete(closed.values().next().value!);
    }, []);

    const flushChunkBatch = useCallback(() => {
        chunkFlushRafRef.current = null;
        if (!sessionHydratedRef.current) return;
        const sessionId = activeSessionIdRef.current;
        const drafts = [...streamDraftsRef.current.values()].filter(draft => draft.sessionId === sessionId);
        if (drafts.length) setMessages(previous => drafts.reduce((next, draft) =>
            mergeAssistantMessage(next, draft.message), previous));
    }, []);

    const clearStreamingResponse = useCallback(() => {
        ignoreLateChunksRef.current = true;
        if (chunkFlushRafRef.current != null) {
            window.cancelAnimationFrame(chunkFlushRafRef.current);
            chunkFlushRafRef.current = null;
        }
        setMessages(prev => prev.map(message => message.streaming ? { ...message, streaming: false } : message));
    }, []);

    const handleStop = useCallback(() => {
        const connection = agentRef.current;
        if (!activeTaskId || stoppingTasksRef.current.has(activeTaskId) || !connection?.connected) return;
        connection.send({ type: 'cancel', task_id: activeTaskId });
        stoppingTasksRef.current.add(activeTaskId);
        setChatTasks(prev => ({ ...prev, [activeTaskId]: { ...prev[activeTaskId], stopping: true } }));
        clearStreamingResponse();
        setActivityLabel(null);
    }, [activeTaskId, clearStreamingResponse]);

    const enqueueChunk = useCallback((chunk: any, taskId: string) => {
        if (taskId ? closedStreamsRef.current.has(taskId) || stoppingTasksRef.current.has(taskId) : ignoreLateChunksRef.current) return;
        const sessionId = chunk.session_id ?? activeSessionIdRef.current;
        const key = (sessionId ?? '') + '/' + taskId;
        const previous = streamDraftsRef.current.get(key)?.message;
        const text = String(chunk.text || '');
        const message: Message = {
            role: 'assistant',
            streamKey: key,
            streaming: true,
            text: (previous?.text || '') + (chunk.type === 'chat_chunk' ? text : ''),
            thoughts: (previous?.thoughts || '') + (chunk.type === 'thought_chunk' ? text : ''),
        };
        streamDraftsRef.current.set(key, { sessionId, message });
        if (sessionId === activeSessionIdRef.current && chunkFlushRafRef.current == null) {
            chunkFlushRafRef.current = window.requestAnimationFrame(flushChunkBatch);
        }
    }, [flushChunkBatch]);

    useEffect(() => {
        const browserRequests = new Map<string, AbortController>();
        return connectAgent(
            {
                onOpen: (connection) => {
                    agentRef.current = connection;
                    setAgentRuntime(null);
                    setIsConnected(prev => (prev ? prev : true));
                    agentReadyRef.current = false;
                    setIsAgentReady(false);
                    appendLog('Соединение с Vera установлено', 'success');
                    const selectedSession = activeSessionIdRef.current;
                    if (selectedSession) {
                        sessionLoadRef.current = null;
                        void selectSession(selectedSession).catch(error => {
                            appendLog('Не удалось восстановить историю после переподключения', 'error', String(error));
                        });
                    }
                },
                onError: () => {
                    setIsConnected(prev => (prev ? false : prev));
                    agentReadyRef.current = false;
                    setIsAgentReady(false);
                    appendLog('Ошибка соединения с сервером', 'error');
                },
                onClose: () => {
                    voiceStartRef.current = false;
                    setVoiceStarting(false);
                    for (const request of browserRequests.values()) request.abort();
                    browserRequests.clear();
                    setIsConnected(prev => (prev ? false : prev));
                    agentReadyRef.current = false;
                    setIsAgentReady(false);
                    setChatTasks({});
                    streamDraftsRef.current.clear();
                    closedStreamsRef.current.clear();
                    stoppingTasksRef.current.clear();
                    runningTaskRef.current = null;
                    setStatus('idle');
                    clearStreamingResponse();
                    appendLog('Соединение потеряно. Переподключаюсь...', 'error');
                },
                onMessage: (data) => {
                    try {

                        const taskId = typeof data.task_id === 'string' ? data.task_id : '';
                        if (data.type === 'voice_session' && typeof data.session_id === 'string') {
                            if (!activeSessionIdRef.current) void selectSession(data.session_id).catch(error => {
                                appendLog('Не удалось открыть сессию голосового запроса', 'error', String(error));
                            });
                            return;
                        }
                        if (data.type === 'reminder_due' && typeof data.message === 'string') {
                            setReminderNotice({ timer: data.timer === true, background: String(data.reminder_id).startsWith('background-'), message: data.message });
                            return;
                        }
                        if (data.type === 'browser_cancel') {
                            browserRequests.get(data.request_id)?.abort();
                            return;
                        }
                        if (data.type === 'browser_request' && ipcRenderer) {
                            const request = data as BrowserRequest;
                            const connection = agentRef.current;
                            if (!connection || browserRequests.has(request.request_id)) return;
                            const signal = new AbortController();
                            browserRequests.set(request.request_id, signal);
                            const current = () => connection === agentRef.current && connection.connected
                                && request.session_id === activeSessionIdRef.current && !stoppingTasksRef.current.has(taskId);
                            void (async () => {
                                let reply: { code: string; error?: string } = { code: 'unavailable', error: 'Переключитесь на чат, который использует браузер.' };
                                try {
                                    if (current()) {
                                        const { executeBrowserRequest } = await import('./services/browser');
                                        if (current()) {
                                            reply = await executeBrowserRequest(request, signal.signal, () => {
                                                setWorkspacePanelMode('browser');
                                                setWorkspacePanelOpen(true);
                                            });
                                        }
                                    }
                                } catch (error) {
                                    reply = { code: 'error', error: String(error).slice(0, 200) };
                                } finally {
                                    browserRequests.delete(request.request_id);
                                }
                                if (connection === agentRef.current && connection.connected) {
                                    connection.send({ type: 'browser_reply', request_id: request.request_id, reply });
                                }
                            })();
                            return;
                        }
                        const cancellationRejected = data.type === 'cancel_rejected';
                        if (taskId && (cancellationRejected || (data.type === 'task_status' && data.session_id))) {
                            const taskFinished = cancellationRejected || ['completed', 'failed', 'cancelled'].includes(data.state);
                            if (taskFinished) {
                                stoppingTasksRef.current.delete(taskId);
                                setChatTasks(prev => {
                                    if (!prev[taskId]) return prev;
                                    const next = { ...prev };
                                    delete next[taskId];
                                    return next;
                                });
                                if (!cancellationRejected) bumpSessionsRevision();
                            } else if (data.state === 'queued' || data.state === 'running') {
                                setChatTasks(prev => prev[taskId] ? prev : {
                                    ...prev, [taskId]: { sessionId: data.session_id },
                                });
                            }
                        }
                        if (data.type === 'chat_chunk' || data.type === 'thought_chunk') {
                            enqueueChunk(data, taskId);
                            return;
                        }
                        const sessionId = data.session_id ?? activeSessionIdRef.current;
                        const streamKey = (sessionId ?? '') + '/' + taskId;
                        if (data.type === 'chat' && data.role === 'assistant') {
                            if (stoppingTasksRef.current.has(taskId) || (taskId && closedStreamsRef.current.has(taskId))) return;
                            const draft = streamDraftsRef.current.get(streamKey)?.message;
                            closeStream(streamKey, taskId);
                            if (sessionId !== activeSessionIdRef.current) return;
                            ignoreLateChunksRef.current = true;
                            const metadata = readAssistantMetadata(data.metadata);
                            const answer: Message = {
                                role: 'assistant',
                                ...metadata,
                                text: data.text,
                                storedId: data.message_id,
                                streamKey,
                                thoughts: metadata.thoughts ?? draft?.thoughts,
                            };
                            const load = sessionLoadRef.current;
                            if (!sessionHydratedRef.current && load && load.sessionId === sessionId) load.answers.push(answer);
                            else setMessages(previous => mergeAssistantMessage(previous, answer));
                            if (sessionId && Number.isSafeInteger(data.message_id)) {
                                agentRef.current?.send({
                                    type: 'voice_play', session_id: sessionId, message_id: data.message_id,
                                });
                            }
                            return;
                        }
                        if (data.type === 'task_status' && ['completed', 'cancelled', 'failed'].includes(data.state)) {
                            closeStream(streamKey, taskId);
                            if (sessionId === activeSessionIdRef.current) {
                                setMessages(previous => previous.map(message => message.streaming && message.streamKey === streamKey
                                    ? { ...message, streaming: false } : message));
                            }
                        }
                        if (cancellationRejected || (data.session_id && data.session_id !== activeSessionIdRef.current)) return;
                        if (data.type !== 'task_status' && stoppingTasksRef.current.has(taskId)
                            && (data.type === 'chat_chunk' || data.type === 'thought_chunk'
                                || (data.type === 'chat' && data.role === 'assistant'))) return;
                        if (data.type === 'state') {
                            setStatus(prev => (prev === data.value ? prev : data.value));
                            if (data.value !== 'thinking') {
                                setActivityLabel(null);
                            }
                            const stateLabels: Record<string, string> = {
                                thinking: 'Думает',
                                speaking: 'Озвучивает ответ',
                                listening: 'Готова к следующей задаче',
                                idle: 'Ожидает задачу',
                            };
                            appendLog(stateLabels[data.value] || `Состояние: ${data.value}`);
                            return;
                        }
                        if (data.type === 'agent_status') {
                            const ready = Boolean(data.ready);
                            const components = data.components as AgentRuntimeState['components'] | undefined;
                            const runtime: AgentRuntimeState | null = components ? {
                                ready,
                                mode: data.mode === 'full' || data.mode === 'text_only' ? data.mode : 'starting',
                                components,
                                voiceActive: data.voice_active === true,
                                voiceBackground: data.voice_background === true,
                                voiceWaitingForName: data.voice_waiting_for_name === true,
                            } : null;
                            if ((data.voice_active || components?.audio.status === 'error'
                                || components?.stt.status === 'error')) {
                                voiceStartRef.current = false;
                                setVoiceStarting(false);
                            }
                            const becameReady = ready && !agentReadyRef.current;
                            agentReadyRef.current = ready;
                            setIsAgentReady(ready);
                            setAgentRuntime(runtime);
                            const modelError = components?.llm.status === 'error'
                                ? components.llm.error || 'Не удалось запустить модель.'
                                : null;
                            if (modelError && modelError !== lastModelErrorRef.current) {
                                appendLog('Ошибка запуска модели', 'error', modelError);
                            }
                            lastModelErrorRef.current = modelError;
                            if (becameReady) {
                                appendLog('Vera готова принимать текстовые запросы', 'success');
                            }
                            if (runtime) {
                                const warnings = ([runtime.components.stt.error, runtime.components.audio.error, runtime.components.tts.error])
                                    .filter((warning): warning is string => Boolean(warning));
                                for (const warning of new Set(warnings)) {
                                    if (!lastVoiceWarningsRef.current.includes(warning)) {
                                        appendLog('Ошибка голосового компонента', 'error', warning);
                                        pushSystemMessage(warning);
                                    }
                                }
                                lastVoiceWarningsRef.current = warnings;
                            }
                            return;
                        }
                        if (data.type === 'voice_notice') {
                            voiceStartRef.current = false;
                            setVoiceStarting(false);
                            if (typeof data.text === 'string') pushSystemMessage(data.text);
                            return;
                        }
                        if (data.type === 'runtime_info') {
                            const modelName = String(data.model_name || '').trim();
                            if (modelName && modelName !== 'Unknown model') {
                                localStorage.setItem(RUNTIME_MODEL_STORAGE_KEY, modelName);
                                setRuntimeInfo({
                                    version: String(data.version || appVersion),
                                    model_name: modelName,
                                    model_path: typeof data.model_path === 'string' ? data.model_path : undefined,
                                    llama_cpp: data.llama_cpp,
                                });
                            }
                            return;
                        }
                        if (data.type === 'task_status') {
                            if (data.state === 'running') {
                                runningTaskRef.current = taskId || null;
                                if (!stoppingTasksRef.current.has(taskId)) ignoreLateChunksRef.current = false;
                            }
                            const taskLabels: Record<string, string> = {
                                queued: 'Задача добавлена в очередь',
                                running: 'Задача запущена',
                                completed: 'Задача завершена',
                                failed: 'Задача завершилась с ошибкой',
                                cancelled: 'Задача остановлена',
                            };
                            appendLog(
                                taskLabels[data.state] || `Задача: ${data.state}`,
                                data.state === 'failed' ? 'error' : data.state === 'completed' ? 'success' : 'info',
                                data.reason ? String(data.reason) : undefined,
                            );
                            if (['completed', 'failed', 'cancelled'].includes(data.state)
                                && (!runningTaskRef.current || runningTaskRef.current === taskId)) {
                                if (data.state === 'cancelled') clearStreamingResponse();
                                if (data.state !== 'completed') setStatus('idle');
                                runningTaskRef.current = null;
                                setActivityLabel(null);
                            }
                            if (data.state === 'failed' && data.reason) {
                                pushSystemMessage(`Задача завершилась с ошибкой: ${data.reason}`);
                            }
                            return;
                        }
                        if (data.type === 'action_explain') {
                            appendLog(String(data.text || data.message || 'Выполняется действие'));
                            return;
                        }
                        if (data.type === 'attachment_notice') {
                            appendLog('Обработка изображения', 'info', String(data.message || ''));
                            return;
                        }
                        if (data.type === 'workspace_created') {
                            if (typeof data.path === 'string' && data.session_id === activeSessionIdRef.current
                                && localStorage.getItem(WORKSPACE_DIRECTORY_STORAGE_KEY) === (data.previous || null)) {
                                localStorage.setItem(WORKSPACE_DIRECTORY_STORAGE_KEY, data.path);
                                window.dispatchEvent(new Event('vera-workspace-directory-changed'));
                            }
                            return;
                        }
                        if (data.type === 'task_plan') {
                            setTaskPlan(data.plan ?? null);
                            return;
                        }
                        if (data.type === 'tool_result') {
                            setActivityLabel(data.name === 'bash' && Number.isInteger(data.step)
                                ? `Анализирует результат · шаг ${data.step}`
                                : null);
                            const outcome = data.outcome || data.status;
                            if (outcome === 'ok' && ['project_write', 'project_mkdir'].includes(data.name)) {
                                window.dispatchEvent(new Event('vera-workspace-files-changed'));
                            }
                            const labels: Record<string, string> = {
                                ok: 'готово', error: 'ошибка', partial: 'выполнено частично',
                                needs_input: 'нужно уточнение', cancelled: 'отменено',
                            };
                            appendLog(
                                `${data.name}: ${labels[outcome] || 'ошибка'}`,
                                outcome === 'ok' ? 'success' : outcome === 'error' ? 'error' : 'info',
                                data.result ? String(data.result) : undefined,
                            );
                            return;
                        }

                        if (data.type === 'chat') {
                            const pendingText = data.text || (data.metadata?.file_name) || '';
                            if (data.role === 'user' && !(taskId.startsWith('voice-'))
                                && pendingUserMsgs.current.has(pendingText)) {
                                pendingUserMsgs.current.delete(pendingText);
                                return;
                            }
                            setMessages(prev => [...prev, {
                                role: data.role, text: data.text,
                                file: typeof data.metadata?.file_name === 'string' ? data.metadata.file_name : undefined,
                                fileSize: typeof data.metadata?.file_size === 'number' ? data.metadata.file_size : undefined,
                                imageAttachment: readAttachmentRef(sessionId, data.metadata),
                            }]);
                            return;
                        }
                        if (data.type === 'skill_loaded') {
                            const label = 'Навык подключён · ' + String(data.title || data.name);
                            setActivityLabel(label);
                            appendLog(label, 'info');
                            return;
                        }
                        if (data.type === 'tool_call') {
                            const label = data.name === 'bash' && Number.isInteger(data.step)
                                ? `Bash · шаг ${data.step}`
                                : getToolActivityLabel(String(data.name || 'tool'));
                            setActivityLabel(label);
                            const args = data.args && Object.keys(data.args).length
                                ? JSON.stringify(data.args, null, 2)
                                : undefined;
                            appendLog(`Запуск инструмента: ${data.name}`, 'info', args);
                        }
                    } catch (e) { }
                },
            },
            2000,
        );
    }, [appendLog, clearStreamingResponse, closeStream, enqueueChunk, pushSystemMessage, selectSession]);

    useEffect(() => {
        if (!isConnected || !isSessionHydrated) return;
        const syncVoiceTarget = () => {
            agentRef.current?.send({ type: 'voice_target', session_id: activeSessionIdRef.current });
        };
        syncVoiceTarget();
        window.addEventListener('vera-workspace-directory-changed', syncVoiceTarget);
        return () => window.removeEventListener('vera-workspace-directory-changed', syncVoiceTarget);
    }, [activeSessionId, isConnected, isSessionHydrated]);

    useLayoutEffect(() => {
        const pane = messagesPaneRef.current;
        const previous = prependScrollRef.current;
        if (pane && previous) {
            pane.scrollTop = previous.top + pane.scrollHeight - previous.height;
            prependScrollRef.current = null;
        }
    }, [messages, renderWindow]);

    useEffect(() => {
        if (skipAutoScrollRef.current) {
            skipAutoScrollRef.current = false;
            return;
        }
        messagesEndRef.current?.scrollIntoView({ behavior: reduceMotion ? 'auto' : 'smooth' });
    }, [messages, reduceMotion]);

    useEffect(() => {
        setRenderWindow(120);
    }, []);

    useEffect(() => {
        return () => {
            if (chunkFlushRafRef.current != null) {
                window.cancelAnimationFrame(chunkFlushRafRef.current);
                chunkFlushRafRef.current = null;
            }
            streamDraftsRef.current.clear();
        };
    }, []);

    const handleSend = useCallback(async (e: React.FormEvent, planCommand?: '/продолжить' | '/забыть-план') => {
        e.preventDefault();
        const connection = agentRef.current;
        if (planCommand && (input || attachedFile || activeTaskId)) return;
        if (sendInProgressRef.current || !composerAvailable || (!planCommand && !input.trim() && !attachedFile) || !connection?.connected) return;
        sendInProgressRef.current = true;
        const selection = sessionLoadGenerationRef.current;
        try {
            setActivityLabel(null);
            try {
                if (activeSessionIdRef.current && !sessionHydratedRef.current) await reconcileActiveSession();
            } catch (error) {
                const detail = error instanceof Error ? error.message : String(error);
                appendLog('Не удалось загрузить историю сессии', 'error', detail);
                pushSystemMessage('Не удалось загрузить предыдущий диалог. Сообщение не отправлено.');
                return;
            }
            let fullText = planCommand || input.trim();
            let attachmentId = '';
            let imagePreviewDataUrl = '';
            const selectedFile = attachedFile;

            if (selectedFile) {
                try {
                    const formData = new FormData();
                    formData.append('file', selectedFile);
                    const res = await veraFetch('/api/upload', {
                        method: 'POST',
                        body: formData
                    });
                    const data = await res.json();
                    if (!res.ok) {
                        throw new Error(String(data.message || data.error || `HTTP ${res.status}`));
                    }
                    attachmentId = String(data.attachment_id || '');
                    if (data.kind === 'image') {
                        imagePreviewDataUrl = String(data.image_preview_data_url || '');
                    }
                } catch (err) {
                    const detail = err instanceof Error ? err.message : String(err);
                    appendLog('Не удалось прочитать вложение', 'error', detail);
                    pushSystemMessage(`Не удалось прочитать «${selectedFile.name}»: ${detail}`);
                    return;
                }
            }

            if (selection !== sessionLoadGenerationRef.current || connection !== agentRef.current || !connection.connected) return;
            let targetSessionId = activeSessionIdRef.current;
            if (!targetSessionId) {
                const created = await startNewSession(selection, false);
                if (!created) return;
                targetSessionId = created.id;
            }
            if (!sessionHydratedRef.current || hydratedSessionIdRef.current !== targetSessionId) {
                pushSystemMessage('История диалога ещё загружается. Повторите отправку через несколько секунд.');
                return;
            }
            if (connection !== agentRef.current || !connection.connected) return;

            if (!runningTaskRef.current) ignoreLateChunksRef.current = false;

            const userMsg: Message = {
                role: 'user',
                text: fullText,
                file: selectedFile?.name,
                fileSize: selectedFile?.size,
                imagePreview: imagePreviewDataUrl || undefined,
                imageAttachment: imagePreviewDataUrl && attachmentId
                    ? { sessionId: targetSessionId, attachmentId } : undefined,
            };
            setMessages(prev => [...prev, userMsg]);
            pendingUserMsgs.current.add(fullText || (selectedFile ? selectedFile.name : ''));

            const payload = {
                type: 'command',
                session_id: targetSessionId,
                text: fullText,
                attachment_id: attachmentId || null,
                thinking_level: thinkingLevel,
                task_id: `ui-${Date.now()}-${Math.floor(Math.random() * 100000)}`,
            };

            connection.send(payload);
            if (selectedFile) {
                setAttachedFile(current => current === selectedFile ? null : current);
                if (fileInputRef.current) fileInputRef.current.value = '';
            }
            {
                setChatTasks(prev => ({ ...prev, [payload.task_id]: { sessionId: targetSessionId } }));
            }
            appendLog('Запрос отправлен', 'info', fullText || selectedFile?.name);
            setInput('');
        } catch (error) {
            const detail = error instanceof Error ? error.message : String(error);
            appendLog('Не удалось отправить сообщение', 'error', detail);
            pushSystemMessage('Не удалось отправить сообщение. Попробуйте ещё раз.');
        } finally {
            sendInProgressRef.current = false;
        }
    }, [appendLog, input, activeTaskId, attachedFile, thinkingLevel, composerAvailable, pushSystemMessage, reconcileActiveSession, startNewSession]);

    const handleFileSelect = useCallback((e: React.ChangeEvent<HTMLInputElement>) => {
        const file = e.target.files?.[0];
        if (file) setAttachedFile(file);
    }, []);

    const handleRemoveFile = useCallback(() => {
        setAttachedFile(null);
        if (fileInputRef.current) fileInputRef.current.value = '';
        composerInputRef.current?.focus({ preventScroll: true });
    }, []);

    const toggleVoice = useCallback(async () => {
        const connection = agentRef.current;
        if (voiceStartRef.current || !connection || !connection.connected) return;
        if (agentRuntime?.voiceBackground) {
            try {
                const response = await veraFetch('/api/config', {
                    method: 'POST', headers: { 'Content-Type': 'application/json' },
                    body: JSON.stringify({ model: {}, audio: { wake_enabled: false } }),
                });
                if (!response.ok) throw new Error((await response.json()).error);
            } catch (error) {
                pushSystemMessage(error instanceof Error ? error.message : String(error));
            }
            return;
        }
        if (agentRuntime?.voiceActive) {
            stopVoice();
            return;
        }
        if (!agentReadyRef.current || !sessionHydratedRef.current) return;
        voiceStartRef.current = true;
        setVoiceStarting(true);
        let sent = false;
        try {
            const existing = activeSessionIdRef.current;
            const session = existing ?? (await startNewSession(sessionLoadGenerationRef.current, false))?.id;
            if (session && session === activeSessionIdRef.current
                && connection === agentRef.current && connection.connected) {
                connection.send({ type: 'voice_start', session_id: session });
                sent = true;
            }
        } catch (error) {
            pushSystemMessage(error instanceof Error ? error.message : String(error));
        } finally {
            if (!sent) {
                voiceStartRef.current = false;
                setVoiceStarting(false);
            }
        }
    }, [agentRuntime?.voiceActive, agentRuntime?.voiceBackground, pushSystemMessage, startNewSession, stopVoice]);

    const micActive = agentRuntime?.voiceActive === true;
    useEffect(() => {
        if (!ipcRenderer) return;
        let active = true;
        const apply = (actions: string[]) => {
            if (!active) return;
            for (const action of actions) {
                if (action === 'new-chat') resetToEmptyChat(true);
                if (action === 'microphone') setMiniMicRequest(Date.now());
            }
        };
        const onActions = (_: unknown, snapshot: string[] | null) => {
            if (Array.isArray(snapshot)) apply(snapshot);
            else void ipcRenderer.invoke<string[]>('take-widget-actions').then(apply).catch(console.error);
        };
        ipcRenderer.on('mini-actions-ready', onActions);
        return () => {
            active = false;
            ipcRenderer.removeListener('mini-actions-ready', onActions);
        };
    }, [ipcRenderer, resetToEmptyChat]);

    useEffect(() => {
        if (miniMicRequest === null) return;
        if (Date.now() - miniMicRequest > 5000) {
            setMiniMicRequest(null);
        } else if ((micActive || (isAgentReady && isSessionHydrated)) && agentRef.current?.connected) {
            setMiniMicRequest(null);
            void toggleVoice();
        } else {
            const timer = window.setTimeout(() => setMiniMicRequest(null), 5000 - (Date.now() - miniMicRequest));
            return () => clearTimeout(timer);
        }
    }, [miniMicRequest, micActive, isAgentReady, isSessionHydrated, toggleVoice]);

    const speechActive = (agentRuntime?.components.tts.status === 'starting'
        || agentRuntime?.components.tts.status === 'ready');
    const micLabel = (agentRuntime?.voiceBackground ? 'Выключить фоновую активацию' : micActive ? 'Остановить голосовой ввод' : 'Включить голосовой ввод');

    const imageMenu = <ImageContextMenu menu={imageContextMenu} onClose={() => setImageContextMenu(null)} />;

    return (
        <div
            className="vera-shell vera-workspace-shell relative w-full h-full overflow-hidden"
        >
            <AnimatePresence>
                <SettingsModal
                    pendingLlama={llamaUpdate?.installed ? llamaUpdate.latest?.tag : undefined}
                    isOpen={isSettingsOpen}
                    onClose={() => setIsSettingsOpen(false)}
                    currentThemeId={currentThemeId}
                    onThemeChange={onThemeChange}
                    initialSection={settingsInitialSection}
                />
            </AnimatePresence>
            {previewImage ? (
                <ImagePreviewOverlay image={previewImage} onClose={closeImagePreview} onImageContextMenu={openImageContextMenu}>
                    {imageMenu}
                </ImagePreviewOverlay>
            ) : imageMenu}

            <div className="vera-workspace-layout">
            {sessionsPanelOpen && (
                <SessionPanelWindow
                    onHide={() => setSessionsPanelOpen(false)}
                    onTitle={setSessionTitle}
                    onSettings={() => openSettingsSection('voice')}
                    settingsDisabled={!isConnected}
                    veraFetch={veraFetch}
                    onSkills={() => {
                        hideCompactSidebar();
                        setProjectsOpen(false);
                        setNotesOpen(false);
                        setSkillsOpen(true);
                    }}
                    onProjects={() => {
                        hideCompactSidebar();
                        setSkillsOpen(false);
                        setNotesOpen(false);
                        setProjectsOpen(true);
                    }}
                    onNotes={() => {
                        hideCompactSidebar();
                        setSkillsOpen(false);
                        setProjectsOpen(false);
                        setNotesOpen(true);
                    }}
                    onSessionOpen={() => {
                        hideCompactSidebar();
                        setProjectsOpen(false);
                        setSkillsOpen(false);
                        setNotesOpen(false);
                    }}
                    activeSection={skillsOpen ? 'skills' : projectsOpen ? 'projects' : notesOpen ? 'notes' : null}
                />
            )}
            <main
                className={`vera-workspace-main${messages.length === 0 && isSessionHydrated && composerAvailable && !logsOpen && !activeTaskId && !attachedFile ? ' is-welcome' : ''}`}
                onDragEnter={handleDragEnter}
                onDragOver={handleDragOver}
                onDragLeave={handleDragLeave}
                onDrop={handleFileDrop}
            >
            <AnimatePresence>
                {isDraggingFile && (
                    <motion.div
                        className="file-drop-overlay no-drag-region"
                        initial={{ opacity: 0 }}
                        animate={{ opacity: 1 }}
                        exit={{ opacity: 0 }}
                    >
                        <div className="file-drop-frame">
                            <div className="file-drop-copy">
                                <UploadCloud size={19} />
                                <span>Перетащите файл, чтобы прикрепить</span>
                            </div>
                        </div>
                    </motion.div>
                )}
            </AnimatePresence>
            <div className="vera-workspace-topbar drag-region">
                {!sessionsPanelOpen && (
                    <button className="vera-workspace-icon-button no-drag-region" title="Показать сессии"
                        aria-label="Показать сессии" onClick={() => setSessionsPanelOpen(true)}>
                        <PanelLeft size={17} />
                    </button>
                )}
                <div className="conversation-title">
                    {workspaceName && messages.length > 0 && <small>{workspaceName}</small>}
                    <strong>{notesOpen ? 'Заметки' : skillsOpen ? 'Навыки' : projectsOpen ? 'Проекты'
                        : activeSessionId && messages.length ? (sessionTitle?.id === activeSessionId ? sessionTitle.title : messages[0]?.role === 'user' && messages[0].text.slice(0, 100)) || 'Диалог' : 'Новая сессия'}</strong>
                </div>
                <div className="vera-workspace-window-actions no-drag-region">
                    <button
                        onClick={() => setWorkspacePanelOpen(value => !value)}
                        className={workspacePanelOpen ? 'active' : ''}
                        title={workspacePanelOpen ? 'Скрыть рабочую панель' : 'Показать рабочую панель'}
                        aria-expanded={workspacePanelOpen}
                    >
                        <PanelRight size={17} />
                    </button>
                    {!sessionsPanelOpen && <button
                        onClick={() => openSettingsSection('voice')}
                        title="Настройки"
                        aria-label="Настройки"
                        disabled={!isConnected}
                    >
                        <Settings size={17} />
                    </button>}
                    <button onClick={handleMinimize} title="Свернуть" aria-label="Свернуть"><Minus size={18} /></button>
                    <button onClick={handleToggleFullscreen} title={isMaximized ? "Восстановить" : "Развернуть"} aria-label={isMaximized ? "Восстановить" : "Развернуть"}>
                        {isMaximized ? <Minimize2 size={16} /> : <Maximize2 size={16} />}
                    </button>
                    <button onClick={handleQuitApp} title="Закрыть приложение" aria-label="Закрыть приложение"><X size={18} /></button>
                </div>
            </div>
            <AnimatePresence>
                {!composerAvailable && (
                    <motion.div
                        key="agent-connection"
                        className="agent-connection-overlay no-drag-region"
                        initial={{ opacity: 0 }}
                        animate={{ opacity: 1 }}
                        exit={{ opacity: 0 }}
                        transition={{ duration: reduceMotion ? 0 : 0.18 }}
                        aria-busy={!startupFailure}
                    >
                        {startupFailure ? (
                            <div className="agent-connection-error">
                                <p role="alert">{startupFailure}</p>
                                {isConnected && (
                                    <button type="button" onClick={() => openSettingsSection('model')}>Настройки модели</button>
                                )}
                            </div>
                        ) : (
                            <div className="agent-connection-label" role="status">
                                <span>Соединение</span>
                                <span className="agent-connection-dots" aria-hidden="true" />
                            </div>
                        )}
                    </motion.div>
                )}
            </AnimatePresence>
            {projectsOpen && <ProjectsView onClose={() => setProjectsOpen(false)} />}
            {skillsOpen && <SkillsView onClose={() => setSkillsOpen(false)} />}
            {notesOpen && <Suspense fallback={<div className="workspace-panel-error">Загрузка заметок...</div>}><NotesView /></Suspense>}
            <div ref={messagesPaneRef} className="vera-workspace-messages no-drag-region">
                {!isSessionHydrated && (
                    <div className="vera-workspace-message-row flex justify-start" aria-live="polite" aria-busy="true">
                        <div className={`thinking-status ${reduceMotion ? '' : 'is-animated'}`}>Загружаю диалог</div>
                    </div>
                )}

                {(messages.length > visibleMessages.length || hasMoreHistory) && (
                    <div className="flex justify-center">
                        <button
                            onClick={() => {
                                if (messages.length > visibleMessages.length) {
                                    setRenderWindow(prev => Math.min(messages.length, prev + 120));
                                } else {
                                    void loadOlderMessages();
                                }
                            }}
                            disabled={loadingOlder}
                            className={`text-[12px] px-3 py-1 rounded-md border ${isLightMode
                                ? 'bg-white border-gray-300 text-gray-600 hover:bg-gray-50'
                                : 'bg-white/5 border-white/15 text-white/70 hover:bg-white/10'
                                }`}
                        >
                            {loadingOlder ? 'Загружаю...' : 'Показать ранние сообщения'}
                        </button>
                    </div>
                )}

                <AnimatePresence initial={false}>
                    {visibleMessages.map((msg, idx) => {
                        const absoluteIdx = messages.length - visibleMessages.length + idx;
                        const rowId = `${absoluteIdx}-${msg.role}`;
                        return (
                            <MessageRow
                                key={rowId}
                                msg={msg}
                                isLightMode={isLightMode}
                                onImageOpen={handleImageOpen}
                                onImageContextMenu={openImageContextMenu}
                            />
                        );
                    })}
                    {isStopping && (
                        <div className="vera-workspace-message-row thinking-status" role="status">Останавливаю ответ…</div>
                    )}
                    {!isStopping && (status === 'thinking' || (activeTaskId && activityLabel)) && (!hasActiveStreamingMessage || activityLabel) && (
                        <motion.div initial={reduceMotion ? false : { opacity: 0 }} animate={{ opacity: 1 }} className="vera-workspace-message-row flex justify-start">
                            <div className={`thinking-status ${reduceMotion ? '' : 'is-animated'}`}>
                                {activityLabel || 'Думает'}
                            </div>
                        </motion.div>
                    )}
                </AnimatePresence>
                <div ref={messagesEndRef} />
            </div>

            {(composerAvailable || logsOpen) && (
            <div className={`vera-workspace-composer-wrap${composerAvailable ? '' : ' logs-before-ready'}`}>
                <AnimatePresence initial={false}>
                    {logsOpen && (
                        <motion.div
                            className="vera-workspace-log-panel"
                            initial={reduceMotion ? false : { opacity: 0, y: 8, height: 0 }}
                            animate={{ opacity: 1, y: 0, height: 210 }}
                            exit={{ opacity: 0, y: 8, height: 0 }}
                        >
                            <div className="vera-workspace-log-header">
                                <span>Логи</span>
                                <button type="button" onClick={() => setLogs([])}>Очистить</button>
                            </div>
                            <div className="vera-workspace-log-list">
                                {logs.length === 0 && <div className="vera-workspace-log-empty">Событий пока нет</div>}
                                {logs.map(entry => (
                                    <div key={entry.id} className={`vera-workspace-log-entry ${entry.level}`}>
                                        <time>{entry.time}</time>
                                        <div>
                                            <div className="vera-workspace-log-message">{entry.text}</div>
                                            {entry.detail && <pre>{entry.detail}</pre>}
                                        </div>
                                    </div>
                                ))}
                                <div ref={logsEndRef} />
                            </div>
                        </motion.div>
                    )}
                </AnimatePresence>
                {composerAvailable && taskPlan && (
                    <div className="vera-task-plan">
                        <details onKeyDown={e => {
                            if (e.key === 'Escape' && e.currentTarget.open) {
                                e.stopPropagation();
                                e.currentTarget.open = false;
                                e.currentTarget.querySelector('summary')?.focus();
                            }
                        }}>
                            <summary>План задачи · {taskPlan.steps.filter(s => s.done).length} из {taskPlan.steps.length}</summary>
                            <div className="vera-task-plan-body">
                                <p>{taskPlan.goal}</p>
                                {taskPlan.steps.map((s, i) => <div key={i}>{s.done ? '✓' : '○'} {s.title}</div>)}
                                {!activeTaskId && !taskPlan.resume && <p>Проверьте результат команды вручную. Автоповтор отключён.</p>}
                                {!activeTaskId && <button type="button" disabled={!!input || !!attachedFile}
                                    onClick={e => void handleSend(e, '/забыть-план')}>Удалить план</button>}
                            </div>
                        </details>
                        {!activeTaskId && taskPlan.resume && <button type="button" className="vera-plan-resume"
                            disabled={!!input || !!attachedFile} onClick={e => void handleSend(e, '/продолжить')}>Продолжить</button>}
                    </div>
                )}
                {composerAvailable && <>
                {attachedFile && !attachmentPreviewUrl && (
                    <div className="attachment-preview-wrap">
                        <div className="attachment-card">
                            <div className="attachment-icon">
                                <FileText size={18} />
                            </div>
                            <div className="attachment-body">
                                <div className="attachment-name" title={attachedFile.name}>{attachedFile.name}</div>
                                <div className="attachment-meta-line">
                                    <span className="attachment-badge">{getFileExtension(attachedFile.name)}</span>
                                    <span>{formatFileSize(attachedFile.size)}</span>
                                </div>
                            </div>
                            <button
                                type="button"
                                onClick={handleRemoveFile}
                                className="attachment-remove"
                                title="Убрать файл"
                                aria-label="Убрать файл"
                            >
                                <X size={14} />
                            </button>
                        </div>
                    </div>
                )}

                {/* Hidden file input */}
                <input
                    ref={fileInputRef}
                    type="file"
                    accept={'.png,.jpg,.jpeg,.webp,.bmp,.tif,.tiff,.docx,.doc,.txt,.md,.py,.pdf,.xlsx,.pptx,.json,.csv,.xml,.html,.css,.js,.log'}
                    onChange={handleFileSelect}
                    className="hidden"
                />

                {messages.length === 0 && (
                    <div className="conversation-welcome">
                        <h1><VeraWordmark welcome /></h1>
                        {ipcRenderer && <button type="button" className="welcome-directory"
                            onClick={chooseDirectory} title={workspacePath || 'Выбрать рабочую папку'}>
                            <Folder size={15} />
                            {workspacePath ? <>Работа в <strong>{workspaceName}</strong></> : 'Выбрать рабочую папку'}
                            <ChevronDown size={14} />
                        </button>}
                    </div>
                )}
                <form onSubmit={handleSend} className="vera-workspace-composer">
                    {skillMenuOpen && (
                        <div className="composer-skill-menu" id={skillListId} role="listbox" aria-label="Навыки Vera">
                            {skillMatches.map((skill, index) => (
                                <button key={skill.name} id={skillListId + '-' + index} type="button"
                                    role="option" aria-selected={index === selectedSkillIndex} tabIndex={-1}
                                    onMouseDown={event => event.preventDefault()} onClick={() => chooseSkill(skill)}>
                                    <SkillGlyph name={skill.name} size={16} />
                                    <span>
                                        <span className="composer-skill-heading">
                                            <strong>{skill.title}</strong><small>@{skill.name}</small>
                                        </span>
                                        {skill.description && <span className="composer-skill-description" title={skill.description}>{skill.description}</span>}
                                    </span>
                                </button>
                            ))}
                            {!skillMatches.length && <div role="status" className="composer-skill-empty">
                                {skillCatalogError ? 'Не удалось загрузить навыки' : skillCatalog ? 'Навыки не найдены' : 'Загружаем навыки…'}
                            </div>}
                        </div>
                    )}
                    {attachedFile && attachmentPreviewUrl && (
                        <div className="composer-image-attachment">
                            <button type="button" className="composer-image-open" title={attachedFile.name}
                                aria-label="Открыть прикреплённое изображение" onClick={() => handleImageOpen(attachmentPreviewUrl, attachedFile.name)}>
                                <img src={attachmentPreviewUrl} alt="" onError={() => setDraftImage(null)} />
                            </button>
                            <button type="button" className="composer-image-remove" onClick={handleRemoveFile}
                                title="Убрать изображение" aria-label="Убрать изображение">
                                <X size={12} />
                            </button>
                        </div>
                    )}
                    <div className="vera-workspace-composer-row">
                        <button
                            type="button"
                            onClick={() => fileInputRef.current?.click()}
                            className={`vera-workspace-composer-tool ${attachedFile ? 'active' : ''}`}
                            disabled={!isSessionHydrated}
                            title="Прикрепить файл"
                            aria-label="Прикрепить файл"
                        >
                            <Plus size={18} />
                        </button>

                        <input
                            ref={composerInputRef}
                            type="text"
                            value={input}
                            onChange={(event) => {
                                setInput(event.currentTarget.value);
                                setMentionCaret(event.currentTarget.selectionStart);
                                setSkillIndex(0);
                            }}
                            onClick={event => setMentionCaret(event.currentTarget.selectionStart)}
                            onBlur={() => setMentionCaret(null)}
                            onKeyUp={event => {
                                if (['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) {
                                    setMentionCaret(event.currentTarget.selectionStart);
                                }
                            }}
                            onKeyDown={event => {
                                if (!skillMenuOpen || event.nativeEvent.isComposing) return;
                                if (event.key === 'Escape') {
                                    event.preventDefault();
                                    event.stopPropagation();
                                    setMentionCaret(null);
                                } else if (skillMatches.length && (event.key === 'ArrowDown' || event.key === 'ArrowUp')) {
                                    event.preventDefault();
                                    const step = event.key === 'ArrowDown' ? 1 : -1;
                                    setSkillIndex((selectedSkillIndex + step + skillMatches.length) % skillMatches.length);
                                } else if (skillMatches.length && (event.key === 'Enter' || event.key === 'Tab')) {
                                    event.preventDefault();
                                    chooseSkill(skillMatches[selectedSkillIndex]);
                                }
                            }}
                            role="combobox"
                            aria-label="Сообщение"
                            aria-autocomplete="list"
                            aria-expanded={skillMenuOpen}
                            aria-controls={skillMenuOpen ? skillListId : undefined}
                            aria-activedescendant={skillMatches.length ? skillListId + '-' + selectedSkillIndex : undefined}
                            disabled={!isSessionHydrated}
                            placeholder={!isSessionHydrated
                                ? "Загрузка предыдущего диалога..."
                                : modelStarting ? "Сообщение отправится после загрузки модели"
                                : (attachmentPreviewUrl ? "Спросите об изображении…" : attachedFile ? "Спросите о прикреплённом файле..." : "Написать сообщение...")}
                            className="vera-workspace-composer-input"
                        />
                        {(activeTaskId || speechActive) && (
                            <button
                                type="button"
                                disabled={isStopping}
                                onClick={activeTaskId ? handleStop : () => {
                                    agentRef.current?.send({ type: 'voice_stop_speech' });
                                }}
                                className="vera-workspace-stop-button"
                                title={activeTaskId ? 'Остановить ответ' : 'Остановить озвучивание'}
                                aria-label={activeTaskId ? 'Остановить ответ' : 'Остановить озвучивание'}
                            >
                                <Square size={14} fill="currentColor" />
                            </button>
                        )}
                        {isAgentReady && runtimeInfo.model_name && (
                            <button type="button" className="vera-workspace-runtime-model" title={runtimeInfo.model_path || runtimeInfo.model_name}
                                onClick={() => openSettingsSection('model')}>{runtimeInfo.model_name.replace(/\.gguf$/i, '')}</button>
                        )}
                        {(
                            <div className="composer-thinking">
                                <SettingsChoiceMenu
                                    value={thinkingLevel}
                                    options={THINKING_LEVELS}
                                    ariaLabel="Уровень мышления"
                                    onChange={setThinkingLevel}
                                />
                            </div>
                        )}
                        <button
                            type="button"
                            onClick={toggleVoice}
                            className="vera-workspace-mic-button"
                            disabled={voiceStarting || (!agentRuntime?.voiceBackground && !micActive && (!isAgentReady || !isSessionHydrated))}
                            title={micLabel}
                            aria-label={micLabel}
                            aria-pressed={micActive}
                        >
                            {micActive ? <Mic size={17} /> : <MicOff size={17} />}
                        </button>
                        {!activeTaskId && !speechActive && (
                            <button type="submit" className="composer-send" title="Отправить" aria-label="Отправить"
                                disabled={!isSessionHydrated || (!input.trim() && !attachedFile)}>
                                <ArrowUp size={17} />
                            </button>
                        )}
                    </div>
                </form>
                <div className="composer-hints">Enter — отправить <span>·</span> Ctrl + V — вставить <span>·</span> @ — навыки</div>
                </>}
            </div>
            )}
            <div className="vera-workspace-statusbar no-drag-region">

                <div className="vera-workspace-status-spacer" />
                <span
                    className="vera-workspace-runtime-version"
                    title={formatAgentRuntimeTitle(agentRuntime)}
                >
                    {speechActive
                            ? (agentRuntime?.components.tts.status === 'ready' ? 'Озвучиваю ответ' : 'Готовлю озвучивание…')
                        : micActive
                        ? (agentRuntime?.voiceWaitingForName ? 'Жду обращения по имени'
                            : agentRuntime?.components.audio.status === 'ready' ? 'Слушаю' : 'Запуск микрофона…')
                        : agentRuntime?.mode === 'full'
                        ? 'Голос + текст'
                        : modelStarting ? (activeTaskId ? 'Сообщение в очереди · загрузка модели…' : 'Загрузка модели…')
                        : (isAgentReady ? 'Чат готов' : 'Запуск')}
                </span>
                <button
                        type="button"
                        className={`vera-workspace-update-badge ${llamaUpdating ? 'is-updating' : ''}`}
                        onClick={llamaUpdate?.update_available ? installLlamaUpdate : checkRustRuntimeRelease}
                        disabled={llamaUpdating}
                        title={llamaUpdating
                            ? 'Операция обновления llama.cpp выполняется'
                            : llamaUpdate?.update_available
                                ? `Установить llama.cpp ${llamaUpdate.latest?.tag || `b${llamaUpdate.latest?.build ?? '?'}`}`
                                : llamaUpdate?.installed ? 'Перезапустите Vera для применения llama.cpp' : 'Проверить обновления llama.cpp'}
                    >
                        <RefreshCw size={11} />
                        <span>{llamaUpdating ? 'Подождите' : llamaUpdate?.installed
                            ? `Перезапустить · ${llamaUpdate.latest?.tag || 'llama.cpp'}`
                            : llamaUpdate?.update_available ? `Установить ${llamaUpdate.latest?.tag || 'llama.cpp'}`
                            : llamaUpdate?.current?.build ? `llama.cpp b${llamaUpdate.current.build}` : 'llama.cpp'}</span>
                    </button>
                <span className="vera-workspace-runtime-version">Vera v{runtimeInfo.version}</span>
                <button
                    type="button"
                    className={`vera-workspace-log-toggle ${logsOpen ? 'active' : ''}`}
                    onClick={() => setLogsOpen(value => !value)}
                    title={logsOpen ? 'Скрыть логи' : 'Показать логи'}
                    aria-label={logsOpen ? 'Скрыть логи' : 'Показать логи'}
                    aria-expanded={logsOpen}
                >
                    <TerminalSquare size={11} />
                </button>
            </div>
            {reminderNotice && (
                <div className="flex items-center justify-between gap-3 border-t px-4 py-2 text-sm" role="status">
                    <span className="whitespace-pre-line break-words"><strong>{reminderNotice.background ? 'Фоновые задачи' : reminderNotice.timer ? 'Таймер' : 'Напоминание'}</strong> {reminderNotice.message}</span>
                    <button className="rounded px-2 py-1 hover:opacity-70" aria-label="Закрыть напоминание"
                        onClick={() => setReminderNotice(null)}>×</button>
                </div>
            )}
            </main>
            {(workspacePanelOpen || workspacePanelOpened) && (
                <WorkspacePanel
                    mode={workspacePanelMode}
                    visible={workspacePanelOpen}
                    onModeChange={setWorkspacePanelMode}
                    session={activeSessionId || ''}
                    browserVisible={!isSettingsOpen && !projectsOpen && !skillsOpen && !notesOpen && !previewImage}
                    onClose={() => setWorkspacePanelOpen(false)}
                />
            )}
            </div>

        </div>
    );
}

