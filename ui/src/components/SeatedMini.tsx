import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import './SeatedMini.css';
import still from '../assets/vera-mini-seated-neutral.webp';
import atlas from '../assets/vera-mini-seated-poses.webp';
import musicAtlas from '../assets/vera-mini-seated-music.webp';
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
export default function SeatedMini({width, animate, music, motionAllowed}:{
    width:number; animate:boolean; music:boolean; motionAllowed:boolean;
}) {
    const [ready,setReady]=useState(false);
    const [neutralReady,setNeutralReady]=useState(false);
    const [visual,setVisual]=useState(seatStill);
    const surface=useRef<HTMLCanvasElement>(null);
    const neutralImage=useRef<HTMLImageElement|null>(null);
    const posesImage=useRef<HTMLImageElement|null>(null);
    const [musicImage,setMusicImage]=useState<HTMLImageElement|null>(null);
    const [musicFrame,setMusicFrame]=useState(0);
    const needMusic=motionAllowed && (music || musicFrame!==0);
    // The additional sheet is fetched/decoded on playback, never for a user
    // who isn't listening. Drop our decoded reference after the return to idle.
    useEffect(()=>{
        if(!needMusic){setMusicImage(null);return;}
        let alive=true;
        const image=new Image();image.src=musicAtlas;
        void image.decode().then(()=>{if(alive)setMusicImage(image);},()=>{});
        return ()=>{alive=false;};
    },[needMusic]);
    // Cells 0..8: put the headphones on; 9..32: a seamless seated groove.
    // Interruptions reverse at the current pose, even midway through putting
    // them on. Settle wrists before removing the band, without a stance swap.
    useEffect(()=>{
        if(!motionAllowed){setMusicFrame(0);return;}
        if(!musicImage || (!music && musicFrame===0))return;
        let next:number, delay:number;
        if(music){
            next=musicFrame===32?9:musicFrame+1;
            delay=musicFrame<9?95:115;
        }else if(musicFrame>9){
            next=musicFrame<21?musicFrame-1:musicFrame===32?9:musicFrame+1;
            delay=48;
        }else{
            next=musicFrame===9?7:musicFrame-1;
            delay=85;
        }
        const id=window.setTimeout(()=>setMusicFrame(next),delay);
        return ()=>window.clearTimeout(id);
    },[music,motionAllowed,musicImage,musicFrame]);
    const inMusic=motionAllowed && musicImage!==null && (music || musicFrame!==0);
    const musicPhase=inMusic?(music?(musicFrame<9?'put-on':'listening'):'take-off'):undefined;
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
        if (!animate || !ready || inMusic) return;
        return beginSeatIdle(setVisual);
    },[animate,ready,inMusic]);
    const moving=animate && ready && !inMusic;
    const frame=moving ? visual.frame : 0;
    const kind=inMusic ? 'music' : moving ? visual.gesture : 'still';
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
        if(inMusic && musicImage){
            // Only the upper drawing changes. The legs, seat, and shoes below
            // this strip are always the untouched, full-size neutral raster.
            context.clearRect(0,22,144,116);
            context.drawImage(musicImage,(musicFrame%8)*144,Math.floor(musicFrame/8)*116,
                144,116,0,22,144,116);
        }
    },[moving,frame,neutralReady,ready,inMusic,musicImage,musicFrame]);
    return <span aria-hidden="true" className="mini-seated-art seated-idle" style={{width}}
        data-gesture={kind} data-frame={inMusic?musicFrame:frame} data-music-phase={musicPhase}
        data-ready={moving || inMusic} data-blinking={inMusic?(musicFrame===20 || musicFrame===21):frame===1||frame===21}
        data-breathing={!inMusic && (frame===20||frame===21)}>
        <canvas aria-hidden="true" className="seated-tile" width={144} height={192} ref={surface}/>
    </span>;
}
