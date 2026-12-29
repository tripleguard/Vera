import { useLayoutEffect, useState, type RefObject } from 'react';

// CSS owns the slide. Settle once after the actual transition, including reversals.
export function usePanelMotion(ref: RefObject<HTMLElement>, open: boolean) {
    const [phase, setPhase] = useState<'opened' | 'moving' | 'closed'>('closed');
    useLayoutEffect(() => {
        const node = ref.current;
        if (!node) return;
        node.inert = !open;
        const slide = node.getAnimations().find(animation =>
            animation instanceof CSSTransition && animation.transitionProperty === 'margin-right');
        if (!slide) {
            setPhase(open ? 'opened' : 'closed');
            return;
        }
        let current = true;
        setPhase('moving');
        const settle = () => { if (current) setPhase(open ? 'opened' : 'closed'); };
        void slide.finished.then(settle, settle);
        return () => { current = false; };
    }, [ref, open]);
    return { paint: open || phase !== 'closed', nativeReady: open && phase === 'opened' };
}
