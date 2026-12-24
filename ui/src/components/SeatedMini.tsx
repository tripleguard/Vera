import { useEffect, useState } from 'react';
import still from '../assets/vera-mini-seated-still.webp';
import legs from '../assets/vera-mini-seated-legs.webp';
import wave from '../assets/vera-mini-seated-wave.webp';
type Frame = 'still' | 'legs' | 'wave';
type Perch = { mode: 'floating' | 'hidden' } | { mode: 'seated'; width: number };

export function usePerch(visible: boolean) {
    const [enabled, setEnabled] = useState(false);
    const [perch, setPerch] = useState<Perch>({mode:'floating'});
    const desktop = window.veraDesktop;
    useEffect(() => {
        const change = (_: unknown, value: boolean) => setEnabled(value);
        desktop?.on('widget-seated-changed', change);
        return () => desktop?.removeListener('widget-seated-changed', change);
    }, [desktop]);
    useEffect(() => {
        if (!enabled || !visible || !desktop) { setPerch({mode:'floating'}); return; }
        let alive = true, timer: number;
        const sample = async () => {
            try {
                const next = await desktop.invoke<Perch>('widget-perch');
                if (alive && next) setPerch(old => old.mode === next.mode &&
                    (old.mode !== 'seated' || next.mode !== 'seated' || old.width === next.width) ? old : next);
            } finally { if (alive) timer = window.setTimeout(() => { void sample().catch(() => {}); }, 1500); }
        };
        void sample().catch(() => {});
        return () => { alive = false; clearTimeout(timer); };
    }, [enabled, visible, desktop]);
    return enabled && visible ? perch : {mode:'floating' as const};
}

// Typically only one sleeping timeout. Fixed rest frame between finite, occasional gestures.
// One randomly selected gesture per interval, never a forever-looping animation.
export default function SeatedMini({width, animate}:{width:number; animate:boolean}) {
    const [frame,setFrame] = useState<{kind:Frame; index:number}>({kind:'still',index:0});
    useEffect(() => {
        setFrame({kind:'still', index:0});
        if (!animate) return;
        let timer: number, lastWave = false, number = 0;
        function rest() {
            setFrame({kind:'still',index:number});
            timer = window.setTimeout(() => {
                const roll = Math.random();
                const kind = !lastWave && roll < .28 ? 'wave' : 'legs';
                lastWave = kind === 'wave';
                setFrame({kind,index:++number});
                timer = window.setTimeout(rest, kind === 'wave' ? 1750 : 2750);
            }, 20000 + Math.floor(Math.random()*20001));
        }
        rest();
        return () => window.clearTimeout(timer);
    }, [animate]);
    const kind = animate ? frame.kind : 'still';
    const src = kind === 'still' ? still : (kind === 'legs' ? legs : wave) + '?play=' + (frame.index % 2);
    return <img className="mini-seated-art" aria-hidden="true" alt="" draggable={false}
        data-gesture={kind} src={src} style={{width}}/>;
}
