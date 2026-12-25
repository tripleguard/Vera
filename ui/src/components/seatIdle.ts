// These are individual approved drawing cells, not a forever-looping ten-second
// animation. One sleeping timer schedules breathing, blinking, and the original gestures.
export type SeatGesture = 'still' | 'legs' | 'wave';
export type SeatVisual = { gesture: SeatGesture; frame: number };
export const seatStill: SeatVisual = { gesture: 'still', frame: 0 };
type Beat = readonly [frame:number, duration:number];
type Action = Exclude<SeatGesture, 'still'>;
// These are the exact original approved WebP frame durations, not rewritten
// leg/wave poses or a speed-altered imitation.
const original=(first:number,ms:readonly number[]):Beat[]=>ms.map((duration,i)=>[first+i,duration]);
const actions: Record<Action, readonly Beat[]> = {
    legs: original(32,[420,240,260,240,380,240,280,240,450]),
    wave: original(41,[220,180,180,180,260,180,170,380]),
};
type Clock = {
    now:()=>number;
    random:()=>number;
    schedule:(fn:()=>void,delay:number)=>number;
    cancel:(timer:number)=>void;
};
const browserClock:Clock = {
    now:()=>performance.now(),
    random:()=>Math.random(),
    schedule:(fn,delay)=>window.setTimeout(fn,delay),
    cancel:timer=>window.clearTimeout(timer),
};

export function beginSeatIdle(show:(value:SeatVisual)=>void, clock:Clock=browserClock):()=>void {
    const delay = (min:number,max:number)=>min+Math.floor(clock.random()*(max-min+1));
    let active=true, timer:number;
    let largeAt=clock.now()+delay(20000,40000);
    let blinkAt=clock.now()+delay(3000,7000);
    let blinkEnd=0, restUntil=0;
    let breathAt=clock.now()+1650, raised=false;
    let playing:{kind:Action; index:number; end:number}|null=null;
    let lastWave=false;
    function later(at:number) {
        timer=clock.schedule(tick,Math.max(1,Math.ceil(at-clock.now())));
    }
    function restPose(closed=false) {
        return {gesture:'still' as const,frame:(raised?20:0)+(closed?1:0)};
    }
    function tick() {
        if (!active) return;
        const now=clock.now();
        if (playing) {
            if (now<playing.end) { later(playing.end); return; }
            const next=actions[playing.kind][++playing.index];
            if (next) {
                playing.end=now+next[1];
                show({gesture:playing.kind,frame:next[0]});
                later(playing.end);return;
            }
            largeAt=now+delay(20000,40000);
            playing=null;
            raised=false;breathAt=now+1650;
            // Commit the open neutral frame before a deferred blink so that
            // React batching cannot make the end of a gesture also blink.
            blinkAt=Math.max(blinkAt,now+240);
            show(seatStill);
        }
        if (blinkEnd) {
            if (now<blinkEnd) {later(blinkEnd);return;}
            blinkEnd=0;
            blinkAt=now+delay(3000,7000);
            // Opening the eyes must not move any other pixel. Give the open
            // pose a short stable interval if breathing was due during the blink.
            breathAt=Math.max(breathAt,now+240);
            restUntil=Math.max(restUntil,now+240);
            show(restPose());
        }
        // Independent blink deadline is never reset by or allowed to cut through
        // a gesture. A due blink can wait for the next frontal resting pose.
        if (now>=blinkAt) {
            blinkEnd=now+160;
            show(restPose(true));
            later(blinkEnd);return;
        }
        const gestureAt=Math.max(restUntil,largeAt);
        if (now>=gestureAt) {
            if (raised) {
                raised=false;breathAt=now+1650;restUntil=now+160;
                show(seatStill);later(restUntil);return;
            }
            // Original cadence: a wave is uncommon and never immediately repeated.
            const kind:Action=!lastWave&&clock.random()<.28?'wave':'legs';
            lastWave=kind==='wave';
            const beat=actions[kind][0];
            playing={kind,index:0,end:now+beat[1]};
            show({gesture:kind,frame:beat[0]});later(playing.end);return;
        }
        if (now>=breathAt) {
            raised=!raised;breathAt=now+(raised?1750:2050);
            show(restPose());
        }
        later(Math.min(gestureAt,blinkAt,breathAt));
    }
    show(seatStill);
    later(Math.min(largeAt,blinkAt,breathAt));
    return ()=>{active=false;clock.cancel(timer);};
}
