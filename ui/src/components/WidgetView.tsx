import { tr, fmt } from "../services/i18n";
import { useEffect, useRef, useState, type PointerEvent } from 'react';
import { Edit, Mic, MicOff, X } from 'lucide-react';
import { useVeraTheme } from '../services/theme';
import VeraMini from './VeraMini';
import SeatedMini, { usePerch } from './SeatedMini';

const poses = { get idle() { return tr("Готова") }, get thinking() { return tr("Думаю") }, get searching() { return tr("Ищет в интернете") }, get searchingFiles() { return tr("Ищет файлы") }, get listening() { return tr("Слушаю") }, get speaking() { return tr("Говорю") } };
type Pose = keyof typeof poses;
type NativeMotion = 'still' | 'left' | 'right' | 'jump';
type LocalMotion = 'still' | 'jump' | 'hop' | 'rest' | 'greet' | 'yawn';
type Gaze = { x: number; y: number };
type ReactionKind = 'puzzled' | 'shy';
type PendingReaction = { id: string; kind: ReactionKind; expiresAt: number };
type ActiveReaction = { kind: ReactionKind; serial: number };
type DragMotion = 'still' | 'left' | 'right';
type Snapshot = { pose: Pose; fileSearchTailMs?: number; deadline: number | null; micActive: boolean; ready: boolean };
const YAWN_AFTER = 50_000;
const SLEEP_AFTER = 60_000;
const REACTION_TTL = 20_000;
const REACTION_COOLDOWN = 3_000;
const REACTION_DURATION: Record<ReactionKind, number> = { puzzled: 2180, shy: 2200 };
const reduced = () => window.matchMedia('(prefers-reduced-motion: reduce)').matches;

function Countdown({ deadline }: { deadline: number }) {
    const [remaining, setRemaining] = useState(0);
    useEffect(() => {
        let timer: number;
        function tick() {
            const seconds = Math.ceil(deadline - Date.now() / 1000);
            setRemaining(seconds);
            if (seconds > 0) timer = window.setTimeout(tick, 1000);
        }
        tick();
        return () => clearTimeout(timer);
    }, [deadline]);
    if (remaining <= 0) return null;
    const parts = [Math.floor(remaining / 3600), Math.floor(remaining / 60) % 60, remaining % 60];
    return <span className="mini-timer">{parts.map(v => String(v).padStart(2, '0')).join(':')}</span>;
}

