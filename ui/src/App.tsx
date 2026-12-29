import { ScheduledTasks } from './components/ScheduledTasks';
import { SettingsHome, SettingsSearch, settingsCatalog } from './components/SettingsRail';
import { AutomationInbox } from './components/AutomationInbox';
import { SettingsSelect, SettingsSwitch } from './components/SettingsControls';
import { useInterfacePreferences, setInterfacePreference } from './services/interfacePreferences';
import { SkillGlyph } from './components/SkillGlyph';
import { CompactMarker, useMarkers, type SnapshotScope } from './components/CompactMarker';
import { ContextMeter } from './components/ContextMeter';
import { MessageRewindActions, MessageRewindCancel } from './components/MessageRewind';
import { startRewind, loadRewindState, cancelRewind, type RewindResult } from './services/sessionRewind';
import { isCompactCommand, suggestCompact } from './services/sessionContext';
import { VeraWordmark } from './components/VeraWordmark';
import { tr, fmt, intlLocale, useVeraLocale, setVeraLocale, type VeraLocale } from './services/i18n';
import { workspaceFolderError } from './services/workspaceFolderErrors';
import { WorkspaceLogPanel, type LogEntry } from './components/WorkspaceLogPanel';
import { addEntry, diagnosticText, TurnLogBuffer } from './services/modelJournal';
import { WorkspaceFileMenu, WorkspaceFileNameDialog, type WorkspaceFileMenuPosition, type WorkspaceFileTarget } from './components/WorkspaceFileMenu';
import { Fragment, Component, useSyncExternalStore, useEffect, useState, useRef, useCallback, useMemo, useLayoutEffect, useId, memo, lazy, Suspense, type ReactNode } from 'react';
import { motion, AnimatePresence } from 'framer-motion';
import { ArrowLeft, HardDrive, Menu, X, ExternalLink, FolderOpen, FileText, FileStack, FilePlus2, Mic, MicOff, ArrowUp, Check, ChevronDown, ChevronRight, Pin, Trash2, Search, Plus, Save, PanelRight, PanelLeft, Volume2, Globe2, Minus, Maximize2, Minimize2, TerminalSquare, UploadCloud, Folder, File as FileIcon, RefreshCw, BookOpen, Wrench, Settings, Square } from 'lucide-react';
import ReactMarkdown, { type Components } from 'react-markdown';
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
import type { TerminalOpenRequest } from './components/WorkspaceTerminal';
const WorkspaceTerminal = lazy(() => import('./components/WorkspaceTerminal'));
type OfficeTarget = {root:string;path:string};
const OfficePreview = lazy(() => import('./components/OfficePreview'));
const officeEvent = 'vera-open-office-preview';
const isOfficePath = (path:string) => /\.(?:docx?|xlsx?)$/i.test(path);
function requestOffice(path:string, root=path.slice(0,Math.max(path.lastIndexOf('\\'),path.lastIndexOf('/'))+1)) {
    window.dispatchEvent(new CustomEvent<OfficeTarget>(officeEvent,{detail:{root,path}}));
}
const WorkspaceBrowser = lazy(() => import('./components/WorkspaceBrowser'));
const NotesView = lazy(() => import('./components/NotesView'));
class MemoryMapBoundary extends Component<{children:ReactNode; onFailure:()=>void}, {failed:boolean}> {
    state = {failed:false};
    static getDerivedStateFromError() { return {failed:true}; }
    componentDidCatch() { this.props.onFailure(); }
    render() { return this.state.failed ? null : this.props.children; }
}

const MemoryMap = lazy(() => import('./components/MemoryMap'));

const RUNTIME_MODEL_STORAGE_KEY = 'vera_runtime_model_name';
const WORKSPACE_PANEL_WIDTH_STORAGE_KEY = 'vera_workspace_panel_width';
const WORKSPACE_MIN_PANEL_WIDTH = 300;
const WORKSPACE_MIN_CHAT_WIDTH = 300;
const WORKSPACE_PANEL_WIDTH_PROPERTY = '--vera-workspace-panel-width';
const WORKSPACE_FILE_DRAG_TYPE = 'application/x-vera-workspace-file';
const IMAGE_MODE_OPTIONS = [
    { value: 'auto', get label() { return tr("Авто") }, get description() { return tr("Изображение для vision-модели, OCR для текстовой") } },
    { value: 'ocr', get label() { return tr("Только текст — OCR") }, get description() { return tr("Прочитать надписи средствами Windows") } },
    { value: 'vision', get label() { return tr("Изображение — vision") }, get description() { return tr("Передать картинку модели без OCR") } },
    { value: 'both', get label() { return tr("Изображение и OCR") }, get description() { return tr("Картинка и отдельно распознанные надписи") } },
];
const THINKING_LEVELS = [
    { value: 'auto', get label() { return tr("Авто") }, get description() { return tr("Без размышлений") } },
    { value: 'low', get label() { return tr("Минимум") }, get description() { return tr("До 768 токенов") } },
    { value: 'medium', get label() { return tr("Среднее") }, get description() { return tr("До 1024 токенов") } },
    { value: 'high', get label() { return tr("Высокое") }, get description() { return tr("До 2048 токенов") } },
];
const VISION_SUPPORT_OPTIONS = [
    { value: 'auto', get label() { return tr("Определять автоматически") }, get description() { return tr("По проектору или сведениям сервера") } },
    { value: 'disabled', get label() { return tr("Текстовая модель") }, get description() { return tr("Надписи на картинках доступны через OCR") } },
    { value: 'enabled', get label() { return tr("Модель поддерживает изображения") }, get description() { return tr("Для серверов без сведений о возможностях") } },
];

type WorkspacePanelMode = 'files' | 'terminal' | 'browser' | 'context';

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
    get project_context() { return tr("Проверяет окружение проекта") },
    get project_terminal() { return tr("Работает в терминале проекта") },
    get preview_click() { return tr("Проверяет кнопку сайта") },
    get project_write() { return tr("Записывает файл проекта") },
    get project_mkdir() { return tr("Создаёт папку проекта") },
    get preview_site() { return tr("Проверяет сайт в браузере") },
    get shell() { return tr("Работает в терминале проекта") },
    get powershell() { return tr("Выполняет команду PowerShell") },
    get web_search() { return tr("Ищет в интернете") },
    get browser() { return tr("Работает во встроенном браузере") },
    get reminders() { return tr("Обновляет напоминания и таймеры") },
    get heartbeat() { return tr("Обновляет периодические задачи") },
    get power() { return tr("Управляет питанием") },
    get system_sound() { return tr("Управляет звуком") },
    get window() { return tr("Управляет окнами") },
    get recycle_bin() { return tr("Работает с корзиной") },
    get create_presentation() { return tr("Создаёт презентацию") },
    get create_document() { return tr("Создаёт документ") },
    get create_source() { return tr("Создаёт исходный файл") },
    get run_source() { return tr("Выполняет Python-файл") },
    get check_source() { return tr("Проверяет синтаксис") },
    get code_interpreter() { return tr("Выполняет код") },
    get read_document() { return tr("Читает документ") },
    get memory_save() { return tr("Сохраняет в память") },
    get memory_search() { return tr("Ищет в памяти") },
    get calculator() { return tr("Вычисляет") },
    get read_text_file() { return tr("Читает текстовый файл") },
    get create_text_file() { return tr("Создаёт текстовый файл") },
    get recognize_image_text() { return tr("Распознаёт текст на изображении") },
    get find_local_path() { return tr("Проверяет путь") },
    get open_local_path() { return tr("Открывает файл или папку") },
    get search_apps() { return tr("Ищет приложение") },
    get search_local_files() { return tr("Ищет локальные файлы") },
    get resolve_alias() { return tr("Проверяет алиас") },
    get weather() { return tr("Получает погоду") },
    get currency() { return tr("Проверяет курс валют") },
    get extract_web_page() { return tr("Читает страницу") },
    get telegram() { return tr("Работает с Telegram") },
    get open_app() { return tr("Открывает приложение") },
    get close_app() { return tr("Закрывает приложение") },
    get manage_files() { return tr("Работает с файлами") },
};

function getToolActivityLabel(toolName: string): string {
    return TOOL_ACTIVITY_LABELS[toolName] || fmt("Выполняет: {0}", [toolName.replace(/_/g, ' ')]);
}

async function loadSkillCatalog(signal?: AbortSignal): Promise<SkillEntry[]> {
    const response = await veraFetch('/api/skills', { signal });
    const payload = await response.json();
    if (!response.ok) throw new Error(payload?.error || tr("Не удалось загрузить навыки."));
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
    if (!fileName) return tr("ФАЙЛ");
    const parts = fileName.split('.');
    if (parts.length < 2) return tr("ФАЙЛ");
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
    if (bytes < 1024) return fmt("{0} Б", [bytes]);
    if (bytes < 1024 * 1024) return fmt("{0} КБ", [(bytes / 1024).toFixed(bytes < 10 * 1024 ? 1 : 0)]);
    return fmt("{0} МБ", [(bytes / (1024 * 1024)).toFixed(bytes < 10 * 1024 * 1024 ? 1 : 0)]);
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
                    title={tr("Скопировать код")}
                >
                    {copied ? tr("Скопировано") : tr("Копировать")}
                </button>
            </div>
            <pre className={`m-0 p-3 overflow-x-auto text-[13px] leading-relaxed ${isLightMode ? 'text-gray-800' : 'text-gray-100'}`}>
                <code>{code}</code>
            </pre>
        </div>
    );
}

