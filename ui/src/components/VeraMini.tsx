import { useEffect, useId, useState } from 'react';
import atlas from '../assets/vera-mini-v2.webp';
import lookAtlas from '../assets/vera-mini-look.webp';
import puzzled from '../assets/vera-mini-puzzled.webp';
import shy from '../assets/vera-mini-shy.webp';
import './VeraMini.css';

type Gaze = { x: number; y: number };
const directions = ['e', 'se', 's', 'sw', 'w', 'nw', 'n', 'ne'] as const;

export function miniLookDirection({ x, y }: Gaze) {
    const sector = Math.round(Math.atan2(y, x) * 4 / Math.PI + 8.00001) % 8;
    return directions[sector];
}

export default function VeraMini({ gaze, reaction }: { gaze: Gaze | null; reaction?: { kind: 'puzzled' | 'shy'; serial: number } | null }) {
    const id = useId();
    const [lookReady, setLookReady] = useState(false);
    useEffect(() => {
        let alive = true;
        const sheet = new Image();
        sheet.src = lookAtlas;
        void sheet.decode().then(() => { if (alive) setLookReady(true); }, () => {});
        return () => { alive = false; };
    }, []);
    const direction = gaze && lookReady ? miniLookDirection(gaze) : undefined;
    const ref = (name: string) => `url(#${id}-${name})`;
    return (
        <span className="mini-art" aria-hidden="true">
            <span className="mini-shadow" />
            <span className="mini-cell" data-look={direction}>
                <span className="mini-sprite" key={reaction?.serial ?? "base"} style={reaction ? {
                    backgroundImage: "url(" + (reaction.kind === "puzzled" ? puzzled : shy) + "?play=" + reaction.serial + ")"
                } : undefined}/>
                <svg className="mini-yawn" viewBox="0 0 144 192">
                    <defs>
                        <clipPath id={id + '-palm'}>
                            <path d="M44.7 91.5 46.5 89.5 50.2 91.7 51.4 88.5 55.8 89.2 58.2 93.4 58.7 98.3 61.1 97 60.6 100.2 56.9 104.7 51.1 105.9 47.6 101.2 45.7 98Z" />
                        </clipPath>
                    </defs>
                    <g className="mini-yawn-mouth">
                        <path d="M65.5 91.8Q65.5 88.9 71.6 88.9Q78 88.9 78 92.3Q78 98 71.7 98Q65.5 98 65.5 91.8Z"
                            fill="#713747" stroke="#673650" strokeWidth=".85" />
                        <path d="M67.9 95.6Q71.6 92.2 75.5 95.6Q72.8 98.1 67.9 95.6Z" fill="#eb8c96" />
                    </g>
                    <g className="mini-yawn-hand">
                        <path d="M52.4 111.2Q51.4 107.6 54.9 104.7L65.1 94.7Q67.6 92.7 70 95.2L69.5 98.1 60.1 110.7Q56 114.8 52.4 111.2Z"
                            fill="#ffd7c1" stroke="#754257" strokeWidth="1.15" strokeLinejoin="round" />
                        <path d="M54.4 109.9Q56.8 111 59.4 107.5L67.9 96.6" fill="none" stroke="#e9a29d" strokeWidth=".8" />
                        <g transform="translate(19 -4) rotate(87 52 99)" clipPath={ref('palm')}>
                            <image href={atlas} x="-576" y="-192" width="864" height="1728" />
                        </g>
                    </g>
                </svg>
                <svg className="mini-sleep-z" viewBox="0 0 144 192">
                    <g><path d="M104 108h6l-6 7h6" /></g>
                    <g><path d="M111 90h8l-8 9h8" /></g>
                    <g><path d="M121 71h10l-10 11h10" /></g>
                </svg>
            </span>
        </span>
    );
}
