import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import './SeatedMini.css';
import still from '../assets/vera-mini-seated-neutral.webp';
import atlas from '../assets/vera-mini-seated-poses.webp';
import { beginSeatIdle, seatStill } from './seatIdle';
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

// Copy each approved cell into the same 144x192 raster surface. At fractional
// DPI, CSS background-position can sample the full atlas slightly differently
// for different cells; the single canvas avoids that source of shimmer.
export default function SeatedMini({width, animate}:{width:number; animate:boolean}) {
    const [ready,setReady]=useState(false);
    const [neutralReady,setNeutralReady]=useState(false);
    const [visual,setVisual]=useState(seatStill);
    const surface=useRef<HTMLCanvasElement>(null);
    const neutralImage=useRef<HTMLImageElement|null>(null);
    const posesImage=useRef<HTMLImageElement|null>(null);
    useEffect(()=>{
        let alive=true;
        const image=new Image();
        image.src=still;
        void image.decode().then(()=>{if(alive){neutralImage.current=image;setNeutralReady(true);}},()=>{});
        return ()=>{alive=false};
    },[]);
    useEffect(()=>{
        if (!animate || ready) return;
        let alive=true;
        const image=new Image();
        image.src=atlas;
        void image.decode().then(()=>{
            if(alive){posesImage.current=image;setReady(true);}
        },()=>{});
        return ()=>{alive=false};
    },[animate,ready]);
    useEffect(()=>{
        setVisual(seatStill);
        if (!animate || !ready) return;
        return beginSeatIdle(setVisual);
    },[animate,ready]);
    const moving=animate && ready;
    const frame=moving ? visual.frame : 0;
    const kind=moving ? visual.gesture : 'still';
    useLayoutEffect(()=>{
        const context=surface.current?.getContext('2d');
        const image=posesImage.current??neutralImage.current;
        if(!context||!image)return;
        // Exact integer crop only when the pose changes, no frame loop or filters.
        context.imageSmoothingEnabled=false;
        context.clearRect(0,0,144,192);
        // Original neutral/eye/breath cells 0..3, original legs cells
        // 4..12, original wave 13..20. Logical frame IDs preserve their
        // individual source timing and allow raster verification.
        const cell=frame===20?2:frame===21?3:frame>=32?frame-28:frame;
        const x=posesImage.current?(cell%5)*144:0;
        const y=posesImage.current?Math.floor(cell/5)*192:0;
        context.drawImage(image,x,y,144,192,0,0,144,192);
    },[moving,frame,neutralReady,ready]);
    return <span aria-hidden="true" className="mini-seated-art seated-idle" style={{width}}
        data-gesture={kind} data-frame={frame} data-ready={moving} data-blinking={frame===1||frame===21}
        data-breathing={frame===20||frame===21}>
        <canvas aria-hidden="true" className="seated-tile" width={144} height={192} ref={surface}/>
    </span>;
}