function AssistantMessageText({ text, isLightMode }: { text: string, isLightMode: boolean }) {
    const markdownComponents = useMemo<Components>(() => ({
        pre: ({ node, children }) => {
            const code = node?.children[0];
            if (code?.type !== 'element' || code.tagName !== 'code') return <pre>{children}</pre>;
            const classes = code.properties.className;
            const language = Array.isArray(classes)
                ? classes.find(c => typeof c === 'string' && c.startsWith('language-'))
                : undefined;
            const raw = code.children.map(part => part.type === 'text' ? part.value : '').join('');
            return <CodeBlock code={raw.replace(/\n$/, '')}
                language={typeof language === 'string' ? language.slice(9) : 'text'} isLightMode={isLightMode} />;
        },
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
        code: ({ children }) => <code className="vera-inline-code">{children}</code>,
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
    if (ms < 1000) return tr("менее 1 сек");
    const seconds = Math.round(ms / 1000);
    const minutes = Math.floor(seconds / 60);
    return minutes ? fmt("{0} мин {1} сек", [minutes, seconds % 60]) : fmt("{0} сек", [seconds]);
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
    const label = streaming ? tr("Думает…") : durationMs === undefined
        ? tr("Ход мысли")
        : fmt("Обработка заняла {0}", [formatProcessingDuration(durationMs)]);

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

function PreferenceGroup({ title, description, id, children }: { title: string; description?: string; id?: string; children: ReactNode }) {
    return <section className="settings-page-section" id={id}>
        <div className="settings-group-heading"><h3>{title}</h3>{description && <p>{description}</p>}</div>
        <div className="settings-page-card">{children}</div>
    </section>;
}

function PreferenceRow({ label, description, children, id, stack = false }: {
    label: string; description?: string; children: ReactNode; id?: string; stack?: boolean;
}) {
    return <div id={id} className={`settings-row${stack ? ' settings-row-stack' : ''}`}>
        <div className="settings-row-copy"><strong>{label}</strong>{description && <small>{description}</small>}</div>
        <div className="settings-row-control">{children}</div>
    </div>;
}

function AudioDeviceMenu({
    devices, value, systemLabel, disabled, onChange,
}: {
    devices: AudioDeviceInfo[];
    value?: AudioDeviceSelector | null;
    systemLabel: string;
    disabled?: boolean;
    onChange: (selector: AudioDeviceSelector | null) => void;
}) {
    const key = (item: AudioDeviceSelector) => JSON.stringify([item.name, item.host_api]);
    const choices = [
        { value: '', label: systemLabel, description: tr("Следовать настройкам Windows") },
        ...devices.map(device => ({
            value: key(device), label: device.name,
            description: `${device.host_api} · ${Math.round(device.default_samplerate / 1000)} ${tr("кГц")}${device.is_default ? tr(" · системное") : ''}`,
        })),
    ];
    if (value && !choices.some(option => option.value === key(value))) {
        choices.push({ value: key(value), label: value.name, description: tr("Устройство сейчас недоступно","Device is currently unavailable") });
    }
    return <SettingsSelect className="audio-device-menu" ariaLabel={systemLabel}
        options={choices} value={value ? key(value) : ''} disabled={disabled}
        onChange={next => {
            if (!next) onChange(null);
            else { const [name, host_api] = JSON.parse(next); onChange({ name, host_api }); }
        }}/>;
}

type LeaveSettings = (afterClose?: () => void) => Promise<void>;

function SettingsModal({
    closeAction,
    pendingLlama,
    isOpen,
    onClose,
    currentThemeId,
    onThemeChange,
    initialSection,
}: {
    closeAction: { current: LeaveSettings };
    isOpen: boolean;
    onClose: () => void;
    currentThemeId: VeraThemeId;
    onThemeChange: (themeId: VeraThemeId) => void;
    initialSection?: string;
    pendingLlama?: string;
}) {
    const { locale, t, saving: languageSaving, saveError: languageSaveError } = useVeraLocale();
    const interfacePreferences = useInterfacePreferences();
    function updatePreference<K extends keyof typeof interfacePreferences>(key: K, value: (typeof interfacePreferences)[K]) {
        try { setInterfacePreference(key, value); }
        catch { setMessage(t('Ошибка сохранения параметра интерфейса.', 'Could not save interface preference.')); }
    }
    const [config, setConfig] = useState<any>(null);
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
    const [activeSettingsSection, setActiveSettingsSection] = useState('home');
    const [settingsTarget, setSettingsTarget] = useState<string | null>(null);
    const [widgetVisible, setWidgetVisibleState] = useState(true);
    const [widgetSeated, setWidgetSeated] = useState(false);
    const [widgetSeatSaving, setWidgetSeatSaving] = useState(false);
    const [widgetAutonomy, setWidgetAutonomy] = useState(false);
    const [widgetAutonomySaving, setWidgetAutonomySaving] = useState(false);
    const settingsContentRef = useRef<HTMLDivElement>(null);
    const settingsDialogRef = useRef<HTMLDivElement>(null);
    const closeButtonRef = useRef<HTMLButtonElement>(null);

    const savingSettingsRef = useRef(false);
    const revisions = useRef({ config: 0, prompt: 0 });
    const blockedRevisions = useRef<Partial<Record<'config' | 'prompt', number>>>({});
    const [savingDomain, setSavingDomain] = useState<'config' | 'prompt' | null>(null);
    const [saveIssue, setSaveIssue] = useState<{ domain: 'config' | 'prompt'; text: string } | null>(null);
    const [savedNotice, setSavedNotice] = useState('');
    const [editingControl, setEditingControl] = useState(false);
    const [restartPending, setRestartPending] = useState(false);
    const runtimePerformance = useRef('balanced');
    const [retryEpoch, setRetryEpoch] = useState(0);
    const saveLatest = useRef<(domain: 'config' | 'prompt') => Promise<boolean>>(async () => false);


    const sectionInfo = settingsCatalog(t).flatMap(group => group.sections).find(section => section.id === activeSettingsSection);
    const goToSettingsSection = (sectionId: string, target?: string) => {
        setActiveSettingsSection(sectionId);
        setSettingsTarget(target ?? null);
        if (settingsContentRef.current) settingsContentRef.current.scrollTop = 0;
    };

    useLayoutEffect(() => {
        if (!settingsTarget || !isOpen) return;
        const el = document.getElementById(settingsTarget);
        if (el && settingsContentRef.current?.contains(el)) {
            if (el instanceof HTMLDetailsElement) el.open = true;
            el.scrollIntoView({ block: 'nearest', behavior: 'instant' });
        }
        setSettingsTarget(null);
    }, [activeSettingsSection, settingsTarget, isOpen]);

    const closeSettings = () => { void closeAction.current(); };

    const loadPromptSettings = useCallback(async (signal?: AbortSignal) => {
        setPromptLoading(true);
        setPromptError('');
        setPromptSettings(null);
        try {
            const response = await veraFetch('/api/system-prompt', { signal });
            const data = await response.json();
            if (!response.ok) throw new Error(data.error || tr("Не удалось загрузить промпт."));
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
                void closeAction.current();
            } else if (event.key === 'Tab' && settingsDialogRef.current) {
                const sidebar = window.innerWidth >= 980 ? document.querySelector('.vera-workspace-layout > .session-window-shell') : null;
                const controls = [settingsDialogRef.current, sidebar].flatMap(root => root ? Array.from(root.querySelectorAll<HTMLElement>(
                    'button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'
                )) : []).filter(element => element.getClientRects().length > 0);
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
            setActiveSettingsSection(initialSection || 'home');
            setSettingsTarget(null);
            setMessage('');
            setConfigLoaded(false);
            setConfigDirty(false);
            setSaveIssue(null);
            setSavedNotice('');
            setEditingControl(false);
            blockedRevisions.current = {};
            revisions.current = { config: 0, prompt: 0 };
            setConfig({ model: {}, audio: {}, tts: {} });
            setSettingsRuntimeInfo(null);
            setAudioDevices(null);
            setAudioTest(null);
            Promise.all([
                veraFetch('/api/config').then(res => res.json()),
                veraFetch('/api/runtime-info')
                    .then(res => res.ok ? res.json() : null)
                    .catch(() => null),
                ipcRenderer
                    ? ipcRenderer.invoke('get-widget-visibility').catch(() => true)
                    : Promise.resolve(true),
            ])
                .then(([cfgData, runtimeData, currentWidgetVisible]) => {
                    const normalizedConfig = {
                        ...cfgData,
                        ...({
                            activation_word: cfgData?.activation_word ?? tr("Вера"),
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
                    if (!restartPending) runtimePerformance.current = normalizedConfig.ui?.performance_mode || 'balanced';
                    setConfig(normalizedConfig);
                    setConfigLoaded(true);
                    if (runtimeData) {
                        setSettingsRuntimeInfo(runtimeData);
                    }

                    setWidgetVisibleState(currentWidgetVisible !== false);
                })
                .catch(err => setMessage(tr("Ошибка загрузки настроек: ") + err.message));
        }
    }, [initialSection, isOpen]);

    useEffect(() => {
        if (!isOpen) {
            setMemory(null);
            setProfileDrafts({});
            return;
        }
        if (activeSettingsSection !== 'memory' || memory) return;
        const controller = new AbortController();
        veraFetch('/api/memory', {signal:controller.signal}).then(response => response.json()).then(data => {
            if (controller.signal.aborted) return;
            if (data?.error) throw Error(data.error);
            // Preserve legacy structured values on disk. The graph and editor render strings.
            const profile = Object.fromEntries(Object.entries(data?.profile ?? {}).map(([key,value]) =>
                [key, typeof value === 'string' ? value : JSON.stringify(value ?? '')]));
            setMemory({profile, facts:Array.isArray(data?.facts) ? data.facts : [],
                categories:Array.isArray(data?.categories) ? data.categories : []});
            setProfileDrafts(profile);
        }).catch(error => {
            if (!controller.signal.aborted) {
                setMessage(String(error));
                setMemory({profile:{}, facts:[], categories:[]});
            }
        });
        return () => controller.abort();
    }, [isOpen, activeSettingsSection, memory]);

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
        const onSeat = (_: unknown, enabled: boolean) => setWidgetSeated(enabled);
        ipcRenderer.on('widget-seated-changed', onSeat);
        return () => {
            ipcRenderer.removeListener('widget-visibility-changed', handleWidgetVisibilityChanged);
            ipcRenderer.removeListener('widget-autonomy-changed', handleWidgetAutonomyChanged);
            ipcRenderer.removeListener('widget-seated-changed', onSeat);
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

    const device = config?.model?.device || 'auto';
    const manual = customDevice || !['auto', 'none', 'vulkan', 'cuda'].includes(device);
    const missingCuda = !config?.model?.use_external_server && device === 'cuda' && initialDevice.current !== 'cuda' && (!accelerator?.installed || !accelerator.driver);
    const cudaAction = async () => {
        setCudaBusy(true);
        setCudaMessage(cudaPackage ? tr("Скачиваю и проверяю файлы CUDA…") : tr("Проверяю совместимые версии…"));
        try {
            const response = await veraFetch('/api/llama-update' +
                (cudaPackage ? '/install' : '') + '?engine=cuda', cudaPackage ? {
                method: 'POST', headers: { 'Content-Type': 'application/json' },
                body: JSON.stringify({ tag: cudaPackage.tag })
            } : {});
            const result: LlamaUpdateInfo = await response.json();
            if (!response.ok || result.status === 'error') throw new Error(result.error || tr("Не удалось получить CUDA."));
            if (result.installed) {
                setAccelerator(previous => previous && { ...previous, installed: true });
                setCudaPackage(null);
                setCudaMessage(tr("CUDA установлена. Для применения сохраните выбор и перезапустите Веру."));
            } else if (result.update_available) {
                if (!result.latest?.tag || typeof result.latest.bytes !== 'number' || result.latest.bytes <= 0) {
                    throw new Error(tr("В релизе CUDA отсутствуют данные о загрузке."));
                }
                setCudaPackage({ tag: result.latest.tag, bytes: result.latest.bytes });
                setCudaMessage(tr("Доступна сборка ") + result.latest.tag + '.');
            } else {
                setCudaPackage(null);
                setCudaMessage(noLlamaUpdateMessage(result, tr("llama.cpp для CUDA")));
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
        : (llamaCppRawVersion || (settingsRuntimeInfo ? tr("Не определена") : tr("Проверяю...")));

    type SaveDomain = 'config' | 'prompt';
    const markChanged = (domain: 'config') => {
        revisions.current[domain] += 1;
        setSaveIssue(issue => issue?.domain === domain ? null : issue);
        setSavedNotice('');
        if (domain === 'config') setConfigDirty(true);
    };

    const validateConfig = () => {
        if (!configLoaded) return t('Настройки ещё загружаются.', 'Settings are still loading.');
        const fields = [
            [config?.silence_timeout, 0, 3600], [config?.model?.ctx_size, 1024, 262144],
            [config?.model?.temperature, 0, 5], [config?.model?.top_p, 0, 1],
            [config?.model?.max_tokens, 0, 16384], [config?.model?.top_k, 0, 1000],
            [config?.model?.min_p, 0, 1], [config?.model?.repeat_penalty, .1, 3],
            [config?.model?.threads, 0, 256], [config?.model?.threads_batch, 0, 256],
            [config?.tts?.volume, 0, 100], [config?.tts?.speed, .7, 2], [config?.tts?.total_steps, 1, 10],
        ];
        if (fields.some(([value, min, max]) => value != null && (value === '' ||
                !Number.isFinite(Number(value)) || Number(value) < Number(min) || Number(value) > Number(max)))) {
            return t('Проверьте числовые поля: значение должно попадать в указанный диапазон.', 'Check numeric fields: values must be within the stated range.');
        }
        if (missingCuda || cudaBusy) return t('Завершите подготовку CUDA или выберите другой движок.', 'Complete CUDA setup or choose another engine.');
        return '';
    };

    // Serialize background saves. A response never clears edits made after dispatch.
    const saveDomain = async (domain: SaveDomain): Promise<boolean> => {
        if (savingSettingsRef.current) return false;
        const rev = revisions.current[domain];
        const issue = domain === 'config' ? validateConfig()
            : (!promptDraft.trim() || promptDraft.length > (promptSettings?.max_chars ?? 16000)
                ? t('Инструкции должны содержать текст и укладываться в лимит.', 'Instructions must contain text and fit the character limit.') : '');
        if (issue) {
            blockedRevisions.current[domain] = rev;
            setSaveIssue({ domain, text: issue });
            return false;
        }
        savingSettingsRef.current = true;
        setLoading(true);
        setSavingDomain(domain);
        setSaveIssue(issue => issue?.domain === domain ? null : issue);
        setSavedNotice('');
        try {
            if (domain === 'config') {
                const response = await veraFetch('/api/config', {
                    method: 'POST', headers: { 'Content-Type': 'application/json' },
                    body: JSON.stringify(config),
                });
                const saved = await response.json();
                if (!response.ok) throw new Error(saved.error || t('Не удалось сохранить настройки.', 'Could not save settings.'));
                const resourceMode = config?.ui?.performance_mode || 'balanced';
                setRestartPending(saved.restart_required === true || resourceMode !== runtimePerformance.current);
                if (revisions.current.config === rev) setConfigDirty(false);
            } else {
                const response = await veraFetch('/api/system-prompt', {
                    method: 'POST', headers: { 'Content-Type': 'application/json' },
                    body: JSON.stringify({ content: promptCustom ? promptDraft : null }),
                });
                const saved = await response.json();
                if (!response.ok) throw new Error(saved.error || t('Не удалось сохранить инструкции.', 'Could not save instructions.'));
                setPromptSettings(saved);
                if (revisions.current.prompt === rev) {
                    setPromptDraft(saved.content);
                    setPromptCustom(saved.is_custom);
                }
            }
            delete blockedRevisions.current[domain];
            setSavedNotice(domain === 'prompt' ? t('Инструкции применены', 'Instructions applied')
                    : t('Изменения сохранены', 'Changes saved'));
            return true;
        } catch (error) {
            blockedRevisions.current[domain] = rev;
            setSaveIssue({ domain, text: error instanceof Error ? error.message : String(error) });
            return false;
        } finally {
            savingSettingsRef.current = false;
            setLoading(false);
            setSavingDomain(null);
        }
    };

    saveLatest.current = saveDomain;
    // Debounce committed controls, not incomplete focused text fields or a new
    // schedule draft. Prompt edits require their own local Apply action.
    useEffect(() => {
        if (!isOpen || !configLoaded || loading || editingControl) return;
        const domain = configDirty && blockedRevisions.current.config !== revisions.current.config && !missingCuda && !cudaBusy
            ? 'config' : null;
        if (!domain) return;
        const timer = window.setTimeout(() => { void saveLatest.current(domain); }, 550);
        return () => window.clearTimeout(timer);
    }, [isOpen, configLoaded, config, configDirty, loading, editingControl, missingCuda, cudaBusy, retryEpoch]);

    useEffect(() => {
        if (!savedNotice) return;
        const timer = window.setTimeout(() => setSavedNotice(''), 1800);
        return () => window.clearTimeout(timer);
    }, [savedNotice]);

    closeAction.current = async afterClose => {
        if (savingSettingsRef.current || languageSaving || applyingAudio || widgetAutonomySaving || cudaBusy || testingAudio) return;
        const before = { ...revisions.current };
        const configOk = !configDirty || await saveDomain('config');
        if (before.config !== revisions.current.config ||
            before.prompt !== revisions.current.prompt) return;
        if ((!configOk || promptDirty) &&
            !window.confirm(t('Остались несохранённые изменения. Закрыть настройки без них?', 'Some edits are still unsaved. Leave settings without them?'))) return;
        onClose();
        afterClose?.();
    };

    function restartForSettings() {
        if (loading || configDirty || promptDirty) return;
        onClose();
        if (ipcRenderer) ipcRenderer.send('restart-app');
        else window.location.reload();
    }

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
        if (markDirty) markChanged('config');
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
            setMessage(fmt("Не удалось изменить видимость виджета: {0}", [error.message]));
        }
    };

    const applyWidgetSeat = async (enabled: boolean) => {
        if (!ipcRenderer) return;
        setWidgetSeatSaving(true);
        try { setWidgetSeated(await ipcRenderer.invoke<boolean>('set-widget-seated', enabled)); }
        catch (error) { setMessage(String(error)); }
        finally { setWidgetSeatSaving(false); }
    };

    const applyWidgetAutonomy = async (enabled: boolean) => {
        if (!ipcRenderer) return;
        setWidgetAutonomySaving(true);
        try {
            setWidgetAutonomy(await ipcRenderer.invoke<boolean>('set-widget-autonomy', enabled));
        } catch (error) {
            setMessage(fmt("Не удалось изменить активность мини-Веры: {0}", [String(error)]));
        } finally {
            setWidgetAutonomySaving(false);
        }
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
            setMessage(tr("Ошибка памяти: ") + err.message);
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
            setMessage(tr("Ошибка памяти: ") + err.message);
            setMemory(previous);
        }
    };

    const showMemoryList = activeSettingsSection === 'memory' && memoryView === 'list';
    const query = memorySearch.trim().toLowerCase();
    const filteredMemoryFacts = !showMemoryList ? [] : (memory?.facts || []).filter(fact => {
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
            setMessage(tr("Поле профиля не может быть пустым."));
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
            setMessage(tr("Ошибка профиля: ") + err.message);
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
            setMessage(tr("Ошибка профиля: ") + err.message);
            setMemory(prev => prev ? { ...prev, profile: previousProfile } : prev);
            setProfileDrafts(previousProfile);
        }
    };

    const profileEntries = showMemoryList ? Object.entries(memory?.profile || {}) : [];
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
            if (!response.ok) throw new Error(payload?.error || tr("Устройство не применено"));
            setAudioDevices(current => current ? {
                ...current,
                selected: { ...current.selected, [kind]: selector },
                active: { ...current.active, [kind]: payload.active },
            } : current);
            const label = payload.active?.name || (kind === 'input' ? tr("системный микрофон") : tr("системный выход"));
            setAudioTest({
                kind,
                text: payload.warning || fmt("{0} переключён: {1}", [kind === 'input' ? tr("Микрофон") : tr("Выход"), label]),
            });
        } catch (error: any) {
            handleChange('audio', field, previous, 'object', false);
            setAudioTest({ kind, text: fmt("Ошибка: {0}", [error.message]) });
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
            if (!response.ok) throw new Error(payload?.error || tr("Проверка не выполнена"));
            const text = kind === 'input'
                ? (payload.signal_detected
                    ? fmt("Микрофон работает · пик {0}%", [Math.round(Number(payload.peak || 0) * 100)])
                    : tr("Сигнал не обнаружен. Скажите что-нибудь громче и повторите проверку."))
                : tr("Тестовая фраза отправлена на выбранное устройство.");
            setAudioTest({ kind, text });
        } catch (error: any) {
            setAudioTest({ kind, text: fmt("Ошибка: {0}", [error.message]) });
        } finally {
            setTestingAudio(null);
        }
    };

    if (!isOpen) return null;

    return (
        <div className="settings-overlay absolute inset-0 flex items-center justify-center text-[var(--vera-text)]">
            <motion.div
                ref={settingsDialogRef}
                role="dialog"
                aria-labelledby="vera-settings-title"
                initial={{ opacity: 0 }}
                animate={{ opacity: 1 }}
                exit={{ opacity: 0 }}
                className="vera-settings settings-workspace w-full h-full flex flex-col overflow-hidden"
            >
                <header className="settings-header settings-topbar no-drag-region">
                    <div className="settings-breadcrumb">
                        {activeSettingsSection === 'home'
                            ? <div className="settings-top-title"><strong>Vera</strong><ChevronRight size={14} aria-hidden="true"/><span>{t('Настройки','Settings')}</span></div>
                            : <>
                                <button type="button" className="settings-home-button" onClick={() => goToSettingsSection('home')}
                                    title={t('Все настройки', 'All settings')} aria-label={t('Все настройки', 'All settings')}><ArrowLeft size={17}/><span>{t('Настройки','Settings')}</span></button>
                                <ChevronRight className="settings-breadcrumb-separator" size={14} aria-hidden="true"/>
                                <SettingsSelect className="settings-section-jump" ariaLabel={t('Раздел настроек','Settings section')}
                                    value={activeSettingsSection} options={settingsCatalog(t).flatMap(group => group.sections.map(section => ({value:section.id,label:section.label})))}
                                    onChange={id => goToSettingsSection(id)}/>
                            </>}
                    </div>
                    <div className="settings-top-actions">
                        {activeSettingsSection === "memory" && <SettingsSearch onSelect={goToSettingsSection} localModel={!config?.model?.use_external_server}/>}

                        <button ref={closeButtonRef} onClick={closeSettings} type="button"
                            disabled={loading || languageSaving || !!applyingAudio || widgetAutonomySaving || cudaBusy || !!testingAudio}
                            aria-label={tr("Закрыть настройки")} title={tr("Закрыть настройки")} className="settings-close-button"><X size={19}/></button>
                    </div>
                </header>
                <div className="settings-layout min-h-0 flex-1 no-drag-region">
                    <div ref={settingsContentRef} className="settings-content flex-1 overflow-y-auto"
                        onFocusCapture={event => {
                            if (event.target instanceof HTMLInputElement && ['text','number','time','date'].includes(event.target.type)
                                    && event.target.closest('#settings-model,#settings-general,#settings-voice')) setEditingControl(true);
                        }}
                        onBlurCapture={event => {
                            if (event.target instanceof HTMLInputElement) setEditingControl(false);
                        }}
                        onKeyDownCapture={event => {
                            if (event.key === 'Enter' && event.target instanceof HTMLInputElement && ['text','number','time','date'].includes(event.target.type)) {
                                event.preventDefault();
                                event.target.blur();
                            }
                        }}>
                    {!config ? (
                        <div className="flex h-32 items-center justify-center opacity-50">
                            {tr("Загрузка...")}
                        </div>
                    ) : (
                        <div className="space-y-6">
                            <header className="settings-intro">
                                <div className="settings-title-line">
                                <h2 id="vera-settings-title">{activeSettingsSection === 'home' ? t('Настройки','Settings') : sectionInfo?.label}</h2>
                                {activeSettingsSection !== "memory" && <SettingsSearch onSelect={goToSettingsSection} localModel={!config?.model?.use_external_server}/>}
                                </div>
                                <p>{activeSettingsSection === 'home' ? t('Настройте внешний вид, общение и работу Веры.', 'Customize how Vera looks, speaks and works.') : sectionInfo?.description}</p>
                            </header>
                            {restartPending && <div className="settings-notice restart">
                                <div><strong>{t('Изменения вступят в силу после перезапуска', 'Restart to apply changes')}</strong>
                                    <small>{t('Конфигурация уже сохранена. Перезапустите Веру, когда будет удобно.', 'Your configuration is saved. Restart Vera when convenient.')}</small></div>
                                <button type="button" data-settings-restart onClick={restartForSettings}
                                    disabled={loading || configDirty || promptDirty} className="settings-action-button"><RefreshCw size={14}/>{t('Перезапустить', 'Restart')}</button>
                            </div>}
                            {saveIssue && <div className="settings-notice error" role="alert">
                                <div><strong>{t('Не удалось применить изменения', 'Could not apply changes')}</strong><small>{saveIssue.text}</small></div>
                                <button type="button" disabled={loading} className="settings-action-button" onClick={() => {
                                    delete blockedRevisions.current[saveIssue.domain];
                                    setSaveIssue(null);
                                    if (saveIssue.domain === 'prompt') void saveLatest.current('prompt');
                                    else setRetryEpoch(value => value + 1);
                                }}>{t('Повторить', 'Retry')}</button>
                            </div>}
                            {message && <div className="settings-notice error" role="status"><small>{message}</small><button type="button" aria-label={t('Закрыть уведомление','Dismiss notice')} onClick={() => setMessage('')}><X size={14}/></button></div>}
                            <div className="settings-save-state" data-settings-save-state={savingDomain ? 'saving' : saveIssue ? 'error' : configDirty ? 'pending' : savedNotice ? 'saved' : 'idle'} role="status" aria-live="polite">
                                {savingDomain ? t('Применяю изменения…', 'Applying changes…') : configDirty
                                    ? t('Изменения ожидают сохранения', 'Changes pending') : savedNotice}
                            </div>
                            {activeSettingsSection === 'home' && <SettingsHome onSelect={goToSettingsSection}/>}
                            <section id="settings-appearance" className={`settings-anchor ${activeSettingsSection === 'appearance' ? 'active' : ''}`}>
                                <PreferenceGroup id="settings-themes" title={t('Цветовая тема', 'Color theme')}
                                    description={t('Выберите настроение рабочего пространства.', 'Choose the look and feel of your workspace.')}>
                                    <div className="settings-theme-grid theme-list">
                                        {VERA_THEMES.map(theme => (
                                            <button key={theme.id} type="button" onClick={() => onThemeChange(theme.id)}
                                                aria-pressed={currentThemeId === theme.id}
                                                className={`theme-option settings-theme-tile ${currentThemeId === theme.id ? 'active' : ''}`}>
                                                <span className="settings-theme-preview" aria-hidden="true"
                                                    style={{ '--mini-bg': theme.swatches[0], '--mini-panel': theme.swatches[1], '--mini-accent': theme.swatches[2] } as React.CSSProperties}>
                                                    <span className="settings-theme-mini-rail"><i/><i/><i/></span>
                                                    <span className="settings-theme-mini-chat"><i/><b/><span/></span>
                                                </span>
                                                <span className="settings-theme-caption"><span>{theme.name}</span>
                                                    {currentThemeId === theme.id && <Check size={15} aria-label={tr("Выбрано")}/>}
                                                </span>
                                                <small>{theme.description}</small>
                                            </button>
                                        ))}
                                    </div>
                                </PreferenceGroup>
                                <PreferenceGroup id="settings-language" title={t('Предпочтения', 'Preferences')}>
                                    <PreferenceRow label={t('Язык интерфейса', 'Interface language')} description={t('Применяется сразу и сохраняется в профиле.', 'Applied immediately and saved in your profile.')}>
                                        <SettingsSelect ariaLabel={t('Язык интерфейса', 'Interface language')} value={locale}
                                            disabled={languageSaving} options={[{ value: 'ru', label: 'Русский' }, { value: 'en', label: 'English' }]}
                                            onChange={value => void setVeraLocale(value as VeraLocale)}/>
                                    </PreferenceRow>
                                    {languageSaveError && <p className="settings-inline-error" role="alert">{t('Не удалось сохранить язык.', 'Could not save your language.')}</p>}
                                </PreferenceGroup>
                            </section>

                            <section id="settings-chat" className={`settings-anchor ${activeSettingsSection === 'chat' ? 'active' : ''}`}>
                                <PreferenceGroup title={t('Текст и пространство', 'Text and spacing')}>
                                    <PreferenceRow id="settings-chat-font" label={t('Размер текста', 'Text size')} description={t('Размер текста сообщений в беседе.', 'Text size of conversation messages.')}>
                                        <SettingsSelect ariaLabel={t('Размер текста', 'Text size')} value={String(interfacePreferences.fontSize)}
                                            options={[13, 15, 17, 19].map(size => ({ value: String(size), label: `${size} ${t('пкс', 'px')}` }))}
                                            onChange={value => updatePreference('fontSize', Number(value) as typeof interfacePreferences.fontSize)}/>
                                    </PreferenceRow>
                                    <PreferenceRow id="settings-chat-density" label={t('Плотность сообщений', 'Message density')} description={t('Расстояние между репликами.', 'Spacing between messages.')}>
                                        <SettingsSelect ariaLabel={t('Плотность сообщений', 'Message density')} value={interfacePreferences.density}
                                            options={[
                                                {value:'compact',label:t('Компактная','Compact')},
                                                {value:'default',label:t('Обычная','Default')},
                                                {value:'comfortable',label:t('Свободная','Comfortable')},
                                            ]} onChange={value => updatePreference('density', value as typeof interfacePreferences.density)}/>
                                    </PreferenceRow>
                                    <div className="settings-preview" aria-label={t('Предпросмотр беседы', 'Conversation preview')}>
                                        <div className="settings-preview-user">{t('Привет, Вера! Что нового?', 'Hi Vera! What’s new?')}</div>
                                        <div className="settings-preview-agent">{t('Привет! Я готова помочь с твоими задачами.', 'Hi! I’m ready to help with your tasks.')}</div>
                                    </div>
                                </PreferenceGroup>
                                <PreferenceGroup title={t('Инструменты и диагностика', 'Tools and diagnostics')}>
                                    <div id="settings-chat-logs">
                                        <SettingsSwitch checked={interfacePreferences.logsOnStart} onChange={checked => updatePreference('logsOnStart', checked)}
                                            label={t('Показывать логи при запуске', 'Show logs on startup')}
                                            description={t('Открывает журнал вызовов инструментов автоматически.', 'Open the tool journal by default.')}/>
                                    </div>
                                </PreferenceGroup>
                            </section>

                            <section id="settings-memory" className={`settings-anchor ${activeSettingsSection === 'memory' ? 'active' : ''}`}>
                                <div className="flex flex-wrap items-center justify-between gap-3 mb-4">
                                    <h3 className="settings-section-title mb-0 flex items-center gap-2">
                                        {tr("Память")}
                                    </h3>
                                    <div className="memory-view-switch" role="group" aria-label={tr("Вид памяти")}>
                                        <button type="button" aria-pressed={memoryView === 'map'} onClick={() => setMemoryView('map')}>{tr("Карта")}</button>
                                        <button type="button" aria-pressed={memoryView === 'list'} onClick={() => setMemoryView('list')}>{tr("Список")}</button>
                                    </div>
                                </div>
                                {activeSettingsSection === 'memory' && memoryView === 'map' && (
                                    <MemoryMapBoundary onFailure={() => {
                                        setMemoryView('list');
                                        setMessage(t('Карта недоступна. Открыт список памяти.', 'Map unavailable. Showing the memory list.'));
                                    }}>
                                    <Suspense fallback={<div className="memory-empty">{tr("Загрузка карты…")}</div>}>
                                        {memory ? <MemoryMap memory={memory} /> : <div className="memory-empty">{tr("Загрузка памяти…")}</div>}
                                    </Suspense>
                                    </MemoryMapBoundary>
                                )}
                                {showMemoryList && (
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
                                                                title={tr("Сохранить поле")}
                                                            >
                                                                <Save size={14} />
                                                            </button>
                                                            <button
                                                                type="button"
                                                                onClick={() => handleDeleteProfileField(key)}
                                                                className="memory-icon-button danger"
                                                                title={tr("Удалить поле")}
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
                                                    placeholder={tr("Поиск по фактам")}
                                                    aria-label={tr("Поиск по фактам")}
                                                    className="memory-search-input"
                                                />
                                            </div>
                                            <div className="memory-category-filter">
                                                <SettingsSelect
                                                    value={memoryCategory}
                                                    onChange={setMemoryCategory}
                                                    ariaLabel={tr("Категория памяти")}
                                                    options={[{ value: 'all', label: tr("Все категории") },
                                                        ...(memory?.categories || []).map(category => ({ value: category, label: getCategoryLabel(category) }))]}
                                                />
                                            </div>
                                        </div>
                                        <div className="memory-facts-list">
                                            {!memory ? (
                                                <div className="memory-empty">{tr("Загрузка памяти...")}</div>
                                            ) : filteredMemoryFacts.length === 0 ? (
                                                <div className="memory-empty">{tr("Факты не найдены")}</div>
                                            ) : (
                                                filteredMemoryFacts.map(fact => (
                                                    <div key={fact.id} className={`memory-fact ${fact.pinned ? 'pinned' : ''}`}>
                                                        <div className="min-w-0 flex-1">
                                                            <div className="flex flex-wrap items-center gap-2 mb-1">
                                                                <span className="memory-category">{getCategoryLabel(fact.category)}</span>
                                                                {fact.pinned && <span className="memory-pinned">{tr("закреплено")}</span>}
                                                                {fact.source && <span className="memory-meta">{tr("источник:")} {getMemorySourceLabel(fact.source)}</span>}
                                                                {fact.timestamp && <span className="memory-meta">{formatFactDate(fact.timestamp)}</span>}
                                                            </div>
                                                            <div className="text-sm leading-relaxed">{fact.text}</div>
                                                        </div>
                                                        <div className="flex items-center gap-1">
                                                            <button
                                                                type="button"
                                                                onClick={() => handleToggleFactPin(fact)}
                                                                className="memory-icon-button"
                                                                title={fact.pinned ? tr("Открепить") : tr("Закрепить")}
                                                            >
                                                                <Pin size={14} />
                                                            </button>
                                                            <button
                                                                type="button"
                                                                onClick={() => handleDeleteFact(fact)}
                                                                className="memory-icon-button danger"
                                                                title={tr("Удалить")}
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
                                <PreferenceGroup title={t('Мини-Вера', 'Mini-Vera')}
                                    description={t('Настройка персонажа, который находится на рабочем столе.', 'Configure the character on your desktop.')}>
                                    <SettingsSwitch checked={widgetVisible} onChange={applyWidgetVisibility}
                                        label={tr("Показывать плавающий виджет")} description={widgetSeated ? undefined : tr("Щелчок открывает чат, правый щелчок запускает пробежку.")}/>
                                    <SettingsSwitch checked={widgetSeated} disabled={widgetSeatSaving} onChange={applyWidgetSeat}
                                        label={t("На панели задач", "Sit on the taskbar")} description={t("Перетащите Веру за голову вдоль нижней панели или на другой монитор. Ноги не мешают нажимать на панель.", "Drag Vera by the head along the bottom taskbar or onto another monitor. Clicks through her feet reach the taskbar.")}/>
                                    <SettingsSwitch checked={widgetAutonomy} disabled={widgetAutonomySaving} onChange={applyWidgetAutonomy}
                                        label={tr("Самостоятельные занятия мини-Веры")} description={widgetSeated ? t("Иногда Вера качает ногами или машет рукой.", "Vera occasionally swings her feet or waves.") : tr("В свободное время Вера бегает, прыгает и иногда дремлет.")}/>
                                </PreferenceGroup>
                                <PreferenceGroup title={t('Приложение', 'Application')}>
                                    <PreferenceRow label={t('Версия Vera', 'Vera version')} description={t('Настольное приложение на Rust и Tauri.', 'Desktop application built on Rust and Tauri.')}>
                                        <span className="settings-value-chip">{appVersion}</span>
                                    </PreferenceRow>
                                </PreferenceGroup>
                            </section>

                            <section id="settings-model" className={`settings-anchor ${activeSettingsSection === 'model' ? 'active' : ''}`}>
                                <PreferenceGroup title={t('Ресурсы и контекст','Resources and context')}>
                                    <PreferenceRow label={tr("Профиль ресурсов")} description={tr("В экономном режиме модель, озвучивание и поиск файлов используют меньше потоков. Нужен перезапуск.")}>
                                        <SettingsSelect ariaLabel={tr("Профиль ресурсов")}
                                            value={config.ui?.performance_mode === 'economy' ? 'economy':'balanced'}
                                            options={[{value:'balanced',label:tr("Сбалансированный")},{value:'economy',label:tr("Экономный")}]}
                                            onChange={value => handleChange('ui','performance_mode',value,'string')}/>
                                    </PreferenceRow>
                                    {!config.model?.use_external_server && <PreferenceRow label={t('Выбор контекста','Context selection')} description={t('Авто учитывает модель и доступную память. Нужен перезапуск.','Auto considers the model and available memory. Requires restart.')}>
                                        <SettingsSelect ariaLabel={t('Выбор контекста','Context selection')} value={config.model?.context_mode === 'auto' ? 'auto' : 'manual'}
                                            options={[{value:'auto',label:t('Авто','Auto')},{value:'manual',label:t('Вручную','Manual')}]}
                                            onChange={value => handleChange('model','context_mode',value,'string')}/>
                                    </PreferenceRow>}
                                    {(config.model?.use_external_server || config.model?.context_mode !== 'auto') && <PreferenceRow label={tr("Размер контекста")} description={t('Число токенов, доступных модели. Изменение требует перезапуска.','Context tokens available to the model. Requires restart.')}>
                                        <div className="settings-unit-control"><input aria-label={tr("Размер контекста")} type="number" min={1024} max={262144}
                                            value={config.model?.ctx_size ?? 8192} onChange={e => handleChange('model','ctx_size',e.target.value,'number')}
                                            className="settings-value-input"/><span>{t('токенов','tokens')}</span></div>
                                    </PreferenceRow>}
                                    <SettingsSwitch checked={config.model?.auto_compact === true}
                                        onChange={enabled=>handleChange('model','auto_compact',enabled,'boolean')}
                                        label={t('Автосжатие контекста','Automatic context compaction')}
                                        description={t('Сжимает старую часть истории при приближении к лимиту окна. Сообщения остаются в чате.','Compacts older history when approaching the context limit. Messages remain in the chat.')}/>
                                </PreferenceGroup>
                                {!config.model?.use_external_server && <details id="settings-acceleration" className="settings-disclosure settings-group">
                                    <summary><span><strong>{tr("Устройство и KV-кэш")}</strong><small>{t('Движок, ускоритель и ресурсы llama.cpp','Engine, accelerator and llama.cpp resources')}</small></span></summary>
                                    <div className="settings-page-card">
                                        <PreferenceRow label={tr("Версия llama.cpp")}>
                                            <span className="settings-value-chip">{pendingLlama ? fmt("Сейчас {0} · после перезапуска {1}",[llamaCppVersionLabel,pendingLlama]) : llamaCppVersionLabel}</span>
                                        </PreferenceRow>
                                        <PreferenceRow label={tr("Движок модели")} description={accelerator?.active ? t('Сейчас используется: ','Currently using: ') + accelerator.active : t('При автоматическом выборе Вера подбирает доступное устройство.','Automatic selection uses an available device.')}>
                                            <SettingsSelect ariaLabel={tr("Движок модели")} value={manual?'custom':device}
                                                options={[
                                                    {value:'auto',label:tr("Авто"),description:tr("CUDA или Vulkan по скорости, при сбое — процессор")},
                                                    {value:'vulkan',label:'Vulkan',description:tr("AMD, Intel и NVIDIA")},
                                                    {value:'cuda',label:'CUDA',description:tr("Только NVIDIA · отдельная установка")},
                                                    {value:'none',label:'CPU',description:tr("Только процессор")},
                                                    {value:'custom',label:tr("Вручную"),description:tr("Выбрать конкретный адаптер")},
                                                ]} onChange={value => {
                                                    setCustomDevice(value==='custom');
                                                    if(value !== 'custom') handleChange('model','device',value,'string');
                                                }}/>
                                        </PreferenceRow>
                                        {!manual && device === 'cuda' && <div className="settings-device-feedback">
                                            <p role="status">{cudaMessage || (!accelerator
                                                ? (probeFailed ? tr("Не удалось проверить драйвер NVIDIA.") : tr("Проверяю драйвер NVIDIA…")) : !accelerator.driver
                                                ? tr("Драйвер NVIDIA не найден. Выберите Vulkan или CPU.")
                                                : tr("Драйвер поддерживает CUDA ") + accelerator.driver + (accelerator.installed ? tr(" · установлена") : tr(" · требуется загрузка")))}</p>
                                            {accelerator?.driver && <button type="button" className="settings-action-button" disabled={cudaBusy} onClick={() => void cudaAction()}>
                                                {cudaBusy ? tr("Подождите…") : cudaPackage
                                                    ? tr("Скачать CUDA · ") + Math.ceil(cudaPackage.bytes/1048576) + tr(" МиБ")
                                                    : accelerator.installed ? tr("Проверить обновления CUDA") : tr("Проверить размер загрузки")}
                                            </button>}
                                        </div>}
                                        {manual && <PreferenceRow label={tr("Устройство для модели")}
                                            description={tr("auto — автовыбор, none — только CPU. Имя GPU берётся из списка llama-server --list-devices.")}>
                                            <input aria-label={tr("Устройство для модели")} type="text" value={config.model?.device ?? 'auto'}
                                                onChange={e=>handleChange('model','device',e.target.value,'string')} className="settings-value-input" placeholder="auto, none, Vulkan1"/>
                                        </PreferenceRow>}
                                        <PreferenceRow label={tr("Точность KV-кэша модели")} description={t('Меньшая точность экономит видеопамять.','Lower precision saves GPU memory.')}>
                                            <SettingsSelect value={config.model?.kv_cache || 'f16'} ariaLabel={tr("Точность KV-кэша модели")}
                                                options={[{value:'f16',label:tr("KV-кэш F16"),description:tr("Стандартный вариант")},{value:'q8_0',label:tr("KV-кэш Q8"),description:tr("Экономит память на совместимом устройстве")}]}
                                                onChange={value => handleChange('model','kv_cache',value,'string')}/>
                                        </PreferenceRow>
                                        <PreferenceRow label={t('Потоки генерации CPU','CPU generation threads')} description={t('0 — автоматический выбор.','0 = automatic selection.')}>
                                            <input aria-label={t('Потоки генерации CPU','CPU generation threads')} type="number" min={0} max={256}
                                                value={config.model?.threads ?? 0} onChange={e=>handleChange('model','threads',e.target.value,'number')} className="settings-value-input"/>
                                        </PreferenceRow>
                                        <PreferenceRow label={t('Потоки обработки контекста','Context processing threads')} description={t('Применяется после перезапуска.','Applies after restart.')}>
                                            <input aria-label={t('Потоки обработки контекста','Context processing threads')} type="number" min={0} max={256}
                                                value={config.model?.threads_batch ?? 0} onChange={e=>handleChange('model','threads_batch',e.target.value,'number')} className="settings-value-input"/>
                                        </PreferenceRow>
                                    </div>
                                </details>}
                                <details id="settings-vision" className="settings-disclosure settings-group">
                                    <summary><span><strong>{tr("Изображения и OCR")}</strong><small>{t('Обработка изображений и визуальный проектор','Image processing and vision projector')}</small></span></summary>
                                    <div className="settings-page-card">
                                        <div className="settings-device-feedback" aria-live="polite">
                                            <p>{!imageCapability ? tr("Проверяю возможности текущей модели…")
                                                : imageCapability.vision === true ? tr("Сейчас доступен визуальный анализ изображений.")
                                                : imageCapability.vision === false ? tr("Сейчас доступно чтение надписей через OCR, без визуального анализа.")
                                                : tr("Сервер не сообщил поддержку vision. Выберите тип модели вручную, если он вам известен.")}</p>
                                            {imageCapability?.warning && <p>{imageCapability.warning}</p>}
                                        </div>
                                        <PreferenceRow label={tr("Поддержка изображений моделью")}>
                                            <SettingsSelect ariaLabel={tr("Поддержка изображений моделью")} value={config.model?.vision_support || 'auto'}
                                                options={VISION_SUPPORT_OPTIONS} onChange={value=>handleChange('model','vision_support',value,'string')}/>
                                        </PreferenceRow>
                                        <PreferenceRow label={tr("Обработка изображений по умолчанию")}
                                            description={t('OCR читает текст; для визуального анализа нужна мультимодальная модель.','OCR reads text; visual analysis requires a multimodal model.')}>
                                            <SettingsSelect ariaLabel={tr("Обработка изображений по умолчанию")} value={config.attachments?.image_mode || 'auto'}
                                                options={IMAGE_MODE_OPTIONS} onChange={value=>handleChange('attachments','image_mode',value,'string')}/>
                                        </PreferenceRow>
                                        {!config.model?.use_external_server && <>
                                            <PreferenceRow label={tr("Путь к проектору (mmproj)")} description={t('Совместимый с моделью файл проектора.','A projector file compatible with the model.')} stack>
                                                <input aria-label={tr("Путь к проектору (mmproj)")} type="text"
                                                    value={config.model?.vision_projector_path || ''} onChange={e=>handleChange('model','vision_projector_path',e.target.value,'string')}
                                                    className="settings-value-input" placeholder={tr("auto или полный путь к совместимому .gguf")}/>
                                            </PreferenceRow>
                                            <PreferenceRow label={tr("Устройство визуального кодирования")}>
                                                <SettingsSelect value={config.model?.vision_projector_offload || 'cpu'} ariaLabel={tr("Устройство визуального кодирования")}
                                                    options={[{value:'cpu',label:tr("Projector на CPU"),description:tr("Сохранять видеопамять для основной модели")},{value:'gpu',label:tr("Projector на GPU"),description:tr("Если хватает VRAM вместе с моделью и контекстом")}]}
                                                    onChange={value=>handleChange('model','vision_projector_offload',value,'string')}/>
                                            </PreferenceRow>
                                        </>}
                                    </div>
                                </details>
                                <details id="settings-generation" className="settings-disclosure settings-group">
                                    <summary><span><strong>{tr("Параметры генерации")}</strong><small>{t('Креативность, разнообразие и лимит ответа','Creativity, sampling and response limits')}</small></span></summary>
                                    <div className="settings-page-card">
                                        {([
                                            ['temperature',tr("Температура"),t('Выше — разнообразнее ответы.','Higher produces more varied answers.'),.3,0,5,.05,'float'],
                                            ['top_p',tr("Разнообразие (Top-p)"),t('Порог вероятности выборки.','Sampling probability cutoff.'),.8,0,1,.05,'float'],
                                            ['max_tokens',t('Лимит токенов ответа','Response token limit'),t('0 — автоматически, с учётом задачи и свободного контекста.','0 = automatic, based on task and available context.'),0,0,16384,1,'number'],
                                            ...(!config.model?.use_external_server ? [
                                                ['top_k','Top-k',t('0 — без ограничения.','0 = unrestricted.'),20,0,1000,1,'number'],
                                                ['min_p','Min-p',t('0 — отключён.','0 = off.'),0,0,1,.01,'float'],
                                                ['repeat_penalty',t('Штраф за повторение','Repetition penalty'),t('Помогает избежать повторов.','Helps avoid repeated text.'),1.1,.1,3,.05,'float'],
                                            ] : []),
                                        ] as [string,string,string,number,number,number,number,string][]).map(([field,label,description,fallback,min,max,step,type]) => (
                                            <PreferenceRow key={field} label={label} description={description}>
                                                <input aria-label={label} type="number" min={min} max={max} step={step} value={config.model?.[field] ?? fallback}
                                                    onChange={e=>handleChange('model',field,e.target.value,type)} className="settings-value-input"/>
                                            </PreferenceRow>
                                        ))}
                                    </div>
                                </details>
                                <PreferenceGroup title={t('Локальное подключение','Local connection')}>
                                    <SettingsSwitch checked={!!config.model?.use_external_server} onChange={checked=>handleChange('model','use_external_server',checked,'boolean')}
                                        label={tr("Внешний LLM-сервер")} description={tr("Ollama, LM Studio или другой OpenAI-совместимый API")}/>
                                    {config.model?.use_external_server && <>
                                        <PreferenceRow label="API Base URL" description={t('Адрес локального сервера Ollama или LM Studio.','Address of the local Ollama or LM Studio server.')} stack>
                                            <input aria-label="API Base URL" type="text" value={config.model?.external_api_url || ''}
                                                onChange={e=>handleChange('model','external_api_url',e.target.value,'string')} placeholder="http://127.0.0.1:11434/v1" className="settings-value-input"/>
                                        </PreferenceRow>
                                        <PreferenceRow label={tr("ID модели на сервере")} description={tr("Оставьте поле пустым для выбора первой доступной модели. Для конкретной модели скопируйте её ID из списка сервера.")} stack>
                                            <input id="external-model-id" aria-label={tr("ID модели на сервере")} type="text"
                                                value={config.model?.external_model || ''} onChange={e=>handleChange('model','external_model',e.target.value,'string')}
                                                className="settings-value-input" placeholder={tr("Автоматически по списку сервера")}/>
                                        </PreferenceRow>
                                    </>}
                                </PreferenceGroup>
                                <details id="settings-prompt" className="settings-disclosure model-system-prompt settings-group">
                                    <summary><span><strong>{tr("Системный промпт")}</strong><small>{t("Инструкции и характер Веры","Vera instructions and personality")}</small></span></summary>
                                    {promptLoading ? <p role="status">{tr("Загружаю инструкции…")}</p> : promptError ? (
                                        <div className="prompt-load-error" role="alert">
                                            <p>{promptError}</p>
                                            <button type="button" className="settings-footer-button secondary" onClick={() => void loadPromptSettings()}>{tr("Повторить загрузку")}</button>
                                        </div>
                                    ) : promptSettings && (<>
                                        <div className="prompt-editor-shell">
                                            <div className="prompt-editor-toolbar">
                                                <label htmlFor="system-prompt-editor"><FileText size={15} aria-hidden="true" />{tr("Инструкции для модели")}</label>
                                                <span className={`prompt-mode-badge ${promptCustom ? 'custom' : ''}`}>{promptCustom ? tr("Свой промпт") : tr("По умолчанию")}</span>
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
                                                placeholder={tr("Опишите, какой должна быть Vera и как ей отвечать…")}
                                                onChange={event => {
                                                    revisions.current.prompt += 1;
                                                    setPromptDraft(event.target.value);
                                                    setPromptCustom(true);
                                                    setMessage('');
                                                }}
                                            />
                                            <div className="prompt-editor-status">
                                                <span>{promptDirty ? tr("Есть несохранённые изменения") : tr("Применяется к новым запросам")}</span>
                                                <span id="system-prompt-count">{promptDraft.length.toLocaleString(intlLocale())} / {promptSettings.max_chars.toLocaleString(intlLocale())}</span>
                                            </div>
                                        </div>
                                        {!promptDraft.trim() && <p className="prompt-validation" role="alert">{tr("Введите инструкции или восстановите промпт по умолчанию.")}</p>}
                                        <div className="prompt-editor-actions">
                                            <button
                                                type="button"
                                                className="settings-footer-button secondary"
                                                disabled={loading || (!promptCustom && promptDraft === promptSettings.default_content)}
                                                onClick={() => {
                                                    revisions.current.prompt += 1;
                                                    setPromptDraft(promptSettings.default_content);
                                                    setPromptCustom(false);
                                                    setMessage('');
                                                }}
                                            ><RefreshCw size={14} aria-hidden="true" />{tr("Вернуть по умолчанию")}</button>
                                            {promptDirty && <button type="button" className="settings-action-button primary"
                                                disabled={loading || !promptDraft.trim()} onClick={() => void saveLatest.current('prompt')}>{t('Применить инструкции','Apply instructions')}</button>}
                                            {promptDirty && <button
                                                type="button"
                                                className="prompt-undo-button"
                                                disabled={loading}
                                                onClick={() => {
                                                    setPromptDraft(promptSettings.content);
                                                    setPromptCustom(promptSettings.is_custom);
                                                    setMessage('');
                                                }}
                                            >{tr("Отменить изменения")}</button>}
                                        </div>
                                    </>)}
                                </details>
                            </section>

                            <section id="settings-voice" className={`settings-anchor ${activeSettingsSection === 'voice' ? 'active' : ''}`}>
                                {audioDevices?.error && <div className="settings-notice error" role="alert">{tr("Не удалось получить список устройств:")} {audioDevices.error}</div>}
                                <PreferenceGroup title={t('Ввод и распознавание','Input and recognition')} id="settings-voice-input"
                                    description={t('Устройства ввода и приём голосовых запросов.','Input devices and speech recognition.')}>
                                    <SettingsSwitch checked={config.audio?.voice_enabled !== false}
                                        onChange={checked => handleChange('audio','voice_enabled',checked,'boolean')}
                                        label={tr("Голосовой режим")} description={tr("Включает приём голосовых запросов и позволяет озвучивать ответы.")}/>
                                    <PreferenceRow label={tr("Микрофон")} description={t('Устройство для записи речи. Выбор сохраняется сразу.','Speech input device. Selection is saved immediately.')}>
                                        <div className="settings-device-actions">
                                            <AudioDeviceMenu devices={audioDevices?.inputs || []} value={config.audio?.input_device}
                                                systemLabel={tr("Системный микрофон")} disabled={applyingAudio !== null}
                                                onChange={selector => void applyAudioDevice('input',selector)}/>
                                            <button type="button" className="settings-action-button" onClick={() => runAudioTest('input')}
                                                disabled={testingAudio !== null || applyingAudio !== null}>
                                                <Mic size={14}/>{testingAudio === 'input' ? tr("Слушаю 2 секунды…") : t('Проверить микрофон','Test microphone')}
                                            </button>
                                        </div>
                                    </PreferenceRow>
                                    {(audioDevices?.active?.input?.fallback_reason || audioTest?.kind === 'input') && <div className="settings-device-feedback" role="status">
                                        {audioDevices?.active?.input?.fallback_reason && <p>{audioDevices.active.input.fallback_reason}</p>}
                                        {audioTest?.kind === 'input' && <p>{audioTest.text}</p>}
                                    </div>}
                                </PreferenceGroup>
                                <PreferenceGroup id="settings-voice-activation" title={t('Голосовая активация','Hands-free activation')}
                                    description={t('Обращение по имени и ожидание запроса.','Wake word and speech timeout.')}>
                                    <SettingsSwitch checked={config.audio?.wake_enabled === true}
                                        onChange={checked => handleChange('audio','wake_enabled',checked,'boolean')}
                                        label={tr("Фоновая активация по имени")}
                                        description={tr("Скажите «Вера» или «Вера, стоп», чтобы прервать ответ. После обращения по имени Вера ждёт следующую фразу.")}/>
                                    <PreferenceRow id="settings-wake-word" label={tr("Имя для голосового обращения")}
                                        description={t('Короткое слово, на которое Вера откликается.','The short word that wakes Vera.')}>
                                        <input aria-label={tr("Имя для голосового обращения")} type="text" maxLength={64}
                                            value={config.activation_word || ''} onChange={e => handleChange('','activation_word',e.target.value,'string')} className="settings-value-input"/>
                                    </PreferenceRow>
                                    <PreferenceRow label={t('Ожидание фразы','Speech timeout')}
                                        description={t('Сколько секунд ждать речь после обращения.','Seconds to wait for speech after the wake word.')}>
                                        <div className="settings-unit-control"><input aria-label={tr("Ожидание фразы после обращения (сек)")} type="number" min={0} step={0.1}
                                            value={config.silence_timeout ?? 0} onChange={e => handleChange('','silence_timeout',e.target.value,'float')} className="settings-value-input"/>
                                            <span>{t('сек','sec')}</span></div>
                                    </PreferenceRow>
                                </PreferenceGroup>
                                <PreferenceGroup id="settings-voice-output" title={t('Озвучивание ответов','Speech output')}
                                    description={t('Устройство вывода, условия озвучивания и голос.','Output device, speech behavior and voice.')}>
                                    <PreferenceRow label={tr("Устройство вывода")} description={t('Куда Вера будет выводить свой голос.','Where Vera plays her speech.')}>
                                        <div className="settings-device-actions">
                                            <AudioDeviceMenu devices={audioDevices?.outputs || []} value={config.audio?.output_device}
                                                systemLabel={tr("Системный выход")} disabled={applyingAudio !== null}
                                                onChange={selector => void applyAudioDevice('output',selector)}/>
                                            <button type="button" className="settings-action-button" onClick={() => runAudioTest('output')}
                                                disabled={testingAudio !== null || applyingAudio !== null}>
                                                <Volume2 size={14}/>{testingAudio === 'output' ? tr("Запускаю…") : tr("Проверить звук")}
                                            </button>
                                        </div>
                                    </PreferenceRow>
                                    {(audioDevices?.active?.output?.fallback_reason || audioTest?.kind === 'output') && <div className="settings-device-feedback" role="status">
                                        {audioDevices?.active?.output?.fallback_reason && <p>{audioDevices.active.output.fallback_reason}</p>}
                                        {audioTest?.kind === 'output' && <p>{audioTest.text}</p>}
                                    </div>}
                                    <PreferenceRow label={tr("Когда озвучивать ответы")} description={t('Выберите, какие ответы читать вслух.','Choose which answers Vera reads aloud.')}>
                                        <SettingsSelect value={config.tts?.speak_responses || 'voice_only'} ariaLabel={tr("Когда озвучивать ответы")}
                                            options={[
                                                {value:'voice_only',label:tr("Только на голосовые запросы"),description:tr("Озвучивать ответы после голосового обращения")},
                                                {value:'all',label:tr("На голосовые и текстовые запросы"),description:tr("Озвучивать каждый ответ агента")},
                                                {value:'off',label:tr("Не озвучивать ответы"),description:tr("Ответы остаются только в чате")},
                                            ]} onChange={value => handleChange('tts','speak_responses',value,'string')}/>
                                    </PreferenceRow>
                                    <PreferenceRow label={tr("Голос")} description={t('Стандартные голоса локального синтезатора Supertonic.','Built-in voices of the local Supertonic synthesizer.')}>
                                        <SettingsSelect value={['Lily','F1','F2','F3','F4','F5'].includes(config.tts?.voice_name)?config.tts.voice_name:'Lily'}
                                            ariaLabel={tr("Голос")} options={[
                                                {value:'Lily',label:tr("Вера"),description:tr("Рекомендуется")},
                                                {value:'F1',label:tr("Алиса"),description:tr("Женский голос")},
                                                {value:'F2',label:tr("Мира"),description:tr("Женский голос")},
                                                {value:'F3',label:tr("София"),description:tr("Женский голос")},
                                                {value:'F4',label:tr("Ника"),description:tr("Женский голос")},
                                                {value:'F5',label:tr("Ева"),description:tr("Женский голос")},
                                            ]} onChange={value => handleChange('tts','voice_name',value,'string')}/>
                                    </PreferenceRow>
                                </PreferenceGroup>
                                <PreferenceGroup id="settings-tts" title={t('Параметры синтеза','Synthesis settings')}
                                    description={t('Комфортная громкость, темп и качество речи.','Listening volume, speech rate and quality.')}>
                                    <PreferenceRow label={tr("Громкость голоса")}>
                                        <div className="settings-volume-control">
                                            <input aria-label={tr("Громкость голоса")} type="range" min={0} max={100} step={1} value={ttsVolumePercent}
                                                onChange={e => handleTtsVolumePercent(Number(e.target.value))} className="tts-volume-slider"
                                                style={{ '--tts-volume': `${ttsVolumePercent}%` } as React.CSSProperties}/>
                                            <div className="settings-unit-control volume"><input aria-label={tr("Громкость голоса в процентах")} type="number" min={0} max={100} step={1}
                                                value={config.tts?.volume === '' ? '' : ttsVolumePercent}
                                                onChange={e => e.target.value === '' ? handleChange('tts','volume','','number') : handleTtsVolumePercent(Number(e.target.value))}
                                                className="settings-value-input"/><span>%</span></div>
                                        </div>
                                    </PreferenceRow>
                                    <PreferenceRow label={tr("Скорость речи")} description={t('1,0 — обычный темп.','1.0 is the normal speech rate.')}>
                                        <div className="settings-unit-control"><input aria-label={tr("Скорость речи")} type="number" min={0.7} max={2} step={0.05}
                                            value={config.tts?.speed ?? 1.15} onChange={e => handleChange('tts','speed',e.target.value,'float')} className="settings-value-input"/><span>×</span></div>
                                    </PreferenceRow>
                                    <PreferenceRow label={tr("Качество синтеза")} description={t('Число шагов Supertonic (1–10); больше шагов — дольше генерация.','Supertonic steps (1–10); more steps take longer to generate.')}>
                                        <div className="settings-unit-control"><input aria-label={tr("Качество синтеза")} type="number" min={1} max={10}
                                            value={config.tts?.total_steps ?? 5} onChange={e => handleChange('tts','total_steps',e.target.value,'number')} className="settings-value-input"/></div>
                                    </PreferenceRow>
                                </PreferenceGroup>
                            </section>


                        </div>
                    )}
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

type RewindDraftAttachment = {id:string;name:string;size?:number;image?:AttachmentRef};
type RewindDraftSnapshot = {text:string;file:File|null;attachment:RewindDraftAttachment|null};
type PendingMessageRewind = {session:string;result:RewindResult};
type RewindDraftMemory = {prior:RewindDraftSnapshot;staged:RewindDraftSnapshot};
const sameWorkspace=(a:string|null,b:string|null)=>(a||'').replace(/[\\/]+$/,'').replace(/\\/g,'/').toLowerCase()===(b||'').replace(/[\\/]+$/,'').replace(/\\/g,'/').toLowerCase();
function rewindDraftFor(session:string,result:RewindResult,fallback?:Message):RewindDraftSnapshot {
    const id=result.attachment_id;
    return {text:result.text,file:null,attachment:id?{
        id,name:result.attachment_name||fallback?.file||tr('Вложение','Attachment'),
        size:result.attachment_size??fallback?.fileSize,
        image:result.attachment_kind==='image'?{sessionId:session,attachmentId:id}:fallback?.imageAttachment,
    }:null};
}
interface Message {
    role: string;
    text: string;
    storedId?: number;
    pendingTaskId?: string;
    streamKey?: string;
    thoughts?: string;
    processingDurationMs?: number;
    file?: string;
    fileSize?: number;
    generatedFile?: {name:string;path:string;size:number};
    imagePreview?: string;
    imageAttachment?: AttachmentRef;
    streaming?: boolean;
    tokensPerSecond?: number;
}

function readAssistantMetadata(metadata: unknown): Pick<Message, 'thoughts' | 'processingDurationMs' | 'tokensPerSecond' | 'generatedFile'> {
    if (!metadata || typeof metadata !== 'object') return {};
    const { thoughts, processing_duration_ms: duration, tokens_per_second: rate } = metadata as Record<string, unknown>;
    const candidate=(metadata as Record<string,unknown>).generated_file as Record<string,unknown>|undefined;
    const generatedFile=candidate && typeof candidate.name==='string' && typeof candidate.path==='string' && typeof candidate.size==='number' && candidate.size>0 && /\.(docx|xlsx|pptx|txt|md|py)$/i.test(candidate.name) ? {name:candidate.name,path:candidate.path,size:candidate.size} : undefined;
    return {
        generatedFile,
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
    get tts() { return tr("синтез речи (Supertonic)") },
    get stt() { return tr("распознавание речи (STT)") },
    get audio() { return tr("аудиовход") },
};

function formatAgentRuntimeTitle(runtime: AgentRuntimeState | null): string {
    if (!runtime) return tr("Состояние компонентов ещё не получено");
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
        const upstream = data.latest_release?.tag ? fmt(" Последний релиз GitHub — {0}.", [data.latest_release.tag]) : '';
        return fmt("Установлена версия {0}{1}. Более новой совместимой сборки пока нет.{2}", [name, version, upstream]);
    }
    return fmt("Установлена актуальная версия {0}{1}.", [name, version]);
}

function SourceChips({ sources }: { sources: string[] }) {
    if (!sources.length) return null;
    const hosts = sources.map(getDomain);
    const counts = new Map<string, number>();
    return (
        <div className="source-chip-wrap" role="group" aria-label={tr("Источники")}>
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
                        aria-label={fmt("Открыть источник {0}, {1}", [label, url])}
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
    useVeraLocale();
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
                        onClick={() => onImageOpen(imagePreview, msg.file || tr("Прикреплённое изображение"), msg.imageAttachment)}
                        onContextMenu={event => onImageContextMenu(event, imagePreview)}
                        title={tr("Открыть изображение")}
                    >
                        <img
                            src={imagePreview}
                            alt={msg.file || tr("Прикреплённое изображение")}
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
                        {msg.generatedFile && <button className="message-file-action message-generated-file" title={msg.generatedFile.path}
                            onClick={async()=>{try{if(!ipcRenderer) throw new Error(tr("Команда доступна в настольной Vera"));const file=msg.generatedFile!;if(isOfficePath(file.path)){requestOffice(file.path);return;}await ipcRenderer.invoke(/\.py$/i.test(file.name)?'workspace-reveal-item':'workspace-open-file',file.path);}catch(e){window.alert(String(e));}}}>
                            <FolderOpen size={14}/>{msg.generatedFile.name} · {formatFileSize(msg.generatedFile.size)}</button>}
                        {!msg.generatedFile && docPath && (
                            <div className={`flex flex-wrap gap-1.5 mt-2 pt-2 border-t ${isLightMode ? 'border-gray-200' : 'border-white/5'}`}>
                                <button
                                    onClick={async () => {
                                        try {
                                            if (!ipcRenderer) throw new Error(tr("Команда доступна в настольной Vera"));
                                            await ipcRenderer.invoke('workspace-reveal-item', docPath);
                                        } catch (error) {
                                            window.alert(
                                                fmt("Не удалось открыть папку: {0}", [error instanceof Error ? error.message : String(error)]),
                                            );
                                        }
                                    }}
                                    className="message-file-action"
                                    title={docPath}
                                >
                                    <FolderOpen size={12} />
                                    {tr("Открыть папку с файлом")}
                                </button>
                            </div>
                        )}
                        {msg.tokensPerSecond && msg.tokensPerSecond > 0 && (
                            <div className="assistant-speed-meter" title={tr("Скорость генерации по данным модели")}>
                                {msg.tokensPerSecond.toFixed(1)} {tr("ток/с")}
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
    onRewind,
}: MessageProps & {onRewind?: (msg: Message) => void}) {
    const showActions = msg.role === 'user' && msg.storedId != null && !!onRewind;
    const rowClassName = `vera-workspace-message-row flex ${msg.role === 'user' ? 'justify-end' : 'justify-start'}${showActions ? ' has-rewind-actions' : ''}`;
    return (
        <div className={rowClassName} data-streaming={msg.streaming || undefined} data-message-id={msg.storedId}>
            <MessageBubble
                msg={msg}
                isLightMode={isLightMode}
                onImageOpen={onImageOpen}
                onImageContextMenu={onImageContextMenu}
            />
            {showActions && <MessageRewindActions onChoose={() => onRewind?.(msg)}/>}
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
        <dialog ref={dialogRef} className="image-preview-overlay no-drag-region" aria-label={tr("Просмотр изображения")}
            onClick={event => { if (event.target === event.currentTarget) onClose(); }}
            onCancel={event => { event.preventDefault(); onClose(); }}>
            <button type="button" className="image-preview-close" onClick={onClose} title={tr("Закрыть просмотр")} aria-label={tr("Закрыть просмотр")}>
                <X size={20} />
            </button>
            <img
                src={image.src}
                alt={image.alt || tr("Изображение")}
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
                {tr("Скопировать")}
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
    onEnterDirectory,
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
    onEnterDirectory: (path: string) => void;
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
            {entry.isDirectory ? (
                <div className="workspace-directory-line" style={{ paddingLeft: 8 + depth * 15 }}>
                    <button type="button" className="workspace-tree-expand" aria-expanded={isExpanded}
                        aria-label={(isExpanded ? tr("Свернуть папку", "Collapse folder") : tr("Раскрыть папку", "Expand folder")) + ': ' + entry.name}
                        onClick={() => onToggleDirectory(entry)} onContextMenu={event => onFileMenu(event, entry.path)}>
                        {isLoading ? <RefreshCw size={12} className="workspace-spin" /> : isExpanded ? <ChevronDown size={12} /> : <ChevronRight size={12} />}
                    </button>
                    <button type="button" className="workspace-tree-row is-directory" onClick={() => onEnterDirectory(entry.path)}
                        onContextMenu={event => onFileMenu(event, entry.path)}
                        onKeyDown={event => {
                            if (isFileMenuKey(event)) onFileMenu(event, entry.path);
                            else if (event.key === 'Enter') { event.preventDefault(); onEnterDirectory(entry.path); }
                            else if ((event.key === 'ArrowRight' && !isExpanded) || (event.key === 'ArrowLeft' && isExpanded)) {
                                event.preventDefault(); onToggleDirectory(entry);
                            }
                        }} title={entry.path} aria-label={tr("Перейти в папку", "Open folder") + ': ' + entry.name}>
                        <Folder size={14} /><span className="workspace-tree-name">{entry.name}</span>
                    </button>
                </div>
            ) : (
                <button type="button" className="workspace-tree-row is-file"
                    style={{ paddingLeft: 8 + depth * 15 }} draggable onDragStart={handleDragStart}
                    onDoubleClick={() => onOpenFile(entry)}
                    onContextMenu={event => onFileMenu(event, parentPath)}
                    onKeyDown={event => {
                        if (isFileMenuKey(event)) onFileMenu(event, parentPath);
                        else if (event.key === 'Enter') { event.preventDefault(); onOpenFile(entry); }
                    }} title={entry.path}>
                    <span className="workspace-tree-chevron" /><FileIcon size={14} />
                    <span className="workspace-tree-name">{entry.name}</span>
                </button>
            )}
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
                    onEnterDirectory={onEnterDirectory}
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
function commitWorkspaceDirectory(selected: string) {
    localStorage.setItem(WORKSPACE_DIRECTORY_STORAGE_KEY, selected);
    window.dispatchEvent(new Event(directoryEvent));
}

function WorkspacePanel({
    officeTarget, onOfficeBack, contextHost, contextAvailable,
    terminalRequest,
    mode,
    onModeChange,
    visible,
    browserVisible,
    session,
    onClose,
}: {
    contextHost: (host: HTMLDivElement|null) => void;
    contextAvailable: boolean;
    officeTarget: OfficeTarget | null;
    onOfficeBack: () => void;
    terminalRequest: TerminalOpenRequest | null;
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
    // The virtual drive list is a view, not a workspace grant. Preserve the last real folder.
    const [showDrives, setShowDrives] = useState(!rootPath);
    const [drives, setDrives] = useState<{name: string; path: string}[]>([]);
    const [navigating, setNavigating] = useState(false);
    const [loadingDrives, setLoadingDrives] = useState(false);
    const navigation = useRef(0);
    const focusNavigation = useRef(false);
    const browsingDrives = showDrives || !rootPath;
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
    }, [rootPath, browsingDrives, mode, visible, closeFileMenu, closeCreateFile]);

    useEffect(() => {
        ++navigation.current;
        setNavigating(false);
        setShowDrives(!rootPath);
        setFileError('');
    }, [rootPath]);

    useEffect(() => () => { ++navigation.current; }, []);

    const refreshDrives = useCallback(async () => {
        if (!ipcRenderer) return;
        setLoadingDrives(true);
        setFileError('');
        try {
            setDrives(await ipcRenderer.invoke<{name: string; path: string}[]>('workspace-list-drives'));
        } catch (reason) {
            setFileError(workspaceFolderError(String(reason)));
        } finally {
            setLoadingDrives(false);
        }
    }, []);

    useEffect(() => {
        if (browsingDrives && visible && mode === 'files') void refreshDrives();
    }, [browsingDrives, visible, mode, refreshDrives]);

    useLayoutEffect(() => {
        if (!focusNavigation.current) return;
        focusNavigation.current = false;
        const tree = panel.current?.querySelector<HTMLElement>(".workspace-tree");
        (tree?.querySelector<HTMLElement>(".workspace-parent-row, .workspace-drive-row") || tree)?.focus({ preventScroll: true });
    }, [rootPath, browsingDrives]);

    async function navigateFolder(target: string | null, fromParent = false) {
        if (!ipcRenderer || navigating) return;
        const id = ++navigation.current;
        const before = currentDirectory();
        setNavigating(true);
        setFileError('');
        try {
            const path = fromParent && before ? await ipcRenderer.invoke<string | null>('workspace-parent-folder', before) : target;
            if (id !== navigation.current || currentDirectory() !== before) return;
            if (!path) {
                focusNavigation.current = true;
                setShowDrives(true);
                return;
            }
            const confirmed = await ipcRenderer.invoke<string>('workspace-confirm-folder', path);
            if (id !== navigation.current || currentDirectory() !== before) return;
            focusNavigation.current = true;
            setShowDrives(false);
            if (before !== confirmed) {
                setRootEntries([]);
                setDirectoryChildren({});
                setExpandedPaths(new Set());
                commitWorkspaceDirectory(confirmed);
            }
        } catch (reason) {
            if (id === navigation.current) setFileError(workspaceFolderError(String(reason)));
        } finally {
            if (id === navigation.current) setNavigating(false);
        }
    }

    const loadDirectory = useCallback(async (directoryPath: string) => {
        if (!ipcRenderer || !directoryPath) return [];
        return await ipcRenderer.invoke('workspace-list-directory', directoryPath) as WorkspaceEntry[];
    }, []);

    const refreshRoot = useCallback(async () => {
        if (!rootPath || browsingDrives) return;
        setFileError('');
        setLoadingPaths(previous => new Set(previous).add(rootPath));
        try {
            const entries = await loadDirectory(rootPath);
            if (currentDirectory() !== rootPath) return;
            setRootEntries(entries);
            setDirectoryChildren({});
            setExpandedPaths(new Set());
        } catch (error) {
            if (currentDirectory() !== rootPath) return;
            setFileError(error instanceof Error ? error.message : tr("Не удалось прочитать папку"));
        } finally {
            setLoadingPaths(previous => {
                const next = new Set(previous);
                next.delete(rootPath);
                return next;
            });
        }
    }, [loadDirectory, rootPath, browsingDrives]);

    useEffect(() => {
        setRootEntries([]);
        setExpandedPaths(new Set());
        setDirectoryChildren({});
        if (rootPath && !browsingDrives) void refreshRoot();
    }, [refreshRoot, rootPath, browsingDrives]);

    useEffect(() => {
        let current = true;
        const refreshFiles = () => {
            if (rootPath && !browsingDrives) void loadDirectory(rootPath).then(entries => {
                if (current) setRootEntries(entries);
            }).catch(() => { /* Keep the last listing until manual refresh. */ });
        };
        window.addEventListener('vera-workspace-files-changed', refreshFiles);
        return () => {
            current = false;
            window.removeEventListener('vera-workspace-files-changed', refreshFiles);
        };
    }, [loadDirectory, rootPath, browsingDrives]);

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
                if (currentDirectory() !== rootPath) return;
                setDirectoryChildren(previous => ({ ...previous, [entry.path]: entries }));
            } catch (error) {
                if (currentDirectory() === rootPath) setFileError(error instanceof Error ? error.message : tr("Не удалось прочитать папку"));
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
        if (isOfficePath(entry.path)) { requestOffice(entry.path, rootPath); return; }
        try {
            await ipcRenderer.invoke('workspace-open-file', entry.path);
        } catch (error) {
            setFileError(error instanceof Error ? error.message : tr("Не удалось открыть файл"));
        }
    };

    const showFileMenu = (event: FileMenuEvent, directory: string) => {
        if (!rootPath || !ipcRenderer || browsingDrives) return;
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
        if (!ipcRenderer || currentDirectory() !== target.root) throw new Error(tr("Рабочая папка изменилась."));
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
            setFileError(tr("Файл создан. Не удалось обновить содержимое папки."));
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
            <div className="workspace-resize-handle" role="separator" aria-label={tr("Ширина рабочей панели")} aria-orientation="vertical" tabIndex={0}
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
                <Menu size={14} strokeWidth={1.8} aria-hidden="true" />
            </div>
            <div className="workspace-panel-tabs">
                <button type="button" className={mode === 'files' ? 'active' : ''} onClick={() => {onOfficeBack();onModeChange('files');}} title={tr("Файлы")}>
                    <FolderOpen size={16} />
                </button>
                <button type="button" className={mode === 'terminal' ? 'active' : ''} onClick={() => onModeChange('terminal')} title="CMD">
                    <TerminalSquare size={16} />
                </button>
                {ipcRenderer && <button type="button" className={mode === 'browser' ? 'active' : ''} onClick={() => onModeChange('browser')} title={tr("Браузер")} aria-label={tr("Браузер")}>
                    <Globe2 size={16} />
                </button>}
                {contextAvailable && <button type="button" className={mode === 'context' ? 'active ctx-panel-tab' : 'ctx-panel-tab'} onClick={() => onModeChange('context')} title={tr('Контекст','Context')} aria-label={tr('Контекст','Context')} aria-pressed={mode === 'context'}>
                    <span className="ctx-tab-glyph" aria-hidden="true"/>{mode === 'context' && tr('Контекст','Context')}
                </button>}
                {mode === 'context' && <button className="ctx-close-panel" type="button" aria-label={tr('Закрыть панель контекста','Close context panel')} onClick={()=>{onClose();requestAnimationFrame(()=>document.querySelector<HTMLButtonElement>('.ctx-trigger')?.focus({preventScroll:true}));}}><X size={15}/></button>}
            </div>
            {mode === 'context' && visible && <div ref={contextHost} className="ctx-panel-host"/>}

            {mode === 'files' && officeTarget ? (visible && <Suspense fallback={<div className="workspace-navigation-status">{tr('Загрузка…','Loading…')}</div>}>
                <OfficePreview key={officeTarget.path} root={officeTarget.root} path={officeTarget.path} onBack={()=>{
                    onOfficeBack(); requestAnimationFrame(()=>panel.current?.querySelector<HTMLButtonElement>('.workspace-tree button[title="'+CSS.escape(officeTarget.path)+'"]')?.focus({preventScroll:true}));
                }}/></Suspense>) : mode === 'files' ? (
                <div className="workspace-files-view" onContextMenu={event => showFileMenu(event, rootPath)}>
                    <div className="workspace-panel-heading">
                        <div>
                            <strong title={browsingDrives ? undefined : rootPath}>{browsingDrives ? tr("Этот компьютер", "This PC") : rootName}</strong>
                        </div>
                        <div className="workspace-heading-actions">
                            {!browsingDrives && rootPath && (
                                <>
                                    <button type="button" onClick={() => setCreateTarget({ root: rootPath, directory: rootPath })}
                                        title={tr("Создать файл")} aria-label={tr("Создать файл")}>
                                        <FilePlus2 size={14} />
                                    </button>
                                    <button type="button" onClick={refreshRoot} title={tr("Обновить")}>
                                        <RefreshCw size={14} />
                                    </button>
                                    <button type="button" onClick={() => ipcRenderer?.invoke('workspace-open-file', rootPath)}
                                        title={tr("Открыть в проводнике")}>
                                        <ExternalLink size={14} />
                                    </button>
                                    <button type="button" className="workspace-drives-button" onClick={() => navigateFolder(null)}
                                        disabled={navigating} title={tr("Диски", "Drives")} aria-label={tr("Перейти к дискам", "Go to drives")}>
                                        <HardDrive size={14} />
                                    </button>
                                </>
                            )}
                            {browsingDrives && <>
                                <button type="button" onClick={refreshDrives} title={tr("Обновить")} disabled={loadingDrives}><RefreshCw size={14} /></button>
                                {rootPath && <button type="button" className="workspace-return-folder" disabled={navigating}
                                    onClick={() => navigateFolder(rootPath)} title={tr("Вернуться в рабочую папку", "Return to workspace")}>
                                    <FolderOpen size={14}/>
                                </button>}
                            </>}
                        </div>
                    </div>
                    {fileError && <div role="alert" className="workspace-panel-error">{fileError}</div>}
                    <div className="workspace-tree" tabIndex={-1} aria-busy={navigating || loadingDrives}>
                        {!browsingDrives && rootPath ? <button type="button" className="workspace-tree-row workspace-parent-row"
                            onClick={() => navigateFolder(null, true)} disabled={navigating}
                            onKeyDown={event => { if (event.key === 'Enter') { event.preventDefault(); void navigateFolder(null, true); } }}
                            title={tr("На уровень выше", "Up one level")} aria-label={tr("На уровень выше", "Up one level")}>
                            <span className="workspace-tree-chevron" aria-hidden="true"/><span className="workspace-tree-name">../</span>
                        </button> : null}
                        {browsingDrives ? <>
                            {loadingDrives && !drives.length && <div className="workspace-navigation-status" role="status">{tr("Загрузка…", "Loading…")}</div>}
                            {drives.map(drive => <button key={drive.path} type="button" className="workspace-tree-row workspace-drive-row"
                                disabled={navigating} title={drive.path} onClick={() => navigateFolder(drive.path)}
                                onKeyDown={event => { if (event.key === 'Enter') { event.preventDefault(); void navigateFolder(drive.path); } }}>
                                <span className="workspace-tree-chevron" /><HardDrive size={15}/><span className="workspace-tree-name">{drive.name}</span>
                            </button>)}
                        </> : rootEntries.map(entry => (
                            <WorkspaceTreeRow
                                key={entry.path}
                                entry={entry}
                                parentPath={rootPath}
                                depth={0}
                                expandedPaths={expandedPaths}
                                directoryChildren={directoryChildren}
                                loadingPaths={loadingPaths}
                                onToggleDirectory={toggleDirectory}
                                onEnterDirectory={navigateFolder}
                                onOpenFile={openFile}
                                onFileMenu={showFileMenu}
                            />
                        ))}
                    </div>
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
                <Suspense fallback={<div className="workspace-panel-error">{tr("Загрузка терминала...")}</div>}>
                    <WorkspaceTerminal active={visible && mode === 'terminal'} request={terminalRequest} />
                </Suspense>
            )}
            {mode === 'browser' && (
                <Suspense fallback={<div className="workspace-panel-error">{tr("Загрузка панели…")}</div>}>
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
            setError(loadError instanceof Error ? loadError.message : tr("Не удалось загрузить проекты"));
        } finally {
            setLoading(false);
        }
    }, []);

    useEffect(() => {
        refresh();
    }, [refresh]);

    const trashProject = useCallback(async (project: ProjectEntry) => {
        if (!ipcRenderer || !window.confirm(fmt("Переместить «{0}» в корзину?", [project.name]))) return;
        setDeletingPath(project.path);
        setError('');
        try {
            await ipcRenderer.invoke('projects-trash', project.path);
            setProjects(current => current.filter(item => item.path !== project.path));
        } catch (deleteError) {
            setError(deleteError instanceof Error ? deleteError.message : tr("Не удалось удалить проект"));
        } finally {
            setDeletingPath(null);
        }
    }, []);

    return (
        <section className="projects-view no-drag-region">
            {error && <div className="workspace-panel-error">{error}</div>}
            <div className="projects-inline-actions">
                <button type="button" onClick={refresh} title={tr("Обновить")}><RefreshCw size={15} /></button>
                <button type="button" onClick={onClose} title={tr("Закрыть")}><X size={16} /></button>
            </div>
            {loading ? (
                <div className="projects-empty">{tr("Загрузка проектов...")}</div>
            ) : projects.length === 0 ? (
                <div className="projects-empty">
                    <FileStack size={28} />
                    <strong>{tr("Проектов пока нет")}</strong>
                    <span>{tr("Созданные презентации появятся здесь автоматически.")}</span>
                </div>
            ) : (
                <div className="projects-grid">
                    {projects.map(project => (
                        <article className="project-card" key={project.path}>
                            <div className="project-card-icon"><FileStack size={20} /></div>
                            <div className="project-card-copy">
                                <strong title={project.name}>{project.name.replace(/\.pptx$/i, '')}</strong>
                                <span>{formatFileSize(project.size)} · {new Date(project.updatedAt).toLocaleString(intlLocale())}</span>
                            </div>
                            <div className="project-card-actions">
                                <button type="button" onClick={() => ipcRenderer?.invoke('workspace-open-file', project.path)}>
                                    {tr("Открыть")}
                                </button>
                                <button type="button" onClick={() => ipcRenderer?.invoke('workspace-reveal-item', project.path)}>
                                    {tr("В проводнике")}
                                </button>
                                <button
                                    type="button"
                                    className="danger"
                                    disabled={deletingPath === project.path}
                                    onClick={() => void trashProject(project)}
                                >
                                    <Trash2 size={12} />
                                    {deletingPath === project.path ? tr("Удаление...") : tr("Удалить")}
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
            setError(loadError instanceof Error ? loadError.message : tr("Не удалось загрузить skills"));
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
                    <h2>{tr("Навыки")}</h2>
                    <span>{loading ? tr("Загрузка...") : fmt("{0} установлено", [skills.length])}</span>
                </div>
                <div className="skills-header-actions">
                    <button type="button" onClick={() => void refresh()} title={tr("Обновить")}><RefreshCw size={15} /></button>
                    <button type="button" onClick={onClose} title={tr("Закрыть")}><X size={16} /></button>
                </div>
            </div>
            {error && <div className="workspace-panel-error">{error}</div>}
            {loading ? (
                <div className="skills-empty">{tr("Загрузка skills...")}</div>
            ) : skills.length === 0 ? (
                <div className="skills-empty">
                    <BookOpen size={28} />
                    <strong>{tr("Установленных skills пока нет")}</strong>
                    <span>{tr("Добавьте навык в папку Vera/skills, чтобы он появился здесь.")}</span>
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
                                    {skill.source === 'user' ? tr("Пользовательский") : tr("Встроенный")}
                                </span>
                            </div>
                            <p>{skill.description || tr("Описание навыка не указано.")}</p>
                            <div className="skill-card-meta">
                                {skill.model_profile && <span>{tr("Модель:")} {skill.model_profile}</span>}
                                {skill.activation && <span>{tr("Активация:")} {skill.activation}</span>}
                            </div>
                            {skill.allowed_tools.length > 0 && (
                                <div className="skill-tools">
                                    <span className="skill-tools-label"><Wrench size={12} /> {tr("Инструменты")}</span>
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
    const [contextHost,setContextHost]=useState<HTMLDivElement|null>(null);
    const toggleContext=()=>{ hideCompactSidebar(); setWorkspacePanelOpen(!(workspacePanelMode==='context' && workspacePanelOpen)); setWorkspacePanelMode('context'); };
    const [workspacePanelOpened, setWorkspacePanelOpened] = useState(false);
    const [officeTarget,setOfficeTarget]=useState<OfficeTarget|null>(null);
    useEffect(()=>{setOfficeTarget(null);},[workspacePath,activeSessionId]);
    useEffect(()=>{
        const open=(event:Event)=>{const t=(event as CustomEvent<OfficeTarget>).detail;if(!t||!isOfficePath(t.path))return;
            if(window.innerWidth<=820)setSessionsPanelOpen(false);setOfficeTarget(t);setWorkspacePanelMode('files');setWorkspacePanelOpen(true);};
        window.addEventListener(officeEvent,open);return ()=>window.removeEventListener(officeEvent,open);
    },[]);
    const [terminalPanelRequest, setTerminalPanelRequest] = useState<TerminalOpenRequest | null>(null);
    const chooseDirectory = () => { hideCompactSidebar(); setOfficeTarget(null); setWorkspacePanelMode('files'); setWorkspacePanelOpen(true); };
    useEffect(() => {
        if (workspacePanelOpen) setWorkspacePanelOpened(true);
    }, [workspacePanelOpen]);
    const [projectsOpen, setProjectsOpen] = useState(false);
    const [skillsOpen, setSkillsOpen] = useState(false);
    const [notesOpen, setNotesOpen] = useState(false);
    const [input, setInput] = useState('');
    const [status, setStatus] = useState('listening');
    const leaveSettings = useRef<LeaveSettings>(async () => {});
    const [isSettingsOpen, setIsSettingsOpen] = useState(false);
    const [isConnected, setIsConnected] = useState(false);
    const [isAgentReady, setIsAgentReady] = useState(false);
    const [isSessionHydrated, setIsSessionHydrated] = useState(!activeSessionId);
    const [agentRuntime, setAgentRuntime] = useState<AgentRuntimeState | null>(null);
    const [automationRevision, setAutomationRevision] = useState(0);
    const [reminderNotice, setReminderNotice] = useState<{ timer: boolean; background?: boolean; message: string } | null>(null);
    const modelFailure = agentRuntime?.components.llm.status === 'error'
        ? agentRuntime.components.llm.error || tr("Не удалось запустить модель.")
        : null;
    const startupFailure = modelFailure;
    const modelStarting = isConnected && !startupFailure && agentRuntime?.components.llm.status === 'starting';
    const composerAvailable = isAgentReady || modelStarting;
    const [isMaximized, setIsMaximized] = useState(false);
    const chatPreferences = useInterfacePreferences();
    const [logsOpen, setLogsOpen] = useState(chatPreferences.logsOnStart);
    useEffect(() => setLogsOpen(chatPreferences.logsOnStart), [chatPreferences.logsOnStart]);
    const [logs, setLogs] = useState<LogEntry[]>([]);
    const visibleLogs = useMemo(() => logs.filter(row => !row.sessionId || row.sessionId === activeSessionId), [logs, activeSessionId]);
    const journalRef = useRef(new TurnLogBuffer());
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
    const [pendingRewind,setPendingRewind] = useState<PendingMessageRewind|null>(null);
    const pendingRewindRef = useRef<PendingMessageRewind|null>(null);
    const updatePendingRewind=useCallback((pending:PendingMessageRewind|null)=>{
        pendingRewindRef.current=pending;setPendingRewind(pending);
    },[]);
    const [rewindAttachment,setRewindAttachment] = useState<RewindDraftAttachment|null>(null);
    const [rewindNotice,setRewindNotice] = useState<string | null>(null);
    const [rewindBusy,setRewindBusy] = useState<'start'|'cancel'|'submit'|null>(null);
    const rewindBusyRef=useRef(false);
    const [rewindSyncKey,setRewindSyncKey]=useState<string|null>(null);
    const [rewindSyncRevision,setRewindSyncRevision]=useState(0);
    const rewindSyncTicketRef=useRef(0);
    const rewindUiScopeRef=useRef('');
    const rewindDraftsRef=useRef(new Map<string,RewindDraftMemory>());
    const rewindSubmittingRef=useRef<string|null>(null);
    const [historyRevision,setHistoryRevision] = useState(0);
    const rewoundRangesRef = useRef<Array<{session:string;first:number;last:number;token:string}>>([]);
    const fileInputRef = useRef<HTMLInputElement | null>(null);
    const composerInputRef = useRef<HTMLInputElement | HTMLTextAreaElement | null>(null);
    const [mentionCaret, setMentionCaret] = useState<number | null>(null);
    const [emptyCompaction, setEmptyCompaction] = useState(0);
    const [skillCatalog, setSkillCatalog] = useState<SkillEntry[] | null>(null);
    const [skillCatalogError, setSkillCatalogError] = useState(false);
    const [skillIndex, setSkillIndex] = useState(0);
    const skillListId = useId();
    const commandListId = useId();
    const { locale: composerLocale } = useVeraLocale();
    const compactSuggestion = mentionCaret === input.length && isSessionHydrated ? suggestCompact(input, composerLocale) : null;
    const completeCompact = (suggestion: string) => {
        setInput(suggestion);
        setMentionCaret(null);
        window.requestAnimationFrame(() => { composerInputRef.current?.focus(); composerInputRef.current?.setSelectionRange(suggestion.length, suggestion.length); });
    };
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
    const activePending = pendingRewind?.session===activeSessionId ? pendingRewind:null;
    const pendingMismatch=!!activePending&&(activePending.result.scope_mismatch||!sameWorkspace(activePending.result.workspace,workspacePath));
    const rewoundScope=activePending&&!pendingMismatch?{session:activePending.session,workspace:workspacePath}:null;
    const activeRewindAttachment=rewoundScope?rewindAttachment:null;
    const hasDraftAttachment=!!attachedFile||!!activeRewindAttachment;
    const timelineKey=JSON.stringify([activeSessionId,workspacePath,historyRevision]);
    const [reportedScope,setReportedScope]=useState<SnapshotScope|null>(null);
    const timelineScope=reportedScope?.key===timelineKey&&isSessionHydrated?reportedScope:null;
    const compactMarkers=useMarkers(timelineScope);
    const rewindScopeKey=JSON.stringify([activeSessionId,workspacePath]);
    const rewindStateReady=!activeSessionId||rewindSyncKey===rewindScopeKey;
    const rewindCanCompose=rewindStateReady&&!rewindBusy&&!pendingMismatch&&!activePending?.result.recovering;
    useEffect(() => { if (attachedFile) setRewindAttachment(null); },[attachedFile]);
    useEffect(()=>{
        if(!activePending||pendingMismatch)return;
        const memory=rewindDraftsRef.current.get(activePending.result.undo_token);
        if(memory)memory.staged={text:input,file:attachedFile,attachment:rewindAttachment};
    },[activePending,pendingMismatch,input,attachedFile,rewindAttachment]);
    const installRewindDraft=useCallback((draft:RewindDraftSnapshot)=>{
        setInput(draft.text);setAttachedFile(draft.file);setRewindAttachment(draft.attachment);
        setMentionCaret(null);if(fileInputRef.current)fileInputRef.current.value='';
    },[]);
    const markRewindRange=useCallback((session:string,result:RewindResult)=>{
        if(Number.isSafeInteger(result.removed_through_id)&&!rewoundRangesRef.current.some(range=>range.token===result.undo_token))
            rewoundRangesRef.current=[...rewoundRangesRef.current,{session,first:result.message_id,last:result.removed_through_id,token:result.undo_token}].slice(-256);
    },[]);
    useEffect(()=>{
        const key=rewindScopeKey,session=activeSessionId,workspace=workspacePath;
        const changed=rewindUiScopeRef.current!==key;
        rewindUiScopeRef.current=key;
        const ticket=++rewindSyncTicketRef.current;
        const previous=pendingRewindRef.current;
        if(changed){
            setRewindNotice(null);
            if(previous&&(previous.session!==session||!sameWorkspace(previous.result.workspace,workspace)))
                installRewindDraft({text:'',file:null,attachment:null});
            if(previous&&previous.session!==session)updatePendingRewind(null);
        }
        setRewindSyncKey(null);
        if(!session||!isConnected)return;
        if(rewindBusyRef.current)return;
        let live=true;
        const latest=()=>live&&ticket===rewindSyncTicketRef.current&&activeSessionIdRef.current===session
            &&sameWorkspace(currentDirectory(),workspace);
        void loadRewindState({session,workspace}).then(result=>{
            if(!latest())return;
            const old=pendingRewindRef.current;
            if(result?.undo_token){
                markRewindRange(session,result);
                let memory=rewindDraftsRef.current.get(result.undo_token);
                if(!memory){
                    memory={prior:{text:'',file:null,attachment:null},staged:rewindDraftFor(session,result)};
                    rewindDraftsRef.current.set(result.undo_token,memory);
                }
                updatePendingRewind({session,result});
                if(!result.scope_mismatch&&(old?.result.undo_token!==result.undo_token||changed||old?.result.scope_mismatch))
                    installRewindDraft(memory.staged);
            }else if(old?.session===session){
                rewindDraftsRef.current.delete(old.result.undo_token);
                updatePendingRewind(null);
                setRewindAttachment(null);
            }
            setRewindSyncKey(key);
        }).catch(()=>{
            if(!latest())return;
            // Do not guess whether a reversible rewind still exists after an uncertain IPC result.
            setRewindNotice(tr('Не удалось проверить откат. Повторите проверку.','Unable to check rewind. Retry.'));
        });
        return ()=>{live=false;};
    },[rewindScopeKey,activeSessionId,workspacePath,isConnected,rewindSyncRevision,installRewindDraft,updatePendingRewind,markRewindRange]);
    const [draftImage, setDraftImage] = useState<{ file: File; src: string } | null>(null);
    const attachmentPreviewUrl = draftImage && draftImage.file === attachedFile ? draftImage.src : null;
    const [voiceStarting, setVoiceStarting] = useState(false);
    const [voicePartial, setVoicePartial] = useState('');
    const manualVoiceSession = useRef<string | null>(null);
    const clearVoicePreview = useCallback(() => {
        manualVoiceSession.current = null;
        setVoicePartial('');
    }, []);
    const [miniMicRequest, setMiniMicRequest] = useState<number | null>(null);
    const voiceStartRef = useRef(false);
    const [renderWindow, setRenderWindow] = useState(120);
    const streamDraftsRef = useRef(new Map<string, { sessionId: string | null; message: Message }>());
    const closedStreamsRef = useRef(new Set<string>());
    const chunkFlushRafRef = useRef<number | null>(null);
    const ignoreLateChunksRef = useRef(false);
    const logSequenceRef = useRef(0);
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
        sessionId: string | null = activeSessionIdRef.current,
        taskId?: string,
    ) => {
        const entry: LogEntry = {
            id: ++logSequenceRef.current,
            time: new Date().toLocaleTimeString(intlLocale(), {
                hour: '2-digit',
                minute: '2-digit',
                second: '2-digit',
            }),
            level, text: diagnosticText(text) ?? text, detail: diagnosticText(detail), sessionId, taskId,
        };
        setLogs(prev => addEntry(prev, entry));
    }, []);



    useEffect(() => {
        if (!ipcRenderer) return;
        const receiveUpdate = (_event: unknown, data: LlamaUpdateInfo | null) => {
            if (!data || data.status !== 'ok' || llamaUpdateBusyRef.current) return;
            setLlamaUpdate(previous => previous?.installed ? previous : data);
            const tag = data.latest?.tag;
            if (data.update_available && tag && llamaUpdateNotifiedRef.current !== tag) {
                llamaUpdateNotifiedRef.current = tag;
                appendLog(fmt("Доступно обновление llama.cpp {0}", [tag]), 'info');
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

    const switchPanel = (section: 'home' | 'schedule') => {
        if (!isSettingsOpen) openSettingsSection(section);
        else void leaveSettings.current((settingsInitialSection === 'schedule') === (section === 'schedule')
            ? undefined : () => openSettingsSection(section));
    };

    const attachWorkspaceFile = useCallback(async (filePath: string) => {
        if (!ipcRenderer || !filePath) return;
        try {
            const result = await ipcRenderer.invoke<{ name: string; data: ArrayBuffer }>('workspace-read-file', filePath);
            const file = new File([result.data], result.name, {
                type: getImageMimeType(result.name) || 'application/octet-stream',
                lastModified: Date.now(),
            });
            setAttachedFile(file);
            appendLog(tr("Файл прикреплён"), 'success', result.name);
        } catch (error) {
            appendLog(
                tr("Не удалось прикрепить файл"),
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
        appendLog(tr("Файл прикреплён"), 'success', file.name);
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
        clearVoicePreview();
        agentRef.current?.send({ type: 'voice_stop' });
    }, [clearVoicePreview]);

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
                pushSystemMessage(tr("Можно прикрепить непустой файл размером до 20 МиБ."));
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
                isClipboardImage ? tr("Изображение вставлено из буфера") : tr("Файл вставлен из буфера"),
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
                    pushSystemMessage(fmt("Ошибка переключения сессии: {0}", [error.message]));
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
            appendLog(fmt("Не удалось загрузить ранние сообщения: {0}", [String(error)]), 'error');
        } finally {
            setLoadingOlder(false);
        }
    }, [activeSessionId, appendLog, hasMoreHistory, historyCursor, loadingOlder]);
    const hasActiveStreamingMessage = useMemo(
        () => visibleMessages.some(message => message.role === 'assistant' && message.streaming),
        [visibleMessages],
    );
    const updateDialog = useRef<HTMLDialogElement>(null);
    const [updatePrompt, setUpdatePrompt] = useState<'install' | 'restart' | null>(null);
    const updateTag = llamaUpdate?.latest?.tag || (llamaUpdate?.latest?.build ? `b${llamaUpdate.latest.build}` : tr("новая сборка"));
    useLayoutEffect(() => {
        if (updatePrompt) updateDialog.current?.showModal();
    }, [updatePrompt]);

    const installLlamaUpdate = useCallback(async () => {
        if (!llamaUpdate?.update_available || llamaUpdateBusyRef.current) return;
        const latest = updateTag;

        llamaUpdateBusyRef.current = true;
        setLlamaUpdating(true);
        appendLog(fmt("Обновляю llama.cpp до {0}", [latest]), 'info');
        pushSystemMessage(fmt("Обновляю llama.cpp до {0}. Это может занять пару минут.", [latest]));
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
                throw new Error(data.error || tr("Не удалось установить обновление."));
            }
            if (data.status === 'busy') {
                throw new Error(data.error || tr("Обновление уже выполняется."));
            }
            if (!data.installed && data.update_available) {
                setLlamaUpdate(data);
                pushSystemMessage(fmt("Доступна другая сборка llama.cpp {0}. Подтвердите установку ещё раз.", [data.latest?.tag || '']));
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
                appendLog(fmt("llama.cpp {0} подготовлен к следующему запуску", [latest]), 'success');
                pushSystemMessage(fmt("llama.cpp {0} установлен. Перезапустите Vera, чтобы применить новую версию.", [latest]));
                return;
            }
        } catch (error: any) {
            const message = error?.message || String(error);
            appendLog(tr("Не удалось обновить llama.cpp"), 'error', message);
            pushSystemMessage(fmt("Не удалось обновить llama.cpp: {0}", [message]));
        } finally {
            llamaUpdateBusyRef.current = false;
            setLlamaUpdating(false);
        }
    }, [appendLog, llamaUpdate, updateTag, pushSystemMessage]);
    const checkRustRuntimeRelease = useCallback(async () => {
        if (llamaUpdateBusyRef.current) return;
        if (llamaUpdate?.installed) {
            if (activeTaskId) {
                pushSystemMessage(tr("Дождитесь завершения ответа перед перезапуском Vera."));
            } else if (ipcRenderer) {
                setUpdatePrompt('restart');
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
            pushSystemMessage(fmt("Не удалось проверить релиз llama.cpp. {0}", [message]));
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
        const journal = journalRef.current;
        return connectAgent(
            {
                onOpen: (connection) => {
                    agentRef.current = connection;
                    setAgentRuntime(null);
                    setIsConnected(prev => (prev ? prev : true));
                    agentReadyRef.current = false;
                    setIsAgentReady(false);
                    appendLog(tr("Соединение с Vera установлено"), 'success');
                    const selectedSession = activeSessionIdRef.current;
                    if (selectedSession) {
                        sessionLoadRef.current = null;
                        void selectSession(selectedSession).catch(error => {
                            appendLog(tr("Не удалось восстановить историю после переподключения"), 'error', String(error));
                        });
                    }
                },
                onError: () => {
                    clearVoicePreview();
                    setIsConnected(prev => (prev ? false : prev));
                    agentReadyRef.current = false;
                    setIsAgentReady(false);
                    appendLog(tr("Ошибка соединения с сервером"), 'error');
                },
                onClose: () => {
                    clearVoicePreview();
                    voiceStartRef.current = false;
                    setVoiceStarting(false);
                    for (const request of browserRequests.values()) request.abort();
                    browserRequests.clear();
                    setIsConnected(prev => (prev ? false : prev));
                    agentReadyRef.current = false;
                    setIsAgentReady(false);
                    setChatTasks({});
                    streamDraftsRef.current.clear();
                    journal.clear();
                    closedStreamsRef.current.clear();
                    stoppingTasksRef.current.clear();
                    runningTaskRef.current = null;
                    setStatus('idle');
                    clearStreamingResponse();
                    appendLog(tr("Соединение потеряно. Переподключаюсь..."), 'error');
                },
                onMessage: (data) => {
                    try {

                        const taskId = typeof data.task_id === 'string' ? data.task_id : '';
                        if (data.type==='chat' && Number.isSafeInteger(data.message_id) && rewoundRangesRef.current.some(
                            range => range.session===data.session_id && data.message_id>=range.first && data.message_id<=range.last)) return;
                        if (data.type === 'voice_partial') {
                            if (typeof data.text === 'string' && manualVoiceSession.current === data.session_id
                                && data.session_id === activeSessionIdRef.current) {
                                setVoicePartial(data.text);
                            }
                            return;
                        }
                        if (data.type === 'voice_session' && typeof data.session_id === 'string') {
                            if (!activeSessionIdRef.current) void selectSession(data.session_id).catch(error => {
                                appendLog(tr("Не удалось открыть сессию голосового запроса"), 'error', String(error));
                            });
                            return;
                        }
                        if (data.type === 'reminder_due' && typeof data.message === 'string') {
                            if (String(data.reminder_id).startsWith('automation-')) {setAutomationRevision(n=>n+1); return;}
                            setReminderNotice({ timer: data.timer === true, background: String(data.reminder_id).startsWith('background-'), message: data.message });
                            return;
                        }
                        if (data.type === 'terminal_panel_request') {
                            const connection = agentRef.current;
                            if (!connection?.connected || typeof data.request_id !== 'string') return;
                            const id = data.request_id, signal = new AbortController();
                            const current = () => connection === agentRef.current && connection.connected
                                && data.session_id === activeSessionIdRef.current && !stoppingTasksRef.current.has(taskId)
                                && Date.now() <= data.deadline;
                            let finished = false;
                            const done = (ready: boolean) => {
                                if (finished) return;
                                finished = true; window.clearTimeout(timer);
                                browserRequests.delete(id);
                                setTerminalPanelRequest(previous => previous?.id === id ? null : previous);
                                if (!signal.signal.aborted && connection === agentRef.current && connection.connected)
                                    connection.send({ type: 'browser_reply', request_id: id, reply: {
                                        code: ready && current() ? 'terminal_ready' : 'unavailable' } });
                            };
                            const timer = window.setTimeout(() => done(false), Math.max(0, Math.min(15000, data.deadline - Date.now())));
                            if (!current()) { done(false); return; }
                            browserRequests.set(id,signal);
                            signal.signal.addEventListener('abort', () => done(false), {once:true});
                            hideCompactSidebar();
                            setTerminalPanelRequest({id, done}); setWorkspacePanelMode('terminal'); setWorkspacePanelOpen(true);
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
                                let reply: { code: string; error?: string } = { code: 'unavailable', error: tr("Переключитесь на чат, который использует браузер.") };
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
                        const eventSession = typeof data.session_id === 'string' ? data.session_id : null;
                        if (eventSession && taskId) {
                            if (data.type === 'thought_chunk' && !stoppingTasksRef.current.has(taskId)
                                && !closedStreamsRef.current.has(taskId) && typeof data.text === 'string') {
                                journal.add(eventSession, taskId, data.text);
                            } else if (data.type === 'tool_call' || (data.type === 'chat' && data.role === 'assistant')
                                || (data.type === 'task_status' && ['completed','cancelled','failed'].includes(data.state))) {
                                const thought = journal.take(eventSession, taskId);
                                if (thought) appendLog(tr('Мысли модели', 'Model reasoning'), 'info', thought, eventSession, taskId);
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
                            // Only the committed assistant message is final. Streaming drafts are never logged as replies.
                            if (eventSession && taskId && typeof data.text === 'string' && data.text.trim())
                                appendLog(tr('Ответ Веры', 'Vera reply'), 'success', data.text, eventSession, taskId);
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
                                thinking: tr("Думает"),
                                speaking: tr("Озвучивает ответ"),
                                listening: tr("Готова к следующей задаче"),
                                idle: tr("Ожидает задачу"),
                            };
                            appendLog(stateLabels[data.value] || fmt("Состояние: {0}", [data.value]));
                            return;
                        }
                        if (data.type === 'agent_status') {
                            const ready = Boolean(data.ready);
                            if (data.voice_background || !ready) clearVoicePreview();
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
                                ? components.llm.error || tr("Не удалось запустить модель.")
                                : null;
                            if (modelError && modelError !== lastModelErrorRef.current) {
                                appendLog(tr("Ошибка запуска модели"), 'error', modelError);
                            }
                            lastModelErrorRef.current = modelError;
                            if (becameReady) {
                                appendLog(tr("Vera готова принимать текстовые запросы"), 'success');
                            }
                            if (runtime) {
                                const warnings = ([runtime.components.stt.error, runtime.components.audio.error, runtime.components.tts.error])
                                    .filter((warning): warning is string => Boolean(warning));
                                for (const warning of new Set(warnings)) {
                                    if (!lastVoiceWarningsRef.current.includes(warning)) {
                                        appendLog(tr("Ошибка голосового компонента"), 'error', warning);
                                        pushSystemMessage(warning);
                                    }
                                }
                                lastVoiceWarningsRef.current = warnings;
                            }
                            return;
                        }
                        if (data.type === 'voice_notice') {
                            if (data.session_id === manualVoiceSession.current) clearVoicePreview();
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
                                queued: tr("Задача добавлена в очередь"),
                                running: tr("Задача запущена"),
                                completed: tr("Задача завершена"),
                                failed: tr("Задача завершилась с ошибкой"),
                                cancelled: tr("Задача остановлена"),
                            };
                            appendLog(
                                taskLabels[data.state] || fmt("Задача: {0}", [data.state]),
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
                            if (data.state === 'failed' && data.reason && rewindSubmittingRef.current!==taskId) {
                                pushSystemMessage(fmt("Задача завершилась с ошибкой: {0}", [data.reason]));
                            }
                            return;
                        }
                        if (data.type === 'action_explain') {
                            appendLog(String(data.text || data.message || tr("Выполняется действие")));
                            return;
                        }
                        if (data.type === 'attachment_notice') {
                            appendLog(tr("Обработка изображения"), 'info', String(data.message || ''));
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
                            setActivityLabel((data.name === 'shell' || data.name === 'bash') && Number.isInteger(data.step)
                                ? fmt("Анализирует результат · шаг {0}", [data.step])
                                : null);
                            const outcome = data.outcome || data.status;
                            if (outcome === 'ok' && ['project_write', 'project_mkdir'].includes(data.name)) {
                                window.dispatchEvent(new Event('vera-workspace-files-changed'));
                            }
                            const labels: Record<string, string> = {
                                ok: tr("готово"), error: tr("ошибка"), partial: tr("выполнено частично"),
                                needs_input: tr("нужно уточнение"), cancelled: tr("отменено"),
                            };
                            appendLog(
                                `${data.name}: ${labels[outcome] || tr("ошибка")}`,
                                outcome === 'ok' ? 'success' : outcome === 'error' ? 'error' : 'info',
                                data.result ? String(data.result) : undefined,
                            );
                            return;
                        }

                        if (data.type === 'chat') {
                            const received: Message = {
                                role: data.role, text: data.metadata?.has_user_text === false ? '' : data.text,
                                storedId: Number.isSafeInteger(data.message_id) ? data.message_id : undefined,
                                file: typeof data.metadata?.file_name === 'string' ? data.metadata.file_name : undefined,
                                fileSize: typeof data.metadata?.file_size === 'number' ? data.metadata.file_size : undefined,
                                imageAttachment: readAttachmentRef(sessionId, data.metadata),
                            };
                            // Match the native persisted ID to the actual submit, not identical text.
                            setMessages(prev => {
                                if (received.storedId != null && prev.some(message => message.storedId === received.storedId)) return prev;
                                const own = data.role === 'user' && taskId ? prev.findIndex(msg => msg.pendingTaskId === taskId) : -1;
                                if (own < 0) return [...prev, received];
                                const next = [...prev];next[own] = {...next[own],storedId:received.storedId,pendingTaskId:undefined,
                                    imageAttachment: received.imageAttachment ?? next[own].imageAttachment,
                                    file:received.file ?? next[own].file, fileSize:received.fileSize ?? next[own].fileSize};
                                return next;
                            });
                            return;
                        }
                        if (data.type === 'skill_loaded') {
                            const label = tr("Навык подключён · ") + String(data.title || data.name);
                            setActivityLabel(label);
                            appendLog(label, 'info');
                            return;
                        }
                        if (data.type === 'tool_call') {
                            const label = (data.name === 'shell' || data.name === 'bash') && Number.isInteger(data.step)
                                ? fmt("Оболочка · шаг {0}", [data.step])
                                : getToolActivityLabel(String(data.name || 'tool'));
                            setActivityLabel(label);
                            const args = data.args && Object.keys(data.args).length
                                ? JSON.stringify(data.args, null, 2)
                                : undefined;
                            appendLog(fmt("Запуск инструмента: {0}", [data.name]), 'info', args);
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

    const handleSend = useCallback(async (e: React.FormEvent, planCommand?: string) => {
        e.preventDefault();
        const connection = agentRef.current;
        const compacting = isCompactCommand(planCommand ?? input);
        if (planCommand && !compacting && (input || hasDraftAttachment || activeTaskId)) return;
        if (activePending&&(planCommand||compacting)){
            setRewindNotice(tr('Сначала отправьте исправленный текст или отмените откат.','Send the edited text or cancel rewind first.'));
            return;
        }
        if(!rewindCanCompose||rewindBusyRef.current)return;
        if (sendInProgressRef.current || !composerAvailable || (!planCommand && !input.trim() && !hasDraftAttachment) || !connection?.connected) return;
        const staged=activePending;
        sendInProgressRef.current = true;
        if(staged){rewindBusyRef.current=true;setRewindBusy('submit');setRewindNotice(null);rewindSyncTicketRef.current++;}
        const selection = sessionLoadGenerationRef.current;
        try {
            setActivityLabel(null);
            try {
                if (activeSessionIdRef.current && !sessionHydratedRef.current) await reconcileActiveSession();
            } catch (error) {
                const detail = error instanceof Error ? error.message : String(error);
                appendLog(tr("Не удалось загрузить историю сессии"), 'error', detail);
                pushSystemMessage(tr("Не удалось загрузить предыдущий диалог. Сообщение не отправлено."));
                return;
            }
            const fullText = planCommand || input.trim();
            if (new TextEncoder().encode(fullText).byteLength > 256 * 1024 || fullText.includes('\0')) {
                pushSystemMessage(tr("Текст превышает 256 КиБ или содержит NUL. Разделите сообщение.", "Text exceeds 256 KiB or contains NUL. Split the message."));
                return;
            }
            if (compacting) {
                // App command, not conversation or a model prompt. Never attach a draft file
                // or replace the user's unsent text when they click the inspector action.
                const id = activeSessionIdRef.current;
                if (!id) {
                    setEmptyCompaction(n => n + 1);
                    if (!planCommand) { setInput(''); setMentionCaret(null); }
                    return;
                }
                if (connection !== agentRef.current || !connection.connected) return;
                connection.send({ type: 'command', session_id: id, text: fullText.toLowerCase(), task_id: crypto.randomUUID() });
                if (!planCommand) { setInput(''); setMentionCaret(null); }
                return;
            }
            let attachmentId = activeRewindAttachment?.id ?? '';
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
                    appendLog(tr("Не удалось прочитать вложение"), 'error', detail);
                    if(staged)setRewindNotice(fmt("Не удалось прочитать «{0}»: {1}",[selectedFile.name,detail]));
                    else pushSystemMessage(fmt("Не удалось прочитать «{0}»: {1}", [selectedFile.name, detail]));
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
                pushSystemMessage(tr("История диалога ещё загружается. Повторите отправку через несколько секунд."));
                return;
            }
            if (connection !== agentRef.current || !connection.connected) return;

            if (!runningTaskRef.current) ignoreLateChunksRef.current = false;

            const pendingTaskId = `ui-${Date.now()}-${Math.floor(Math.random() * 100000)}`;
            const userMsg: Message = {
                role: 'user',
                pendingTaskId,
                text: fullText,
                file: selectedFile?.name ?? activeRewindAttachment?.name,
                fileSize: selectedFile?.size ?? activeRewindAttachment?.size,
                imagePreview: imagePreviewDataUrl || undefined,
                imageAttachment: imagePreviewDataUrl && attachmentId
                    ? { sessionId: targetSessionId, attachmentId } : activeRewindAttachment?.image,
            };
            setMessages(prev => [...prev, userMsg]);

            const payload = {
                type: 'command',
                session_id: targetSessionId,
                text: fullText,
                attachment_id: attachmentId || null,
                thinking_level: thinkingLevel,
                task_id: pendingTaskId,
            };

            setChatTasks(prev => ({ ...prev, [payload.task_id]: { sessionId: targetSessionId } }));
            if(staged){
                rewindSubmittingRef.current=payload.task_id;
                try{
                    const admission=connection.send(payload);
                    if(!admission)throw new Error('Agent disconnected');
                    await admission;
                }catch(reason){
                    if(activeSessionIdRef.current===targetSessionId){
                        setMessages(prev=>prev.filter(message=>message.pendingTaskId!==payload.task_id));
                        setRewindNotice(typeof reason==='string'?reason:tr('Сообщение не отправлено. Откат не подтверждён.','Message not sent. Rewind is still staged.'));
                    }
                    setChatTasks(prev=>{const next={...prev};delete next[payload.task_id];return next;});
                    return;
                }finally{rewindSubmittingRef.current=null;}
                rewindDraftsRef.current.delete(staged.result.undo_token);
                if(pendingRewindRef.current?.result.undo_token===staged.result.undo_token)updatePendingRewind(null);
            }else{
                // Native context admission is authoritative; retain the user's
                // input and selected file when it rejects an oversized turn.
                try{
                    const admission=connection.send(payload);
                    if(!admission)throw new Error('Agent disconnected');
                    await admission;
                }catch(reason){
                    if(activeSessionIdRef.current===targetSessionId){
                        setMessages(prev=>prev.filter(message=>message.pendingTaskId!==payload.task_id));
                        pushSystemMessage(reason instanceof Error?reason.message:String(reason));
                    }
                    setChatTasks(prev=>{const next={...prev};delete next[payload.task_id];return next;});
                    return;
                }
            }
            if(activeSessionIdRef.current===targetSessionId&&(!staged||sameWorkspace(staged.result.workspace,currentDirectory()))){
                if(selectedFile){
                    setAttachedFile(current=>current===selectedFile?null:current);
                    if(fileInputRef.current)fileInputRef.current.value='';
                }
                setInput(current=>current===input?'':current);setRewindAttachment(null);setRewindNotice(null);
            }
            appendLog(tr("Запрос отправлен"), 'info', fullText || selectedFile?.name || activeRewindAttachment?.name, targetSessionId, pendingTaskId);
        } catch (error) {
            const detail = error instanceof Error ? error.message : String(error);
            appendLog(tr("Не удалось отправить сообщение"), 'error', detail);
            pushSystemMessage(tr("Не удалось отправить сообщение. Попробуйте ещё раз."));
        } finally {
            sendInProgressRef.current = false;
            if(staged){rewindBusyRef.current=false;setRewindBusy(null);setRewindSyncRevision(n=>n+1);}
        }
    }, [appendLog,input,activeTaskId,attachedFile,thinkingLevel,composerAvailable,pushSystemMessage,reconcileActiveSession,startNewSession,hasDraftAttachment,activeRewindAttachment,activePending,rewindCanCompose,updatePendingRewind]);

    const handleFileSelect = useCallback((e: React.ChangeEvent<HTMLInputElement>) => {
        const file = e.target.files?.[0];
        if (file) setAttachedFile(file);
    }, []);

    const handleRemoveFile = useCallback(() => {
        setAttachedFile(null);setRewindAttachment(null);
        if (fileInputRef.current) fileInputRef.current.value = '';
        composerInputRef.current?.focus({ preventScroll: true });
    }, []);

    const toggleVoice = useCallback(async () => {
        if(pendingRewindRef.current?.session===activeSessionIdRef.current||rewindBusyRef.current)return;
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
                manualVoiceSession.current = session;
                setVoicePartial('');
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
    const micLabel = (agentRuntime?.voiceBackground ? tr("Выключить фоновую активацию") : micActive ? tr("Остановить голосовой ввод") : tr("Включить голосовой ввод"));

    const rewindEnabled = isConnected && isSessionHydrated && rewindStateReady && !activePending && !rewindBusy
        && !Object.keys(chatTasks).length && !speechActive && !micActive && !voiceStarting;
    const rewindCaptureRef=useRef<RewindDraftSnapshot>({text:'',file:null,attachment:null});
    rewindCaptureRef.current={text:input,file:attachedFile,attachment:activeRewindAttachment};
    const refreshRewindChat=useCallback(async(session:string)=>{
        bumpSessionsRevision();
        window.dispatchEvent(new Event('vera-workspace-files-changed'));
        if(session!==activeSessionIdRef.current)return;
        for(const [key,value] of streamDraftsRef.current)if(value.sessionId===session)streamDraftsRef.current.delete(key);
        sessionLoadRef.current=null;
        setTaskPlan(null);journalRef.current.clear(session);setLogs(rows=>rows.filter(row=>row.sessionId && row.sessionId!==session));setPreviewImage(null);setImageContextMenu(null);
        setHistoryRevision(n=>n+1);
        try{await selectSession(session);}
        catch{if(session===activeSessionIdRef.current)setRewindNotice(tr('Не удалось обновить чат. Откройте сессию снова.','Could not refresh chat. Reopen this session.'));}
        if(activeSessionIdRef.current===session)focusComposerSoon();
    },[selectSession,focusComposerSoon]);
    const chooseRewind=useCallback(async(message:Message)=>{
        const session=activeSessionIdRef.current,workspace=currentDirectory();
        if(!rewindEnabled||rewindBusyRef.current||sendInProgressRef.current||!session||message.role!=='user'||message.storedId==null)return;
        const prior=rewindCaptureRef.current;
        rewindBusyRef.current=true;setRewindBusy('start');setRewindNotice(null);rewindSyncTicketRef.current++;
        try{
            const result=await startRewind({session,workspace,messageId:message.storedId});
            if(!result.undo_token)throw new Error('Pending rewind token missing');
            const staged=rewindDraftFor(session,result,message);
            rewindDraftsRef.current.set(result.undo_token,{prior,staged});
            markRewindRange(session,result);
            if(session===activeSessionIdRef.current){
                updatePendingRewind({session,result});
                if(sameWorkspace(result.workspace,currentDirectory())&&!result.scope_mismatch)installRewindDraft(staged);
            }
            await refreshRewindChat(session);
        }catch(reason){
            if(session===activeSessionIdRef.current&&sameWorkspace(workspace,currentDirectory()))
                setRewindNotice(typeof reason==='string'?reason:tr('Не удалось выполнить откат.','Could not rewind.'));
        }finally{
            rewindBusyRef.current=false;setRewindBusy(null);setRewindSyncRevision(n=>n+1);
        }
    },[rewindEnabled,markRewindRange,updatePendingRewind,installRewindDraft,refreshRewindChat]);
    const undoMessageRewind=useCallback(async()=>{
        const pending=pendingRewindRef.current;
        if(!pending||pending.session!==activeSessionIdRef.current||rewindBusyRef.current||sendInProgressRef.current)return;
        const {session,result}=pending,token=result.undo_token;
        rewindBusyRef.current=true;setRewindBusy('cancel');setRewindNotice(null);rewindSyncTicketRef.current++;
        try{
            await cancelRewind({session,workspace:result.workspace||''},token);
            const prior=rewindDraftsRef.current.get(token)?.prior;
            rewindDraftsRef.current.delete(token);
            rewoundRangesRef.current=rewoundRangesRef.current.filter(range=>range.token!==token);
            if(session===activeSessionIdRef.current){
                updatePendingRewind(null);
                installRewindDraft(sameWorkspace(result.workspace,currentDirectory())&&prior?prior:{text:'',file:null,attachment:null});
            }
            await refreshRewindChat(session);
        }catch(reason){
            if(session===activeSessionIdRef.current)setRewindNotice(typeof reason==='string'?reason:tr('Не удалось отменить откат.','Could not cancel rewind.'));
        }finally{
            rewindBusyRef.current=false;setRewindBusy(null);setRewindSyncRevision(n=>n+1);
        }
    },[updatePendingRewind,installRewindDraft,refreshRewindChat]);
    const showChatContext = !projectsOpen && !skillsOpen && !notesOpen && !isSettingsOpen;
    const contextAvailable = showChatContext && (isConnected || composerAvailable);
    useEffect(()=>{ if(!contextAvailable && workspacePanelMode==='context') setWorkspacePanelMode('files'); },[contextAvailable,workspacePanelMode]);
    const ComposerField=rewoundScope?'textarea':'input';
    const imageMenu = <ImageContextMenu menu={imageContextMenu} onClose={() => setImageContextMenu(null)} />;

    return (
        <div
            className="vera-shell vera-workspace-shell relative w-full h-full overflow-hidden"
        >
            <AnimatePresence>
                {isSettingsOpen && settingsInitialSection === 'schedule' ? <ScheduledTasks
                    closeAction={leaveSettings} onClose={() => setIsSettingsOpen(false)}
                    openChat={async id => {
                        const session = await getSession(veraFetch, id);
                        if (!session || session.archived) return false;
                        await selectSession(id);
                        setIsSettingsOpen(false);
                        return true;
                    }} /> : <SettingsModal
                    closeAction={leaveSettings}
                    pendingLlama={llamaUpdate?.installed ? llamaUpdate.latest?.tag : undefined}
                    isOpen={isSettingsOpen}
                    onClose={() => setIsSettingsOpen(false)}
                    currentThemeId={currentThemeId}
                    onThemeChange={onThemeChange}
                    initialSection={settingsInitialSection}
                />}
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
                    onSettings={() => switchPanel('home')}
                    onSchedule={() => switchPanel('schedule')}
                    navigate={action => isSettingsOpen ? void leaveSettings.current(action) : action()}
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
                className={`vera-workspace-main${messages.length === 0 && !activePending && isSessionHydrated && composerAvailable && !logsOpen && !activeTaskId && !attachedFile ? ' is-welcome' : ''}`}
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
                                <span>{tr("Перетащите файл, чтобы прикрепить")}</span>
                            </div>
                        </div>
                    </motion.div>
                )}
            </AnimatePresence>
            <div className="vera-workspace-topbar drag-region">
                {!sessionsPanelOpen && (
                    <button className="vera-workspace-icon-button no-drag-region" title={tr("Показать сессии")}
                        aria-label={tr("Показать сессии")} onClick={() => setSessionsPanelOpen(true)}>
                        <PanelLeft size={17} />
                    </button>
                )}
                <div className="conversation-title">
                    {workspaceName && messages.length > 0 && <small>{workspaceName}</small>}
                    <strong>{notesOpen ? tr("Заметки") : skillsOpen ? tr("Навыки") : projectsOpen ? tr("Проекты")
                        : activeSessionId && (messages.length||activePending) ? (sessionTitle?.id === activeSessionId ? sessionTitle.title : messages[0]?.role === 'user' && messages[0].text.slice(0, 100)) || activePending?.result.text?.slice(0,100) || tr("Диалог") : tr("Новая сессия")}</strong>
                </div>
                <div className="vera-workspace-window-actions no-drag-region">
                    <button
                        onClick={() => setWorkspacePanelOpen(value => !value)}
                        className={workspacePanelOpen ? 'active' : ''}
                        title={workspacePanelOpen ? tr("Скрыть рабочую панель") : tr("Показать рабочую панель")}
                        aria-expanded={workspacePanelOpen}
                    >
                        <PanelRight size={17} />
                    </button>
                    {!sessionsPanelOpen && <button
                        onClick={() => openSettingsSection('home')}
                        title={tr("Настройки")}
                        aria-label={tr("Настройки")}
                        disabled={!isConnected}
                    >
                        <Settings size={17} />
                    </button>}
                    <button onClick={handleMinimize} title={tr("Свернуть")} aria-label={tr("Свернуть")}><Minus size={18} /></button>
                    <button onClick={handleToggleFullscreen} title={isMaximized ? tr("Восстановить") : tr("Развернуть")} aria-label={isMaximized ? tr("Восстановить") : tr("Развернуть")}>
                        {isMaximized ? <Minimize2 size={16} /> : <Maximize2 size={16} />}
                    </button>
                    <button onClick={handleQuitApp} title={tr("Закрыть приложение")} aria-label={tr("Закрыть приложение")}><X size={18} /></button>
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
                                    <button type="button" onClick={() => openSettingsSection('model')}>{tr("Настройки модели")}</button>
                                )}
                            </div>
                        ) : (
                            <div className="agent-connection-label" role="status">
                                <span>{tr("Соединение")}</span>
                                <span className="agent-connection-dots" aria-hidden="true" />
                            </div>
                        )}
                    </motion.div>
                )}
            </AnimatePresence>
            {projectsOpen && <ProjectsView onClose={() => setProjectsOpen(false)} />}
            {skillsOpen && <SkillsView onClose={() => setSkillsOpen(false)} />}
            {notesOpen && <Suspense fallback={<div className="workspace-panel-error">{tr("Загрузка заметок...")}</div>}><NotesView /></Suspense>}
            <div ref={messagesPaneRef} className="vera-workspace-messages no-drag-region">
                {!isSessionHydrated && (
                    <div className="vera-workspace-message-row flex justify-start" aria-live="polite" aria-busy="true">
                        <div className={`thinking-status ${reduceMotion ? '' : 'is-animated'}`}>{tr("Загружаю диалог")}</div>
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
                            {loadingOlder ? tr("Загружаю...") : tr("Показать ранние сообщения")}
                        </button>
                    </div>
                )}

                <AnimatePresence initial={false}>
                    {visibleMessages.map((msg, idx) => {
                        const absoluteIdx = messages.length - visibleMessages.length + idx;
                        const rowId = `${absoluteIdx}-${msg.role}`;
                        return (<Fragment key={rowId}>
                            <MessageRow
                                msg={msg}
                                isLightMode={isLightMode}
                                onImageOpen={handleImageOpen}
                                onImageContextMenu={openImageContextMenu}
                                onRewind={rewindEnabled ? chooseRewind : undefined}
                            />
                            {timelineScope&&msg.storedId&&compactMarkers?.get(msg.storedId)?.map(marker=><CompactMarker
                                key={timelineScope.epoch+marker.id} scope={timelineScope} marker={marker}/>)}
                        </Fragment>);
                    })}
                    {isStopping && (
                        <div className="vera-workspace-message-row thinking-status" role="status">{tr("Останавливаю ответ…")}</div>
                    )}
                    {!isStopping && (status === 'thinking' || (activeTaskId && activityLabel)) && (!hasActiveStreamingMessage || activityLabel) && (
                        <motion.div initial={reduceMotion ? false : { opacity: 0 }} animate={{ opacity: 1 }} className="vera-workspace-message-row flex justify-start">
                            <div className={`thinking-status ${reduceMotion ? '' : 'is-animated'}`}>
                                {activityLabel || tr("Думает")}
                            </div>
                        </motion.div>
                    )}
                </AnimatePresence>
                <div ref={messagesEndRef} />
            </div>

            {(composerAvailable || logsOpen || activePending || isConnected) && (
            <div className={`vera-workspace-composer-wrap${composerAvailable ? '' : ' logs-before-ready'}`}>
                <AnimatePresence initial={false}>
                    {logsOpen && <WorkspaceLogPanel entries={visibleLogs} onClear={() => {journalRef.current.clear(activeSessionId);setLogs(rows=>rows.filter(row=>row.sessionId && row.sessionId!==activeSessionId));}} reduceMotion={reduceMotion} />}
                </AnimatePresence>
                {!composerAvailable&&isConnected&&showChatContext&&<ContextMeter key={JSON.stringify([activeSessionId,workspacePath,runtimeInfo.model_name,runtimeInfo.model_path,isConnected,isAgentReady,historyRevision])}
                    session={activeSessionId} workspace={workspacePath} model={runtimeInfo.model_name} connected={isConnected}
                    activeTask={Boolean(activeTaskId)} emptyCompaction={emptyCompaction} scopeKey={timelineKey} onScope={setReportedScope} panelHost={contextHost} togglePanel={toggleContext}/>}
                {!composerAvailable&&activePending&&<div className="flex justify-end"><MessageRewindCancel
                    disabled={!!rewindBusy||!isConnected} busy={rewindBusy==='cancel'} onCancel={()=>void undoMessageRewind()}/></div>}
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
                                title={tr("Убрать файл")}
                                aria-label={tr("Убрать файл")}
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

                {messages.length === 0 && !activePending && (
                    <div className="conversation-welcome">
                        <h1><VeraWordmark welcome /></h1>
                        {ipcRenderer && <button type="button" className="welcome-directory"
                            onClick={chooseDirectory} title={workspacePath || tr("Выбрать рабочую папку")}>
                            <Folder size={15} />
                            {workspacePath ? <>{tr("Работа в")} <strong>{workspaceName}</strong></> : tr("Выбрать рабочую папку")}
                            <ChevronDown size={14} />
                        </button>}
                    </div>
                )}
                <div className="vera-composer-status">
                    {taskPlan && (
                        <div className="vera-task-plan">
                            <details onKeyDown={e => {
                                if (e.key === 'Escape' && e.currentTarget.open) {
                                    e.stopPropagation();
                                    e.currentTarget.open = false;
                                    e.currentTarget.querySelector('summary')?.focus();
                                }
                            }}>
                                <summary>{tr("План задачи ·")} {taskPlan.steps.filter(s => s.done).length} {tr("из")} {taskPlan.steps.length}</summary>
                                <div className="vera-task-plan-body">
                                    <p>{taskPlan.goal}</p>
                                    {taskPlan.steps.map((s, i) => <div key={i}>{s.done ? '✓' : '○'} {s.title}</div>)}
                                    {!activeTaskId && !taskPlan.resume && <p>{tr("Проверьте результат команды вручную. Автоповтор отключён.")}</p>}
                                    {!activeTaskId && <button type="button" disabled={!!input || hasDraftAttachment||!!activePending||!rewindCanCompose}
                                        onClick={e => void handleSend(e, tr("/забыть-план"))}>{tr("Удалить план")}</button>}
                                </div>
                            </details>
                            {!activeTaskId && taskPlan.resume && <button type="button" className="vera-plan-resume"
                                disabled={!!input || hasDraftAttachment||!!activePending||!rewindCanCompose} onClick={e => void handleSend(e, tr("/продолжить"))}>{tr("Продолжить")}</button>}
                        </div>
                    )}
                    {showChatContext && <ContextMeter key={JSON.stringify([activeSessionId,workspacePath,runtimeInfo.model_name,runtimeInfo.model_path,isConnected,isAgentReady,historyRevision])}
                        session={activeSessionId} workspace={workspacePath} model={runtimeInfo.model_name} connected={isConnected}
                        activeTask={Boolean(activeTaskId)} emptyCompaction={emptyCompaction} scopeKey={timelineKey} onScope={setReportedScope} panelHost={contextHost} togglePanel={toggleContext}/>}
                </div>
                {(rewindNotice||pendingMismatch||activePending?.result.recovering)&&<div className="rewind-inline-error" role="alert">
                    {rewindNotice||(pendingMismatch?tr('Откат в другой папке. Вернитесь в неё или отмените.','Rewind belongs to another workspace. Return there or cancel.'):
                        tr('Откат прерван. Повторите отмену.','Rewind interrupted. Retry cancellation.'))}
                    {!rewindStateReady&&!rewindBusy&&<button type="button" className="underline ml-2" onClick={()=>setRewindSyncRevision(n=>n+1)}>{tr('Повторить','Retry')}</button>}
                </div>}
                {Boolean(activePending?.result.untracked?.length)&&!rewindNotice&&<p className="rewind-inline-note" role="status">{tr('Действия вне журнала не отменены.','Untracked actions were not undone.')}</p>}
                {activeRewindAttachment && !attachedFile && <div className="attachment-preview-wrap">
                    <div className="attachment-card"><div className="attachment-icon"><FileText size={18}/></div>
                        <div className="attachment-body"><div className="attachment-name" title={activeRewindAttachment.name}>{activeRewindAttachment.name}</div>
                            <div className="attachment-meta-line">{tr('Исходное вложение','Original attachment')}{activeRewindAttachment.size ? ' · '+formatFileSize(activeRewindAttachment.size) : ''}</div>
                        </div><button type="button" className="attachment-remove" title={tr('Убрать файл')} aria-label={tr('Убрать файл')} onClick={handleRemoveFile}><X size={14}/></button>
                    </div>
                </div>}
                {micActive && !agentRuntime?.voiceBackground && voicePartial && manualVoiceSession.current === activeSessionId && (
                    <p className="voice-live-preview" data-testid="voice-live-preview" aria-live="off"
                        aria-label={tr('Распознавание речи', 'Live transcription')}>{voicePartial}</p>
                )}
                <form onSubmit={handleSend} className="vera-workspace-composer">
                    {compactSuggestion && <div className="composer-skill-menu composer-command-menu" id={commandListId} role="listbox" aria-label={tr('Команды чата','Chat commands')}>
                        <div className="command-section" aria-hidden="true">{tr('Сессия','Session')}</div>
                        <button id={commandListId + '-0'} type="button" role="option" aria-selected="true" tabIndex={-1}
                            onMouseDown={event => event.preventDefault()} onClick={() => completeCompact(compactSuggestion)}>
                            <TerminalSquare size={14}/><span><strong>{compactSuggestion}</strong>
                            <span className="composer-skill-description">{tr('Сжать контекст, сохранив сообщения','Compact context and keep original messages')}</span></span>
                        </button>
                    </div>}
                    {skillMenuOpen && (
                        <div className="composer-skill-menu" id={skillListId} role="listbox" aria-label={tr("Навыки Vera")}>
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
                                {skillCatalogError ? tr("Не удалось загрузить навыки") : skillCatalog ? tr("Навыки не найдены") : tr("Загружаем навыки…")}
                            </div>}
                        </div>
                    )}
                    {attachedFile && attachmentPreviewUrl && (
                        <div className="composer-image-attachment">
                            <button type="button" className="composer-image-open" title={attachedFile.name}
                                aria-label={tr("Открыть прикреплённое изображение")} onClick={() => handleImageOpen(attachmentPreviewUrl, attachedFile.name)}>
                                <img src={attachmentPreviewUrl} alt="" onError={() => setDraftImage(null)} />
                            </button>
                            <button type="button" className="composer-image-remove" onClick={handleRemoveFile}
                                title={tr("Убрать изображение")} aria-label={tr("Убрать изображение")}>
                                <X size={12} />
                            </button>
                        </div>
                    )}
                    <div className="vera-workspace-composer-row">
                        <button
                            type="button"
                            onClick={() => fileInputRef.current?.click()}
                            className={`vera-workspace-composer-tool ${hasDraftAttachment ? 'active' : ''}`}
                            disabled={!isSessionHydrated||!rewindCanCompose}
                            title={tr("Прикрепить файл")}
                            aria-label={tr("Прикрепить файл")}
                        >
                            <Plus size={18} />
                        </button>

                        <ComposerField
                            ref={(element: HTMLInputElement| HTMLTextAreaElement | null)=>{composerInputRef.current=element;}}
                            {...(rewoundScope ? { rows: 2 } : { type:'text' })}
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
                                if (event.nativeEvent.isComposing) return;
                                if (compactSuggestion) {
                                    if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); setMentionCaret(null); }
                                    else if (event.key === 'Tab' || (event.key === 'Enter' && !isCompactCommand(input))) {
                                        event.preventDefault(); completeCompact(compactSuggestion);
                                    }
                                    return;
                                }
                                if (!skillMenuOpen) {
                                    if (rewoundScope && event.key==='Enter' && !event.shiftKey) {event.preventDefault();event.currentTarget.form?.requestSubmit();}
                                    return;
                                }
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
                            aria-label={tr("Сообщение")}
                            aria-autocomplete="list"
                            aria-expanded={skillMenuOpen || !!compactSuggestion}
                            aria-controls={skillMenuOpen ? skillListId : compactSuggestion ? commandListId : undefined}
                            aria-activedescendant={skillMatches.length ? skillListId + '-' + selectedSkillIndex : compactSuggestion ? commandListId + '-0' : undefined}
                            disabled={!isSessionHydrated||!rewindCanCompose}
                            placeholder={!isSessionHydrated
                                ? tr("Загрузка предыдущего диалога...")
                                : modelStarting ? tr("Сообщение отправится после загрузки модели")
                                : (attachmentPreviewUrl ? tr("Спросите об изображении…") : attachedFile ? tr("Спросите о прикреплённом файле...") : tr("Написать сообщение..."))}
                            className={`vera-workspace-composer-input${rewoundScope?' rewound-textarea':''}`}
                        />
                        {(activeTaskId || speechActive) && (
                            <button
                                type="button"
                                disabled={isStopping}
                                onClick={activeTaskId ? handleStop : () => {
                                    agentRef.current?.send({ type: 'voice_stop_speech' });
                                }}
                                className="vera-workspace-stop-button"
                                title={activeTaskId ? tr("Остановить ответ") : tr("Остановить озвучивание")}
                                aria-label={activeTaskId ? tr("Остановить ответ") : tr("Остановить озвучивание")}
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
                                    ariaLabel={tr("Уровень мышления")}
                                    onChange={setThinkingLevel}
                                />
                            </div>
                        )}
                        <button
                            type="button"
                            onClick={toggleVoice}
                            className="vera-workspace-mic-button"
                            disabled={!!activePending||!rewindCanCompose||voiceStarting || (!agentRuntime?.voiceBackground && !micActive && (!isAgentReady || !isSessionHydrated))}
                            title={micLabel}
                            aria-label={micLabel}
                            aria-pressed={micActive}
                        >
                            {micActive ? <Mic size={17} /> : <MicOff size={17} />}
                        </button>
                        {activePending&&<MessageRewindCancel disabled={!!rewindBusy||!isConnected} busy={rewindBusy==='cancel'}
                            onCancel={()=>void undoMessageRewind()}/>}
                        {!activeTaskId && !speechActive && (
                            <button type="submit" className="composer-send" title={tr("Отправить")} aria-label={tr("Отправить")}
                                disabled={!isSessionHydrated||!rewindCanCompose||(!input.trim()&&!hasDraftAttachment)}>
                                <ArrowUp size={17} />
                            </button>
                        )}
                    </div>
                </form>
                <div className="composer-hints">{tr("Enter — отправить")} <span>·</span> {tr("Ctrl + V — вставить")} <span>·</span> {tr("@ — навыки")}</div>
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
                            ? (agentRuntime?.components.tts.status === 'ready' ? tr("Озвучиваю ответ") : tr("Готовлю озвучивание…"))
                        : micActive
                        ? (agentRuntime?.voiceWaitingForName ? tr("Жду обращения по имени")
                            : agentRuntime?.components.audio.status === 'ready' ? tr("Слушаю") : tr("Запуск микрофона…"))
                        : agentRuntime?.mode === 'full'
                        ? tr("Голос + текст")
                        : modelStarting ? (activeTaskId ? tr("Сообщение в очереди · загрузка модели…") : tr("Загрузка модели…"))
                        : (isAgentReady ? tr("Чат готов") : tr("Запуск"))}
                </span>
                <button
                        type="button"
                        className={`vera-workspace-update-badge ${llamaUpdating ? 'is-updating' : ''}`}
                        onClick={llamaUpdate?.update_available ? () => setUpdatePrompt('install') : checkRustRuntimeRelease}
                        disabled={llamaUpdating}
                        title={llamaUpdating
                            ? tr("Операция обновления llama.cpp выполняется")
                            : llamaUpdate?.update_available
                                ? fmt("Установить llama.cpp {0}", [llamaUpdate.latest?.tag || `b${llamaUpdate.latest?.build ?? '?'}`])
                                : llamaUpdate?.installed ? tr("Перезапустите Vera для применения llama.cpp") : tr("Проверить обновления llama.cpp")}
                    >
                        <RefreshCw size={11} />
                        <span>{llamaUpdating ? tr("Подождите") : llamaUpdate?.installed
                            ? fmt("Перезапустить · {0}", [llamaUpdate.latest?.tag || 'llama.cpp'])
                            : llamaUpdate?.update_available ? fmt("Установить {0}", [llamaUpdate.latest?.tag || 'llama.cpp'])
                            : llamaUpdate?.current?.build ? `llama.cpp b${llamaUpdate.current.build}` : 'llama.cpp'}</span>
                    </button>
                <span className="vera-workspace-runtime-version">Vera v{runtimeInfo.version}</span>
                <button
                    type="button"
                    className={`vera-workspace-log-toggle ${logsOpen ? 'active' : ''}`}
                    onClick={() => setLogsOpen(value => !value)}
                    title={logsOpen ? tr("Скрыть логи") : tr("Показать логи")}
                    aria-label={logsOpen ? tr("Скрыть логи") : tr("Показать логи")}
                    aria-expanded={logsOpen}
                >
                    <TerminalSquare size={11} />
                </button>
            </div>
            <dialog ref={updateDialog} className="session-delete-confirm runtime-confirm"
                aria-labelledby="runtime-title" aria-describedby="runtime-description"
                onClose={() => setUpdatePrompt(null)}
                onClick={event => {
                    if (event.target !== event.currentTarget) return;
                    const rect = event.currentTarget.getBoundingClientRect();
                    if (event.clientX < rect.left || event.clientX > rect.right ||
                        event.clientY < rect.top || event.clientY > rect.bottom) event.currentTarget.close();
                }}>
                <strong id="runtime-title">{updatePrompt === 'restart'
                    ? tr("Перезапустить Vera?", "Restart Vera?")
                    : tr(`Установить llama.cpp ${updateTag}?`, `Install llama.cpp ${updateTag}?`)}</strong>
                <p id="runtime-description">{updatePrompt === 'restart'
                    ? tr("Vera применит обновление llama.cpp. Работающие терминалы будут закрыты.", "Vera will apply the llama.cpp update and close running terminals.")
                    : tr("Vera применит обновление при следующем запуске.", "Vera will apply the update on next launch.")}</p>
                <div className="session-delete-confirm-actions">
                    <button type="button" onClick={() => updateDialog.current?.close()}>{tr("Отмена")}</button>
                    <button type="button" disabled={llamaUpdating || (updatePrompt === 'restart' ? !!activeTaskId || !llamaUpdate?.installed : !llamaUpdate?.update_available)}
                        onClick={() => {
                            updateDialog.current?.close();
                            if (updatePrompt === 'restart') ipcRenderer?.send('restart-app');
                            else void installLlamaUpdate();
                        }}>{updatePrompt === 'restart' ? tr("Перезапустить", "Restart") : tr("Установить", "Install")}</button>
                </div>
            </dialog>
            <AutomationInbox version={automationRevision} />
            {reminderNotice && (
                <div className="flex items-center justify-between gap-3 border-t px-4 py-2 text-sm" role="status">
                    <span className="whitespace-pre-line break-words"><strong>{reminderNotice.background ? tr("Фоновые задачи") : reminderNotice.timer ? tr("Таймер") : tr("Напоминание")}</strong> {reminderNotice.message}</span>
                    <button className="rounded px-2 py-1 hover:opacity-70" aria-label={tr("Закрыть напоминание")}
                        onClick={() => {
                            if (reminderNotice.timer) ipcRenderer?.send('stop-timer-alarm');
                            setReminderNotice(null);
                        }}>×</button>
                </div>
            )}
            </main>
            {(workspacePanelOpen || workspacePanelOpened) && (
                <WorkspacePanel
                    officeTarget={officeTarget} onOfficeBack={()=>setOfficeTarget(null)}
                    contextHost={setContextHost} contextAvailable={contextAvailable}
                    terminalRequest={terminalPanelRequest}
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