export default function WidgetView() {
    useVeraTheme();
    const desktop = window.veraDesktop;
    const [state, setState] = useState<Snapshot>({ pose: 'idle', deadline: null, micActive: false, ready: false });
    const [nativeMotion, setNativeMotion] = useState<NativeMotion>('still');
    const [dragMotion, setDragMotion] = useState<DragMotion>('still');
    const [quickError, setQuickError] = useState('');
    const [localMotion, setLocalMotion] = useState<LocalMotion>('still');
    const [autonomy, setAutonomy] = useState(false);
    const [motionAllowed, setMotionAllowed] = useState(() => !reduced());
    const [hovered, setHovered] = useState(false);
    const [visible, setVisible] = useState(true);
    const [hidden, setHidden] = useState(document.hidden);
    const drag = useRef<{ x: number; y: number; id: number } | null>(null);
    const moved = useRef(false);
    const lastGreeting = useRef(Number.NEGATIVE_INFINITY);
    const [gaze, setGaze] = useState<Gaze | null>(null);
    const [musicPlaying, setMusicPlaying] = useState(false);
    const [pointerHeld, setPointerHeld] = useState(false);
    const [pendingReaction, setPendingReaction] = useState<PendingReaction | null>(null);
    const [activeReaction, setActiveReaction] = useState<ActiveReaction | null>(null);
    const lastReaction = useRef({ id: '', at: Number.NEGATIVE_INFINITY });
    const reactionSerial = useRef(0);
    const visibleRef = useRef(true);
    const perch = usePerch(visible && !hidden);
    const perched = perch.mode !== 'floating';
    const suppressed = perch.mode === 'hidden';

    // Only the visible widget polls; one native query at a time, no audio capture.
    useEffect(() => {
        if (!desktop || !visible || hidden || suppressed || !motionAllowed) {
            setMusicPlaying(false);
            return;
        }
        let active = true;
        let timer: number;
        async function sample() {
            let playing = false;
            try { playing = (await desktop?.invoke<boolean>('widget-music-playing')) === true; } catch { /* OS or older native version unavailable */ }
            if (!active) return;
            setMusicPlaying(playing);
            timer = window.setTimeout(sample, 1500);
        }
        void sample();
        return () => { active = false; window.clearTimeout(timer); };
    }, [desktop, visible, hidden, suppressed, motionAllowed]);

    useEffect(() => {
        if (musicPlaying) desktop?.send('widget-cancel-roam');
    }, [desktop, musicPlaying]);

    useEffect(() => {
        const preference = window.matchMedia('(prefers-reduced-motion: reduce)');
        const clearReaction = () => { setPendingReaction(null); setActiveReaction(null); };
        const onPreference = () => {
            setMotionAllowed(!preference.matches);
            if (preference.matches) clearReaction();
        };
        const visibility = () => {
            setHidden(document.hidden);
            if (document.hidden) clearReaction();
        };
        const onShow = (_: unknown, show: boolean) => {
            visibleRef.current = show;
            setVisible(show);
            if (!show) {
                clearReaction();
                setHovered(false);
                setDragMotion('still');
                setPointerHeld(false);
            }
            if (show) lastGreeting.current = performance.now();
            setLocalMotion(show && !reduced() ? 'greet' : 'still');
        };
        const onMotion = (_: unknown, next: NativeMotion) => setNativeMotion(next);
        const onDragMotion = (_: unknown, next: DragMotion) => setDragMotion(next);
        const onAutonomy = (_: unknown, enabled: boolean) => setAutonomy(enabled);
        let settle: number | undefined;
        const onState = (_: unknown, value: Snapshot | null) => {
            if (!value) return;
            window.clearTimeout(settle);
            // Fast lookups can already be finished when this window receives their events.
            // Animate the remaining interval without delaying the chat or polling the kernel.
            const remaining = value.fileSearchTailMs ?? 0;
            if (value.pose === 'idle' && remaining > 0 && visibleRef.current && !document.hidden) {
                setState({ ...value, pose: 'searchingFiles' });
                settle = window.setTimeout(() => setState(value), remaining);
            } else setState(value);
        };
        const onReaction = (_: unknown, value: unknown) => {
            if (value === null) { clearReaction(); return; }
            const event = value as { id?: unknown; kind?: unknown } | undefined;
            if (!event || typeof event.id !== 'string' || (event.kind !== 'puzzled' && event.kind !== 'shy')) return;
            const now = performance.now();
            if (!visibleRef.current || document.hidden || preference.matches || event.id === lastReaction.current.id ||
                now - lastReaction.current.at < REACTION_COOLDOWN) return;
            lastReaction.current = { id: event.id, at: now };
            setPendingReaction({ id: event.id, kind: event.kind, expiresAt: now + REACTION_TTL });
        };
        preference.addEventListener('change', onPreference);
        document.addEventListener('visibilitychange', visibility);
        desktop?.on('widget-visibility-changed', onShow);
        desktop?.on('widget-motion', onMotion);
        desktop?.on('widget-drag-motion', onDragMotion);
        desktop?.on('widget-autonomy-changed', onAutonomy);
        desktop?.on('widget-state', onState);
        desktop?.on('widget-reaction', onReaction);
        return () => {
            window.clearTimeout(settle);
            preference.removeEventListener('change', onPreference);
            document.removeEventListener('visibilitychange', visibility);
            desktop?.removeListener('widget-visibility-changed', onShow);
            desktop?.removeListener('widget-motion', onMotion);
            desktop?.removeListener('widget-drag-motion', onDragMotion);
            desktop?.removeListener('widget-autonomy-changed', onAutonomy);
            desktop?.removeListener('widget-state', onState);
            desktop?.removeListener('widget-reaction', onReaction);
        };
    }, [desktop]);

    const canMove = motionAllowed && visible && !hidden && !suppressed && state.pose === 'idle';
    useEffect(() => {
        if (!canMove) {
            if (nativeMotion !== 'still') desktop?.send('widget-stop', true);
            setLocalMotion('still');
        }
    }, [canMove, nativeMotion, desktop]);

    const reactionIdle = canMove && !pointerHeld && dragMotion === 'still' && nativeMotion === 'still' &&
        (localMotion === 'still' || localMotion === 'rest' || localMotion === 'yawn' || localMotion === 'hop');
    const hasReaction = Boolean(pendingReaction || activeReaction);
    useEffect(() => {
        if (hasReaction) desktop?.send('widget-cancel-roam');
    }, [desktop, hasReaction]);
    useEffect(() => {
        if (!pendingReaction) return;
        const remaining = pendingReaction.expiresAt - performance.now();
        const expire = window.setTimeout(() => setPendingReaction(current => current?.id === pendingReaction.id ? null : current), Math.max(0, remaining));
        // A short stable-idle interval prevents the reaction flashing in the gap
        // between a final text event and actual synthesis/speech playback.
        const start = reactionIdle && !activeReaction && remaining > 240 ? window.setTimeout(() => {
            setPendingReaction(current => current?.id === pendingReaction.id ? null : current);
            setActiveReaction({ kind: pendingReaction.kind, serial: ++reactionSerial.current });
        }, 240) : undefined;
        return () => { clearTimeout(expire); if (start !== undefined) clearTimeout(start); };
    }, [pendingReaction, reactionIdle, activeReaction]);
    useEffect(() => {
        if (!activeReaction) return;
        if (!reactionIdle) { setActiveReaction(null); return; }
        const timer = window.setTimeout(() => setActiveReaction(null), REACTION_DURATION[activeReaction.kind]);
        return () => clearTimeout(timer);
    }, [activeReaction, reactionIdle]);

    const quiet = !perched && autonomy && canMove && !musicPlaying && !hasReaction && !hovered && !pointerHeld && dragMotion === 'still';
    useEffect(() => {
        if (!quiet) {
            setLocalMotion(current => current === 'rest' || current === 'hop' || current === 'yawn' ? 'still' : current);
        }
    }, [quiet]);

    useEffect(() => {
        // Sleep is a persistent state, not a timed animation. All other
        // animations finish without restarting the quiet interval.
        if (localMotion === 'still' || localMotion === 'rest') return;
        const duration = { greet: 1440, jump: 640, hop: 640, yawn: 1800 }[localMotion];
        const timeout = window.setTimeout(() => {
            setLocalMotion(current => current === localMotion ? 'still' : current);
        }, duration);
        return () => clearTimeout(timeout);
    }, [localMotion]);

    useEffect(() => {
        if ((localMotion === 'yawn' || localMotion === 'rest') && nativeMotion !== 'still') {
            desktop?.send('widget-stop', true);
        }
    }, [desktop, localMotion, nativeMotion]);

    // Measure real inactivity independently of idle animations. At most one
    // short excursion can happen before the yawn; nothing restarts the clock
    // except interaction, work, visibility or a change to autonomy.
    useEffect(() => {
        if (!desktop || !quiet) return;
        const activity = window.setTimeout(() => {
            if (Math.random() < .5) desktop.send('widget-roam');
            else setLocalMotion('hop');
        }, 26000 + Math.random() * 9000);
        const yawn = window.setTimeout(() => setLocalMotion('yawn'), YAWN_AFTER);
        const sleep = window.setTimeout(() => setLocalMotion('rest'), SLEEP_AFTER);
        return () => {
            clearTimeout(activity);
            clearTimeout(yawn);
            clearTimeout(sleep);
        };
    }, [desktop, quiet]);

    const begin = (e: PointerEvent<HTMLButtonElement>) => {
        if (!e.isPrimary || e.button !== 0) return;
        if (nativeMotion !== 'still') desktop?.send('widget-stop', false);
        setLocalMotion('still');
        setPointerHeld(true);
        moved.current = false;
        drag.current = { x: e.screenX, y: e.screenY, id: e.pointerId };
        e.currentTarget.setPointerCapture(e.pointerId);
    };
    const move = (e: PointerEvent<HTMLButtonElement>) => {
        const start = drag.current;
        if (!start || start.id !== e.pointerId || !(e.buttons & 1)) return;
        if (Math.hypot(e.screenX - start.x, e.screenY - start.y) < 5) return;
        drag.current = null;
        moved.current = true;
        e.currentTarget.releasePointerCapture(e.pointerId);
        desktop?.send('start-dragging');
    };

    const activeMotion = localMotion === 'rest' || localMotion === 'yawn' || nativeMotion === 'still' ? localMotion : nativeMotion;
    const musicIdle = musicPlaying && canMove && !pointerHeld && nativeMotion === 'still' &&
        (localMotion === 'still' || localMotion === 'rest' || localMotion === 'yawn' || localMotion === 'hop');
    const visibleReaction = activeReaction && reactionIdle ? activeReaction : null;
    const motion = motionAllowed && dragMotion !== 'still' ? dragMotion
        : canMove ? (visibleReaction ? visibleReaction.kind : musicIdle ? 'music' : activeMotion === 'hop' ? 'jump' : activeMotion) : 'still';
    const showSeat = perch.mode === 'seated' && state.pose === 'idle' && !visibleReaction;
    const tracksPointer = !perched && canMove && (motion === 'still' || motion === 'greet');
    useEffect(() => {
        if (!desktop || !tracksPointer) return;
        let active = true;
        let timer: number;
        async function sample() {
            let next: Gaze | null = null;
            try {
                const direction = await desktop?.invoke<[number, number] | null>('widget-gaze');
                if (Array.isArray(direction) && direction.length === 2 && direction.every(Number.isFinite)) {
                    next = { x: direction[0], y: direction[1] };
                }
            } catch {
                // Installed web clients that lack this native command stay neutral.
                if (active) setGaze(null);
                return;
            }
            if (!active) return;
            setGaze(previous => previous?.x === next?.x && previous?.y === next?.y ? previous : next);
            // At most one request is in flight. Sample less often outside the nearby zone.
            timer = window.setTimeout(sample, next ? 50 : 160);
        }
        void sample();
        return () => {
            active = false;
            window.clearTimeout(timer);
            setGaze(null);
        };
    }, [desktop, tracksPointer]);

    const quick = async (action: 'new-chat' | 'microphone') => {
        setQuickError('');
        try {
            await desktop?.invoke('widget-quick-action', action);
        } catch {
            setQuickError(tr("Не удалось открыть команду мини-Веры"));
        }
    };
    const micLabel = state.micActive ? tr("Выключить микрофон") : tr("Включить микрофон");
    return (
        <div className="vera-widget" data-motion={motion} data-pose={state.pose} data-paused={!visible || hidden}
            data-perch={perch.mode} data-autonomy={autonomy} onPointerEnter={() => setHovered(true)} onPointerLeave={() => setHovered(false)}>
            <button type="button" className="mini-button" aria-label={fmt("Мини-Вера. {0}. Открыть или скрыть чат", [poses[state.pose]])}
                onPointerDown={begin} onPointerMove={move}
                onPointerUp={() => setPointerHeld(false)}
                onLostPointerCapture={() => { drag.current = null; setPointerHeld(false); }}
                onPointerCancel={() => { drag.current = null; setPointerHeld(false); }}
                onPointerEnter={() => {
                    const now = performance.now();
                    if (canMove && (motion === 'still' || motion === 'music') && now - lastGreeting.current >= 10000) {
                        lastGreeting.current = now;
                        setLocalMotion('greet');
                    }
                }}
                onClick={e => {
                    if (e.detail && moved.current) return;
                    desktop?.send('toggle-chat');
                    if (canMove) setLocalMotion('jump');
                }}
                onContextMenu={e => {
                    e.preventDefault();
                    if (canMove && nativeMotion === 'still') {
                        setLocalMotion('still');
                        desktop?.send('widget-run');
                    }
                }}>
                {showSeat && perch.mode === "seated" ? <SeatedMini width={perch.width} animate={autonomy && canMove && !hasReaction}
                    music={musicPlaying && canMove} motionAllowed={canMove}/> :
                    <VeraMini gaze={tracksPointer ? gaze : null} reaction={visibleReaction}/>}
                {visible && !hidden && state.deadline && <Countdown deadline={state.deadline}/>}
            </button>
            <div className="mini-dock" role="group" aria-label={tr("Быстрые действия")}>
                <div className="mini-dock-buttons">
                    <button type="button" title={tr("Новый чат")} aria-label={tr("Новый чат")} onClick={() => void quick('new-chat')}>
                        <Edit size={15} strokeWidth={1.8}/>
                    </button>
                    <button type="button" title={micLabel} aria-label={micLabel} aria-pressed={state.micActive}
                        disabled={!state.ready && !state.micActive} onClick={() => void quick('microphone')}>
                        {state.micActive ? <Mic size={15}/> : <MicOff size={15}/>}
                    </button>
                </div>
            </div>
            {quickError && <span className="mini-quick-error" role="status">{quickError}</span>}
            <button type="button" className="widget-hide-button" aria-label={tr("Скрыть плавающий виджет")}
                title={tr("Скрыть виджет")} onClick={() => desktop?.send('set-widget-visibility', false)}>
                <X size={11} strokeWidth={2.4}/>
            </button>
        </div>
    );
}
