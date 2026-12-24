import { tr, useVeraLocale } from "../services/i18n";
import { useCallback, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type CSSProperties } from 'react';
import { Expand, Maximize, Minus, Plus, RotateCcw, Search, Shrink, SlidersHorizontal, X } from 'lucide-react';
import { formatFactDate, getMemorySourceLabel, type MemoryPayload } from '../services/memory';
import { indexMemory, layoutGraph, type GraphNode, type Point } from './memoryGraph';
import './MemoryMap.css';

const CONTROL_CLEARANCE = 40;
const ZOOM_STEP = 1.25;
const MAX_ZOOM = 5;
type Camera = Point & { scale: number };

export default function MemoryMap({ memory }: { memory: MemoryPayload }) {
    const { locale } = useVeraLocale();
    const index = useMemo(() => indexMemory(memory), [memory, locale]);
    const [query, setQuery] = useState('');
    const [pinned, setPinned] = useState(false);
    const [linked, setLinked] = useState(false);
    const [hidden, setHidden] = useState(new Set<string>());
    const [palette, setPalette] = useState<Record<string, string>>({});
    const [radius, setRadius] = useState(1);
    const [distance, setDistance] = useState(1);
    const [stroke, setStroke] = useState(1);
    const [labels, setLabels] = useState(true);
    const [panel, setPanel] = useState(false);
    const [expanded, setExpanded] = useState(false);
    const [hovered, setHovered] = useState('');
    const [selectedId, setSelectedId] = useState('root');
    const [zoomPercent, setZoomPercent] = useState(100);
    const layout = useMemo(() => layoutGraph(index, query, hidden, pinned, linked, distance),
        [index, query, hidden, pinned, linked, distance]);
    const dialog = useRef<HTMLDialogElement>(null);
    const expandButton = useRef<HTMLButtonElement>(null);
    const filterButton = useRef<HTMLButtonElement>(null);
    const ignoreClick = useRef(false);
    const [, redraw] = useState(0);
    const viewport = useRef<HTMLDivElement>(null);
    const layer = useRef<HTMLDivElement>(null);
    const camera = useRef<Camera>({ x: 0, y: 0, scale: 1 });
    const size = useRef({ width: 0, height: 0 });
    const fitted = useRef(true);
    const drag = useRef<{ pointerId: number; start: Point; camera: Camera; node?: GraphNode; moved: boolean } | null>(null);

    const fitScale = useCallback(() => Math.min(
        1.45, (size.current.width - 32) / layout.width, (size.current.height - 32 - 2 * CONTROL_CLEARANCE) / layout.height,
    ), [layout.height, layout.width]);
    const move = useCallback(({ x, y, scale }: Camera) => {
        const margin = 30;
        const next = {
            x: Math.max(margin - layout.width * scale, Math.min(size.current.width - margin, x)),
            y: Math.max(margin - layout.height * scale, Math.min(size.current.height - margin, y)),
            scale,
        };
        if (scale !== camera.current.scale) setZoomPercent(Math.round(scale * 100));
        camera.current = next;
        if (layer.current) layer.current.style.transform = `translate(${next.x}px, ${next.y}px) scale(${scale})`;
    }, [layout.height, layout.width]);

    const fit = useCallback(() => {
        const scale = fitScale();
        if (scale <= 0) return;
        fitted.current = true;
        move({
            scale,
            x: (size.current.width - layout.width * scale) / 2,
            y: (size.current.height - layout.height * scale) / 2,
        });
    }, [fitScale, layout.height, move]);

    const zoom = useCallback((factor: number, anchor?: Point) => {
        const point = anchor ?? { x: size.current.width / 2, y: size.current.height / 2 };
        const view = camera.current;
        const scale = Math.min(MAX_ZOOM, Math.max(Math.min(0.25, fitScale()), view.scale * factor));
        if (scale === view.scale) return;
        const ratio = scale / view.scale;
        fitted.current = false;
        move({ scale, x: point.x - (point.x - view.x) * ratio, y: point.y - (point.y - view.y) * ratio });
    }, [fitScale, move]);

    useLayoutEffect(() => { fitted.current = true; fit(); }, [layout, expanded, fit]);

    useLayoutEffect(() => {
        const element = viewport.current;
        if (!element) return;
        const resize = () => {
            const width = element.clientWidth;
            const height = element.clientHeight;
            if (width <= 32 || height <= 32 + CONTROL_CLEARANCE) return;
            const previous = size.current;
            size.current = { width, height };
            if (fitted.current) fit();
            else move({ ...camera.current, x: camera.current.x + (width - previous.width) / 2, y: camera.current.y + (height - previous.height) / 2 });
        };
        const wheel = (event: WheelEvent) => {
            if (!event.deltaY) return;
            event.preventDefault();
            const rect = element.getBoundingClientRect();
            const units = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? element.clientHeight : 1;
            zoom(Math.exp(-event.deltaY * units * 0.002), { x: event.clientX - rect.left - element.clientLeft, y: event.clientY - rect.top - element.clientTop });
        };
        const observer = new ResizeObserver(resize);
        observer.observe(element);
        element.addEventListener('wheel', wheel, { passive: false });
        resize();
        return () => {
            observer.disconnect();
            element.removeEventListener('wheel', wheel);
        };
    }, [fit, move, zoom]);

    const selected = layout.nodes.find(node => node.id === selectedId) ?? layout.nodes[0];
    const keyDown = (event: KeyboardEvent<HTMLDivElement>) => {
        if (event.ctrlKey || event.altKey || event.metaKey) return;
        const shift: Record<string, Point> = { ArrowLeft: { x: 36, y: 0 }, ArrowRight: { x: -36, y: 0 }, ArrowUp: { x: 0, y: 36 }, ArrowDown: { x: 0, y: -36 } };
        const amount = shift[event.key];
        if (amount) {
            fitted.current = false;
            move({ ...camera.current, x: camera.current.x + amount.x, y: camera.current.y + amount.y });
        } else if (event.key === '+' || event.key === '=') zoom(ZOOM_STEP);
        else if (event.key === '-') zoom(1 / ZOOM_STEP);
        else if (event.key === '0') fit();
        else return;
        event.preventDefault();
    };


    useLayoutEffect(() => {
        const el = dialog.current!;
        if (expanded) {
            el.close();
            el.showModal();
            expandButton.current?.focus();
        } else {
            if (el.open) el.close();
            el.show();
        }
    }, [expanded]);

    const color = (group: string) => palette[group] || index.groups.get(group)?.color || 'var(--vera-text)';
    const focus = hovered || (selected.kind === 'root' ? '' : selected.id);
    const neighbors = new Set([focus]);
    const links: { node: GraphNode; word?: string }[] = [];
    for (const { from, to, word } of layout.edges) {
        if (from.id === focus) neighbors.add(to.id);
        if (to.id === focus) neighbors.add(from.id);
        if (from === selected) links.push({ node: to, word });
        if (to === selected && from.kind !== 'root') links.push({ node: from, word });
    }
    const select = (node: GraphNode) => {
        setSelectedId(node.id);
        const { width, height } = size.current;
        const { scale, x, y } = camera.current;
        if (node.x * scale + x < 42 || node.x * scale + x > width - 42 ||
            node.y * scale + y < 24 || node.y * scale + y > height - 52) {
            fitted.current = false;
            move({ scale, x: width / 2 - node.x * scale, y: height / 2 - node.y * scale });
        }
    };
    const reset = () => {
        setHidden(new Set()); setPinned(false); setLinked(false); setLabels(true);
        setDistance(1); setRadius(1); setStroke(1); setQuery(''); setSelectedId('root'); setPalette({});
    };
    const toggle = (title: string, value: boolean, update: (v: boolean) => void) =>
        <button type="button" className="mg-toggle" role="switch" aria-checked={value} onClick={() => update(!value)}>{title}<i /></button>;
    const slider = (title: string, value: number, update: (v: number) => void) =>
        <label>{title}<input type="range" min=".55" max="1.85" step=".05" value={value}
            onChange={event => update(Number(event.target.value))} /></label>;
    return (
        <dialog ref={dialog} className="memory-map" aria-label={tr("Граф памяти")}
            onKeyDown={event => {
                if (event.key !== 'Escape') return;
                if (query && event.target instanceof HTMLInputElement) setQuery('');
                else if (expanded) { setExpanded(false); setPanel(false); }
                else if (panel) { setPanel(false); filterButton.current?.focus(); }
                else if (selected.kind !== 'root') setSelectedId('root');
                else return;
                event.preventDefault();
                event.stopPropagation();
            }}>
            <header className="mg-header">
                {expanded && <strong>{tr("Граф памяти")}</strong>}
                <div className="mg-search">
                    <Search size={15} />
                    <input type="text" aria-label={tr("Поиск по памяти")} value={query} placeholder={tr("Поиск по памяти")}
                        onChange={e => setQuery(e.target.value)}
                        onKeyDown={e => {
                            if (e.key === 'Enter' && query && layout.visible) {
                                e.preventDefault();
                                select(layout.profile.length ? layout.nodes[0] : layout.nodes.find(n => n.kind === 'entry') ?? layout.nodes[0]);
                            }
                        }} />
                    {query && <button type="button" title={tr("Очистить поиск")} onClick={() => setQuery('')}><X size={14} /></button>}
                </div>
                <button type="button" ref={filterButton} aria-expanded={panel} title={tr("Фильтры и вид")} onClick={() => setPanel(!panel)}>
                    <SlidersHorizontal size={16} /><span>{tr("Фильтры")}</span>
                </button>
                <button type="button" ref={expandButton} title={expanded ? tr("Свернуть граф") : tr("Развернуть граф")}
                    onClick={() => { setExpanded(!expanded); setPanel(!expanded); }}>
                    {expanded ? <Shrink size={17} /> : <Expand size={17} />}
                </button>
            </header>
            <div className="mg-body">
                <div className="memory-map-stage">
                    <div className="memory-map-viewport" ref={viewport} role="region" aria-label={tr("Карта памяти")} tabIndex={0} onKeyDown={keyDown}
                        onPointerDown={event => {
                            if (event.button !== 0 || drag.current) return;
                            const button = (event.target as Element).closest('button');
                            const node = layout.nodes.find(n => n.id === button?.dataset.id);
                            const target = button ?? event.currentTarget;
                            target.setPointerCapture(event.pointerId);
                            ignoreClick.current = false;
                            drag.current = { pointerId: event.pointerId, start: { x: event.clientX, y: event.clientY },
                                camera: camera.current, node: node?.kind !== 'root' && node ? { ...node } : undefined, moved: false };
                            target.focus({ preventScroll: true });
                        }}
                        onPointerMove={event => {
                            const d = drag.current;
                            if (!d || d.pointerId !== event.pointerId) return;
                            const dx = event.clientX - d.start.x, dy = event.clientY - d.start.y;
                            if (Math.abs(dx) + Math.abs(dy) < 4 && !d.moved) return;
                            d.moved = true;
                            fitted.current = false;
                            event.currentTarget.dataset.dragging = 'true';
                            if (!d.node) move({ x: d.camera.x + dx, y: d.camera.y + dy, scale: d.camera.scale });
                            else {
                                const n = layout.nodes.find(n => n.id === d.node?.id);
                                if (!n) return;
                                n.x = Math.min(layout.width - 18, Math.max(18, d.node.x + dx / d.camera.scale));
                                n.y = Math.min(layout.height - 18, Math.max(18, d.node.y + dy / d.camera.scale));
                                redraw(frame => frame + 1);
                            }
                        }}
                        onLostPointerCapture={event => {
                            if (drag.current?.pointerId !== event.pointerId) return;
                            ignoreClick.current = drag.current.moved;
                            drag.current = null;
                            delete event.currentTarget.dataset.dragging;
                        }}
                        onClick={event => {
                            if (!ignoreClick.current && !(event.target as Element).closest('button')) setSelectedId('root');
                        }}>
                        <div ref={layer} className={zoomPercent < 78 ? "memory-map-layer distant" : "memory-map-layer"} style={{ width: layout.width, height: layout.height }}>
                            <svg className="memory-map-edges" aria-hidden="true" width={layout.width} height={layout.height}>
                                {layout.edges.map(({ from, to, word }) => {
                                    const active = from.id === focus || to.id === focus;
                                    return <line key={from.id + '/' + to.id} vectorEffect="non-scaling-stroke"
                                        className={active ? 'active' : ''} x1={from.x} x2={to.x} y1={from.y} y2={to.y}
                                        stroke={active ? color(to.group) : 'var(--vera-muted)'}
                                        strokeWidth={stroke * (active ? 1.9 : 1.12)} strokeDasharray={word ? '4 3' : undefined}
                                        opacity={active ? .96 : focus ? .13 : .4} />;
                                })}
                            </svg>
                            {layout.nodes.map(node => {
                                const active = neighbors.has(node.id);
                                const diameter = (node.kind === 'root' ? 22 : 8 + Math.min(12, Math.sqrt(node.degree) * 3)) * radius;
                                const showLabel = node.kind !== 'entry' || focus === node.id || (labels && (active || zoomPercent >= 54));
                                return <button type="button" key={node.id} data-id={node.id} title={node.label} aria-label={node.label}
                                    aria-pressed={selected === node} className={`memory-map-node ${node.kind}${focus && !active ? ' muted' : ''}`}
                                    style={{ left: node.x, top: node.y, '--dot': color(node.group), '--diameter': diameter + 'px' } as CSSProperties}
                                    onPointerEnter={() => { if (!drag.current) setHovered(node.id); }}
                                    onPointerLeave={() => setHovered('')}
                                    onFocus={e => { if (!drag.current && e.currentTarget.matches(':focus-visible')) select(node); }}
                                    onClick={e => { if (!ignoreClick.current || !e.detail) select(node); }}>
                                    <i aria-hidden="true" className={node.fact?.pinned ? 'pinned' : ''} />
                                    <span hidden={!showLabel}>{node.label}</span>
                                </button>;
                            })}
                        </div>
                        {!layout.visible && index.total > 0 && <div className="mg-empty">{tr("Нет совпадений")}</div>}
                    </div>
                    <div className="memory-map-tools" role="group" aria-label={tr("Масштаб карты")}>
                        <button type="button" title={tr("Уменьшить")} aria-label={tr("Уменьшить масштаб")} onClick={() => zoom(1 / ZOOM_STEP)}><Minus size={15} /></button>
                        <span>{zoomPercent}%</span>
                        <button type="button" title={tr("Увеличить")} aria-label={tr("Увеличить масштаб")} onClick={() => zoom(ZOOM_STEP)}><Plus size={15} /></button>
                        <button type="button" title={tr("Показать всю карту")} aria-label={tr("Показать всю карту")} onClick={fit}><Maximize size={14} /></button>
                    </div>
                    <small className="mg-count">{layout.visible} {tr("из")} {index.total} {tr("записей")}</small>
                </div>
                {panel && <aside className="mg-settings" aria-label={tr("Параметры графа")}>
                    <div className="mg-settings-head"><strong>{tr("Фильтры")}</strong>
                        <button type="button" title={tr("Сбросить параметры")} onClick={reset}><RotateCcw size={14} /></button>
                        <button type="button" title={tr("Скрыть фильтры")} onClick={() => { setPanel(false); filterButton.current?.focus(); }}><X size={15} /></button>
                    </div>
                    {toggle(tr("Закреплённые"), pinned, setPinned)}
                    {toggle(tr("Есть общие слова"), linked, setLinked)}
                    <details open><summary>{tr("Группы")}</summary>
                        {[...index.groups].map(([key, group]) => <div key={key} className="mg-group">
                            <input type="color" aria-label={tr("Цвет группы ") + group.label} value={color(key)} onChange={e => setPalette({ ...palette, [key]: e.target.value })} />
                            <button type="button" aria-pressed={!hidden.has(key)} onClick={() => {
                                const next = new Set(hidden);
                                if (next.has(key)) next.delete(key); else next.add(key);
                                setHidden(next);
                            }}>{group.label}<small>{group.count}</small></button>
                        </div>)}
                    </details>
                    <details open><summary>{tr("Отображение")}</summary>
                        {toggle(tr("Подписи"), labels, setLabels)}
                        {slider(tr("Размер узлов"), radius, setRadius)}
                        {slider(tr("Толщина линий"), stroke, setStroke)}
                        {slider(tr("Расстояние"), distance, setDistance)}
                    </details>
                    <p>{tr("Основные сведения находятся в карточке центрального узла. Сплошные линии связывают группы. Пунктир соединяет записи с общими словами.")}</p>
                </aside>}
            </div>
            <aside className="memory-map-details" aria-label={tr("Карточка памяти")} aria-live="polite">
                {selected.kind === 'root' ? <>
                    <strong>{index.name}</strong>
                    {layout.profile.some(([key]) => key !== 'имя') && (
                        <dl className="mg-profile-card">
                            {layout.profile.filter(([key]) => key !== 'имя').map(([key, value]) => (
                                <div key={key}><dt>{key}</dt><dd>{value}</dd></div>
                            ))}
                        </dl>
                    )}
                    {layout.count > layout.visible && <span>{tr("Показаны первые")} {layout.visible} {tr("записей. Уточните поиск.")}</span>}
                </> : <>
                    <button className="mg-dismiss" type="button" title={tr("Закрыть карточку")} onClick={() => setSelectedId('root')}><X size={15} /></button>
                    <strong>{index.groups.get(selected.group)?.label}</strong>
                    {selected.fact?.pinned && <span>{tr("Закреплено")}</span>}
                    {selected.fact?.source && <span>{tr("Источник —")} {getMemorySourceLabel(selected.fact.source)}</span>}
                    {selected.fact?.timestamp && <span>{formatFactDate(selected.fact.timestamp)}</span>}
                    {selected.kind === 'entry' && <p>{!selected.fact && selected.label + ' — '}{selected.text}</p>}
                </>}
                {links.map(({ node, word }) => <button key={node.id} type="button" className="mg-link" title={node.label}
                    onClick={() => select(node)}>
                    <i style={{ background: color(node.group) }} />
                    <span>{word && '«' + word + '» · '}{node.label}</span>
                </button>)}
                {layout.visible === 0 && !!index.total && <button type="button" onClick={reset}>{tr("Сбросить фильтры")}</button>}
            </aside>
        </dialog>
    );
}

