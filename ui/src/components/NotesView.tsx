import { tr, intlLocale } from "../services/i18n";
import { useCallback, useEffect, useRef, useState } from 'react';
import { CheckSquare2, Eraser, Maximize2, Minimize2, Pencil, Plus, X } from 'lucide-react';
import { loadWorkspaceNotes, saveWorkspaceNotes } from '../services/noteStorage';
import { TiledDrawing } from '../services/tiledDrawing';

const NOTES_STORAGE_KEY = 'vera_notes_workspace_v1';
const NOTES_SAVE_DEBOUNCE_MS = 350;
const NOTE_BRUSH_COLORS = ['#05070a', '#ef4444', '#facc15', '#8cb7ff', '#44d7b6', '#f59f5a', '#f3f6ff'];
const NOTE_CANVAS_MIN_ZOOM = 0.5;
const NOTE_CANVAS_MAX_ZOOM = 3;
const NOTE_CANVAS_BACKING_SCALE = 3;

type NoteTask = {
    id: string;
    text: string;
    done: boolean;
    priority: 'low' | 'normal' | 'high';
};

type NoteEntry = {
    id: string;
    title: string;
    body: string;
    tasks: NoteTask[];
    drawing?: string;
    updatedAt: number;
};

function createNoteId(): string {
    return `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
}

function createBlankNote(): NoteEntry {
    const now = Date.now();
    return {
        id: createNoteId(),
        title: tr("Новая заметка"),
        body: '',
        tasks: [],
        updatedAt: now,
    };
}

function normalizeStoredNotes(parsed: unknown, strict = false): NoteEntry[] {
    try {
        if (!Array.isArray(parsed)) {
            if (strict) throw new Error(tr("Некорректные заметки"));
            return [createBlankNote()];
        }
        if (strict && parsed.some(item => !item || typeof item !== 'object' || Array.isArray(item) ||
            typeof item.id !== 'string' || !item.id || typeof item.title !== 'string' ||
            (item.body !== undefined && typeof item.body !== 'string') ||
            (item.tasks !== undefined && (!Array.isArray(item.tasks) || item.tasks.some((task: unknown) =>
                !task || typeof task !== 'object' || Array.isArray(task))))))
            throw new Error(tr("Некорректные заметки"));
        const notes = parsed
            .filter(item => item && typeof item === 'object')
            .map((item): NoteEntry => ({
                id: String(item.id || createNoteId()),
                title: String(item.title || tr("Без названия")),
                body: String(item.body || ''),
                tasks: Array.isArray(item.tasks)
                    ? item.tasks.map((task: any): NoteTask => ({
                        id: String(task.id || createNoteId()),
                        text: String(task.text || ''),
                        done: Boolean(task.done),
                        priority: task.priority === 'low' || task.priority === 'high' ? task.priority : 'normal',
                    })).filter((task: NoteTask) => task.text.trim())
                    : [],
                drawing: typeof item.drawing === 'string' ? item.drawing : undefined,
                updatedAt: Number(item.updatedAt || Date.now()),
            }));
        if (strict && new Set(notes.map(note=>note.id)).size !== notes.length) throw new Error(tr("Некорректные заметки"));
        return notes.length ? notes : [createBlankNote()];
    } catch (error) {
        if (strict) throw error;
        return [createBlankNote()];
    }
}

// An invalid backup is not an authoritative snapshot. Keep it untouched and
// prefer readable IndexedDB notes instead of replacing them with a blank note.
function legacySnapshot(): NoteEntry[] | null {
    const raw = localStorage.getItem(NOTES_STORAGE_KEY);
    if (raw === null) return null;
    try {
        const parsed = JSON.parse(raw);
        return parsed?.length ? normalizeStoredNotes(parsed, true) : null;
    }
    catch { return null; }
}

function formatNoteDate(timestamp: number): string {
    try {
        return new Date(timestamp).toLocaleString(intlLocale(), {
            day: '2-digit',
            month: '2-digit',
            hour: '2-digit',
            minute: '2-digit',
        });
    } catch {
        return '';
    }
}

export default function NotesView() {
    const [notes, setNotes] = useState<NoteEntry[]>([]);
    const [notesReady, setNotesReady] = useState(false);
    const [attempt, setAttempt] = useState(0);
    const [storageError, setStorageError] = useState('');
    const [activeNoteId, setActiveNoteId] = useState('');
    const [taskDraft, setTaskDraft] = useState('');
    const [brushColor, setBrushColor] = useState(NOTE_BRUSH_COLORS[0]);
    const [brushSize, setBrushSize] = useState(4);
    const [drawMode, setDrawMode] = useState<'draw' | 'erase'>('draw');
    const [canvasZoom, setCanvasZoom] = useState(1);
    const [canvasExpanded, setCanvasExpanded] = useState(false);
    const canvasStageRef = useRef<HTMLDivElement | null>(null);
    const canvasRef = useRef<HTMLCanvasElement | null>(null);
    const drawingCanvasRef = useRef<TiledDrawing | null>(null);
    const drawingSavesRef = useRef(new Map<string, symbol>());
    const drawingRef = useRef(false);
    const lastPointRef = useRef<{ x: number; y: number } | null>(null);
    const notesSaveTimerRef = useRef<number | null>(null);
    const latestNotesRef = useRef(notes);
    const notesReadyRef = useRef(false);
    const notesStorageRef = useRef<'indexeddb' | 'legacy'>('indexeddb');
    const loadedDrawingNoteIdRef = useRef<string | null>(null);
    const loadedDrawingSourceRef = useRef<string | null>(null);

    const activeNote = notes.find(note => note.id === activeNoteId) || notes[0];

    useEffect(() => {
        let cancelled = false;
        const hydrate = async () => {
            let loaded: NoteEntry[];
            let backup: NoteEntry[] | null = null;
            try {
                backup = legacySnapshot();
                if (backup) {
                    loaded = backup;
                    await saveWorkspaceNotes(loaded);
                    try { localStorage.removeItem(NOTES_STORAGE_KEY); } catch { /* IndexedDB has the copy. */ }
                } else {
                    const stored = await loadWorkspaceNotes();
                    loaded = stored === null ? [createBlankNote()] : normalizeStoredNotes(stored, true);
                }
            } catch {
                if (cancelled) return;
                if (!backup) {
                    setStorageError(tr("Не удалось прочитать заметки"));
                    return;
                }
                notesStorageRef.current = 'legacy';
                loaded = backup;
                if (!cancelled) setStorageError(tr("Быстрое хранилище заметок недоступно. Используется резервное."));
            }
            if (!cancelled) {
                latestNotesRef.current = loaded;
                notesReadyRef.current = true;
                setNotes(loaded);
                setNotesReady(true);
            }
        };
        void hydrate();
        return () => { cancelled = true; };
    }, [attempt]);

    const saveNotes = useCallback((value: NoteEntry[]) => {
        if (!notesReadyRef.current) return;
        if (notesStorageRef.current === 'legacy') {
            try {
                localStorage.setItem(NOTES_STORAGE_KEY, JSON.stringify(value));
            } catch {
                setStorageError(tr("Не удалось сохранить заметки. Проверьте свободное место."));
            }
            return;
        }
        void saveWorkspaceNotes(value).catch(() => {
            notesStorageRef.current = 'legacy';
            try {
                localStorage.setItem(NOTES_STORAGE_KEY, JSON.stringify(latestNotesRef.current));
                setStorageError(tr("Быстрое хранилище недоступно. Заметки сохранены резервным способом."));
            } catch {
                setStorageError(tr("Не удалось сохранить заметки. Проверьте свободное место."));
            }
        });
    }, []);

    useEffect(() => {
        if (!notesReady) return;
        latestNotesRef.current = notes;
        if (notesSaveTimerRef.current != null) {
            window.clearTimeout(notesSaveTimerRef.current);
        }
        notesSaveTimerRef.current = window.setTimeout(() => {
            saveNotes(latestNotesRef.current);
            notesSaveTimerRef.current = null;
        }, NOTES_SAVE_DEBOUNCE_MS);
    }, [notes, notesReady, saveNotes]);

    useEffect(() => () => {
        if (notesSaveTimerRef.current != null) {
            window.clearTimeout(notesSaveTimerRef.current);
            notesSaveTimerRef.current = null;
        }
        if (notesReadyRef.current) saveNotes(latestNotesRef.current);
    }, [saveNotes]);

    useEffect(() => {
        if ((!activeNoteId || !activeNote) && notes[0]) {
            setActiveNoteId(notes[0].id);
        }
    }, [activeNote, activeNoteId, notes]);

    const updateActiveNote = useCallback((patch: Partial<NoteEntry>) => {
        if (!activeNote) return;
        setNotes(current => current.map(note => (
            note.id === activeNote.id
                ? { ...note, ...patch, updatedAt: Date.now() }
                : note
        )));
    }, [activeNote]);

    const persistCanvas = useCallback(() => {
        const drawing = drawingCanvasRef.current;
        if (!activeNote || !drawing || drawing.loading) return;
        const id = activeNote.id;
        const version = Symbol('drawing-save');
        drawingSavesRef.current.set(id, version);
        void drawing.serialize().then(data => {
            if (drawingSavesRef.current.get(id) !== version) return;
            if (loadedDrawingNoteIdRef.current === id && drawingCanvasRef.current === drawing)
                loadedDrawingSourceRef.current = data;
            const next = latestNotesRef.current.map(note => note.id === id
                ? { ...note, drawing: data, updatedAt: Date.now() } : note);
            latestNotesRef.current = next;
            saveNotes(next);
            setNotes(next);
        }).catch(() => {
            if (drawingSavesRef.current.get(id) === version)
                setStorageError(tr("Не удалось сохранить рисунок. Проверьте свободное место."));
        }).finally(() => {
            if (drawingSavesRef.current.get(id) === version) drawingSavesRef.current.delete(id);
        });
    }, [activeNote, saveNotes]);

    const paintCanvasBackground = useCallback((ctx: CanvasRenderingContext2D, canvas: HTMLCanvasElement) => {
        ctx.save();
        ctx.globalCompositeOperation = 'source-over';
        ctx.fillStyle = '#ffffff';
        ctx.fillRect(0, 0, canvas.width, canvas.height);
        ctx.restore();
    }, []);

    const getViewportSourceSize = useCallback(() => {
        const canvas = canvasRef.current;
        const drawingCanvas = drawingCanvasRef.current;
        if (!canvas || !drawingCanvas) {
            return { sourceWidth: 1, sourceHeight: 1 };
        }
        return {
            sourceWidth: Math.min(
                drawingCanvas.width,
                Math.max(1, Math.floor((canvas.width / window.devicePixelRatio / canvasZoom) * NOTE_CANVAS_BACKING_SCALE)),
            ),
            sourceHeight: Math.min(
                drawingCanvas.height,
                Math.max(1, Math.floor((canvas.height / window.devicePixelRatio / canvasZoom) * NOTE_CANVAS_BACKING_SCALE)),
            ),
        };
    }, [canvasZoom]);

    const renderViewport = useCallback(() => {
        const canvas = canvasRef.current;
        const drawingCanvas = drawingCanvasRef.current;
        if (!canvas || !drawingCanvas) return;
        const ctx = canvas.getContext('2d');
        if (!ctx) return;
        ctx.setTransform(1, 0, 0, 1, 0, 0);
        paintCanvasBackground(ctx, canvas);
        ctx.imageSmoothingEnabled = true;
        ctx.imageSmoothingQuality = 'high';
        const { sourceWidth, sourceHeight } = getViewportSourceSize();
        drawingCanvas.render(ctx, sourceWidth, sourceHeight, canvas.width, canvas.height);
    }, [getViewportSourceSize, paintCanvasBackground]);

    const ensureDrawingCanvas = useCallback((stageWidth: number, stageHeight: number) => {
        const worldWidth = Math.max(320, Math.ceil(stageWidth / NOTE_CANVAS_MIN_ZOOM));
        const worldHeight = Math.max(220, Math.ceil(stageHeight / NOTE_CANVAS_MIN_ZOOM));
        const backingWidth = Math.ceil(worldWidth * NOTE_CANVAS_BACKING_SCALE);
        const backingHeight = Math.ceil(worldHeight * NOTE_CANVAS_BACKING_SCALE);
        const current = drawingCanvasRef.current;
        if (current) { current.resize(backingWidth, backingHeight); return current; }
        const next = new TiledDrawing(backingWidth, backingHeight);
        drawingCanvasRef.current = next;
        return next;
    }, []);

    const renderCanvas = useCallback(() => {
        const canvas = canvasRef.current;
        const stage = canvasStageRef.current;
        if (!canvas || !activeNote) return;
        const ctx = canvas.getContext('2d');
        if (!ctx) return;
        const stageRect = stage?.getBoundingClientRect();
        const stageWidth = Math.max(320, Math.floor(stageRect?.width || canvas.clientWidth || 320));
        const stageHeight = Math.max(220, Math.floor(stageRect?.height || canvas.clientHeight || 220));
        const width = Math.max(320, Math.floor(stageWidth * window.devicePixelRatio));
        const height = Math.max(220, Math.floor(stageHeight * window.devicePixelRatio));
        if (canvas.width !== width || canvas.height !== height) {
            canvas.width = width;
            canvas.height = height;
        }
        const drawingCanvas = ensureDrawingCanvas(stageWidth, stageHeight);
        if (loadedDrawingNoteIdRef.current !== activeNote.id) {
            loadedDrawingNoteIdRef.current = activeNote.id;
            loadedDrawingSourceRef.current = null;
            drawingCanvas.clear();
        }
        renderViewport();
        if (
            activeNote.drawing
            && loadedDrawingSourceRef.current !== activeNote.drawing
            && !drawingRef.current
        ) {
            loadedDrawingSourceRef.current = activeNote.drawing;
            void drawingCanvas.load(activeNote.drawing).then(() => {
                if (loadedDrawingNoteIdRef.current === activeNote.id && drawingCanvasRef.current === drawingCanvas)
                    renderViewport();
            }).catch(() => setStorageError(tr("Не удалось прочитать рисунок. Исходная запись сохранена.")));
        }
    }, [activeNote, canvasZoom, ensureDrawingCanvas, renderViewport]);

    useEffect(() => {
        loadedDrawingNoteIdRef.current = null;
        loadedDrawingSourceRef.current = null;
        drawingCanvasRef.current = null;
    }, [activeNote?.id]);

    useEffect(() => {
        renderCanvas();
        window.addEventListener('resize', renderCanvas);
        return () => window.removeEventListener('resize', renderCanvas);
    }, [renderCanvas]);

    useEffect(() => {
        const stage = canvasStageRef.current;
        if (!stage || typeof ResizeObserver === 'undefined') return;
        const observer = new ResizeObserver(() => renderCanvas());
        observer.observe(stage);
        return () => observer.disconnect();
    }, [renderCanvas]);

    useEffect(() => {
        const frame = window.requestAnimationFrame(renderCanvas);
        return () => window.cancelAnimationFrame(frame);
    }, [canvasExpanded, renderCanvas]);

    const getCanvasPoint = (event: React.PointerEvent<HTMLCanvasElement>) => {
        const canvas = canvasRef.current;
        if (!canvas) return { x: 0, y: 0 };
        const rect = canvas.getBoundingClientRect();
        const { sourceWidth, sourceHeight } = getViewportSourceSize();
        return {
            x: Math.max(0, Math.min(sourceWidth, ((event.clientX - rect.left) / rect.width) * sourceWidth)),
            y: Math.max(0, Math.min(sourceHeight, ((event.clientY - rect.top) / rect.height) * sourceHeight)),
        };
    };

    const drawToPoint = (point: { x: number; y: number }) => {
        const drawing = drawingCanvasRef.current;
        const previous = lastPointRef.current;
        if (!drawing || !previous) return;
        drawing.stroke(previous, point, brushSize * NOTE_CANVAS_BACKING_SCALE * (drawMode === 'erase' ? 2.3 : 1), brushColor, drawMode === 'erase');
        lastPointRef.current = point;
        renderViewport();
    };

    const drawPoint = (point: { x: number; y: number }) => {
        drawingCanvasRef.current?.stroke(point, point, Math.max(2, brushSize * NOTE_CANVAS_BACKING_SCALE * (drawMode === 'erase' ? 2.3 : 1)), brushColor, drawMode === 'erase');
        renderViewport();
    };

    const addNote = () => {
        const note = createBlankNote();
        setNotes(current => [note, ...current]);
        setActiveNoteId(note.id);
    };

    const deleteNote = (noteId: string) => {
        drawingSavesRef.current.delete(noteId);
        const next = notes.filter(note => note.id !== noteId);
        const replacement = next[0] || createBlankNote();
        setNotes(next.length ? next : [replacement]);
        if (activeNoteId === noteId) {
            setActiveNoteId(replacement.id);
        }
    };

    const addTask = () => {
        const text = taskDraft.trim();
        if (!activeNote || !text) return;
        updateActiveNote({
            tasks: [
                ...activeNote.tasks,
                { id: createNoteId(), text, done: false, priority: 'normal' },
            ],
        });
        setTaskDraft('');
    };

    const updateTask = (taskId: string, patch: Partial<NoteTask>) => {
        if (!activeNote) return;
        updateActiveNote({
            tasks: activeNote.tasks.map(task => task.id === taskId ? { ...task, ...patch } : task),
        });
    };

    const removeTask = (taskId: string) => {
        if (!activeNote) return;
        updateActiveNote({ tasks: activeNote.tasks.filter(task => task.id !== taskId) });
    };

    const clearCanvas = () => {
        const canvas = canvasRef.current;
        if (!canvas) return;
        const ctx = canvas.getContext('2d');
        if (!ctx) return;
        paintCanvasBackground(ctx, canvas);
        drawingCanvasRef.current?.clear();
        if (activeNote) drawingSavesRef.current.delete(activeNote.id);
        loadedDrawingSourceRef.current = null;
        updateActiveNote({ drawing: undefined });
    };

    const completedTasks = activeNote?.tasks.filter(task => task.done).length || 0;

    if (!notesReady && storageError) {
        return <section className="notes-view no-drag-region">
            <p role="alert" className="p-4">{storageError}</p>
            <button type="button" className="settings-footer-button secondary" onClick={() => {
                setStorageError('');
                setAttempt(value => value + 1);
            }}>{tr("Повторить загрузку")}</button>
        </section>;
    }
    if (!notesReady) {
        return <section className="notes-view no-drag-region" aria-live="polite">{tr("Загружаю заметки…")}</section>;
    }

    return (
        <section className="notes-view no-drag-region">
            {storageError && <p role="alert" className="px-4 py-2 text-sm text-amber-300">{storageError}</p>}
            <div className="notes-shell">
                <aside className="notes-list">
                    <button type="button" className="notes-list-add" onClick={addNote}>
                        <Plus size={14} />
                        {tr("Новая заметка")}
                    </button>
                    {notes.map(note => (
                        <div
                            key={note.id}
                            className={`note-list-item ${note.id === activeNote?.id ? 'active' : ''}`}
                        >
                            <button type="button" onClick={() => setActiveNoteId(note.id)}>
                                <span>{note.title || tr("Без названия")}</span>
                                <small>{note.tasks.filter(task => !task.done).length} {tr("задач ·")} {formatNoteDate(note.updatedAt)}</small>
                            </button>
                            <button
                                type="button"
                                className="note-list-delete"
                                onClick={() => deleteNote(note.id)}
                                title={tr("Удалить заметку")}
                                aria-label={tr("Удалить заметку")}
                            >
                                <X size={13} />
                            </button>
                        </div>
                    ))}
                </aside>
                {activeNote && (
                    <div className="note-editor">
                        <div className="note-editor-main">
                            <input
                                className="note-title-input"
                                value={activeNote.title}
                                onChange={event => updateActiveNote({ title: event.target.value })}
                                placeholder={tr("Название")}
                            />
                            <textarea
                                className="note-body-input"
                                value={activeNote.body}
                                onChange={event => updateActiveNote({ body: event.target.value })}
                                placeholder={tr("Мысль, план, ссылка, кусок промпта...")}
                            />
                        </div>
                        <div className="note-task-panel">
                            <div className="note-task-heading">
                                <div>
                                    <strong>{tr("Задачи")}</strong>
                                    <span>{completedTasks}/{activeNote.tasks.length} {tr("выполнено")}</span>
                                </div>
                                <CheckSquare2 size={16} />
                            </div>
                            <form
                                className="note-task-form"
                                onSubmit={event => {
                                    event.preventDefault();
                                    addTask();
                                }}
                            >
                                <input
                                    value={taskDraft}
                                    onChange={event => setTaskDraft(event.target.value)}
                                    placeholder={tr("Добавить задачу")}
                                />
                                <button type="submit" title={tr("Добавить")}><Plus size={14} /></button>
                            </form>
                            <div className="note-task-list">
                                {activeNote.tasks.length === 0 ? (
                                    <div className="note-task-empty">{tr("Задач пока нет")}</div>
                                ) : activeNote.tasks.map(task => (
                                    <div className={`note-task-row ${task.done ? 'done' : ''}`} key={task.id}>
                                        <input
                                            type="checkbox"
                                            checked={task.done}
                                            onChange={event => updateTask(task.id, { done: event.target.checked })}
                                            aria-label={tr("Готово")}
                                        />
                                        <input
                                            type="text"
                                            value={task.text}
                                            onChange={event => updateTask(task.id, { text: event.target.value })}
                                            aria-label={tr("Текст задачи")}
                                        />
                                        <select
                                            value={task.priority}
                                            onChange={event => updateTask(task.id, { priority: event.target.value as NoteTask['priority'] })}
                                            aria-label={tr("Приоритет")}
                                        >
                                            <option value="low">{tr("Низкий")}</option>
                                            <option value="normal">{tr("Обычный")}</option>
                                            <option value="high">{tr("Высокий")}</option>
                                        </select>
                                        <button type="button" onClick={() => removeTask(task.id)} title={tr("Удалить задачу")}>
                                            <X size={12} />
                                        </button>
                                    </div>
                                ))}
                            </div>
                        </div>
                        <div className={`note-canvas-panel ${canvasExpanded ? 'expanded' : ''}`}>
                            <div className="note-canvas-toolbar">
                                <div className="note-canvas-tools">
                                    <button
                                        type="button"
                                        className={drawMode === 'draw' ? 'active' : ''}
                                        onClick={() => setDrawMode('draw')}
                                        title={tr("Карандаш")}
                                    >
                                        <Pencil size={14} />
                                    </button>
                                    <button
                                        type="button"
                                        className={drawMode === 'erase' ? 'active' : ''}
                                        onClick={() => setDrawMode('erase')}
                                        title={tr("Ластик")}
                                    >
                                        <Eraser size={14} />
                                    </button>
                                </div>
                                <div className="note-color-row">
                                    {NOTE_BRUSH_COLORS.map(color => (
                                        <button
                                            type="button"
                                            key={color}
                                            className={brushColor === color ? 'active' : ''}
                                            style={{ background: color }}
                                            onClick={() => setBrushColor(color)}
                                            title={color}
                                        />
                                    ))}
                                </div>
                                <label className="note-canvas-control">{tr("Кисть")}<input
                                    type="range"
                                    min="2"
                                    max="18"
                                    value={brushSize}
                                    onChange={event => setBrushSize(Number(event.target.value))}
                                    aria-label={tr("Размер кисти")}
                                /></label>
                                <label className="note-canvas-control">{tr("Масштаб")}<input
                                    type="range"
                                    min={NOTE_CANVAS_MIN_ZOOM * 100}
                                    max={NOTE_CANVAS_MAX_ZOOM * 100}
                                    step={5}
                                    value={Math.round(canvasZoom * 100)}
                                    onChange={event => setCanvasZoom(Number(event.target.value) / 100)}
                                    aria-label={tr("Масштаб полотна")}
                                /><span className="note-canvas-zoom">{Math.round(canvasZoom * 100)}%</span></label>
                                <button type="button" className="note-clear-canvas" onClick={clearCanvas}>{tr("Очистить")}</button>
                                <button
                                    type="button"
                                    className="note-expand-canvas"
                                    onClick={() => setCanvasExpanded(value => !value)}
                                    title={canvasExpanded ? tr("Свернуть холст") : tr("Расширить холст")}
                                >
                                    {canvasExpanded ? <Minimize2 size={13} /> : <Maximize2 size={13} />}
                                </button>
                            </div>
                            <div
                                ref={canvasStageRef}
                                className="note-canvas-stage"
                                onWheel={event => {
                                    if (!event.ctrlKey) return;
                                    event.preventDefault();
                                    const direction = event.deltaY > 0 ? -0.1 : 0.1;
                                    setCanvasZoom(value => Math.max(
                                        NOTE_CANVAS_MIN_ZOOM,
                                        Math.min(NOTE_CANVAS_MAX_ZOOM, Number((value + direction).toFixed(2))),
                                    ));
                                }}
                            >
                                <canvas
                                    ref={canvasRef}
                                    className="note-canvas"
                                    onPointerDown={event => {
                                        drawingRef.current = true;
                                        event.currentTarget.setPointerCapture(event.pointerId);
                                        const point = getCanvasPoint(event);
                                        lastPointRef.current = point;
                                        drawPoint(point);
                                    }}
                                    onPointerMove={event => {
                                        if (!drawingRef.current) return;
                                        drawToPoint(getCanvasPoint(event));
                                    }}
                                    onPointerUp={event => {
                                        drawingRef.current = false;
                                        lastPointRef.current = null;
                                        event.currentTarget.releasePointerCapture(event.pointerId);
                                        persistCanvas();
                                    }}
                                    onPointerCancel={() => {
                                        drawingRef.current = false;
                                        lastPointRef.current = null;
                                        persistCanvas();
                                    }}
                                />
                            </div>
                        </div>
                    </div>
                )}
            </div>
        </section>
    );
}

