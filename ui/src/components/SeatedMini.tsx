import { useEffect, useState } from 'react';
import './SeatedMini.css';
import lids from '../assets/vera-mini-seated-blink.webp';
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

// The face tile is a crop of the approved closed-eye wave, not a rescaled face.
// Only two idle wakeups: occasional blink and gesture. Breathing is composited
// locally on the upper body, leaving the seat, skirt and feet anchored.
export default function SeatedMini({width, animate}:{width:number; animate:boolean}) {
    const [frame,setFrame] = useState<{kind:Frame; index:number}>({kind:'still',index:0});
    const [closed,setClosed] = useState(false);
    useEffect(() => {
        setFrame({kind:'still', index:0});
        if (!animate) return;
        let timer: number, lastWave = false, number = 0;
        function rest() {
            setFrame({kind:'still',index:number});
            timer = window.setTimeout(() => {
                const kind = !lastWave && Math.random() < .28 ? 'wave' : 'legs';
                lastWave = kind === 'wave';
                setFrame({kind,index:++number});
                timer = window.setTimeout(rest, kind === 'wave' ? 1750 : 2750);
            }, 20000 + Math.floor(Math.random()*20001));
        }
        rest();
        return () => window.clearTimeout(timer);
    }, [animate]);
    const kind = animate ? frame.kind : 'still';
    useEffect(() => {
        setClosed(false);
        if (!animate || kind !== 'still') return;
        let timer: number;
        function schedule() {
            timer = window.setTimeout(() => {
                setClosed(true);
                timer = window.setTimeout(() => { setClosed(false); schedule(); }, 145);
            }, 3000 + Math.floor(Math.random()*4001));
        }
        schedule();
        return () => clearTimeout(timer);
    }, [animate,kind]);
    if (kind !== 'still' || !animate) {
        const src = kind === 'still' ? still : (kind === 'legs' ? legs : wave) + '?play=' + (frame.index % 2);
        return <img className="mini-seated-art" aria-hidden="true" alt="" draggable={false}
            data-gesture={kind} src={src} style={{width}}/>;
    }
    return <span aria-hidden="true" className="seated-idle" style={{width}}>
        <img className="mini-seated-art seated-base" alt="" draggable={false} data-gesture="still" src={still}/>
        <span className="seated-breath">
            <img className="seated-upper" alt="" draggable={false} src={still}/>
            <img className="seated-lids" data-closed={closed} alt="" draggable={false} src={lids}/>
        </span>
    </span>;
}