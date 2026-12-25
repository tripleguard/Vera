const test=require('node:test');
const assert=require('node:assert/strict');

function virtual(rolls){
    let now=0,id=0,n=0;
    const queue=new Map();
    const clock={
        now:()=>now, random:()=>rolls[n++%rolls.length],
        schedule:(fn,delay)=>{assert.ok(delay>=1);const key=++id;queue.set(key,{at:now+delay,fn});assert.ok(queue.size<=1,'one bounded idle timer');return key;},
        cancel:key=>queue.delete(key),
    };
    return {get now(){return now},clock,queue,
        advance(to){while(queue.size){
            const [key,next]=[...queue].sort((a,b)=>a[1].at-b[1].at)[0];
            if(next.at>to)break;queue.delete(key);now=next.at;next.fn();
        }now=to;}
    };
}

const originalDurations={
    legs:[420,240,260,240,380,240,280,240,450],
    wave:[220,180,180,180,260,180,170,380],
};
test('one hour of idle uses only the exact original legs and wave plus local blink/breath',async()=>{
    const {beginSeatIdle}=await import('../src/components/seatIdle.ts');
    const v=virtual([.33,.75,.22,.0,.95,.6,.35,.9,.13,.43,.98,.71,.18,.1]);
    const timeline=[];
    const cancel=beginSeatIdle(value=>timeline.push({...value,at:v.now}),v.clock);
    v.advance(60*60*1000);
    const started=[],ended=[],blinks=[];
    let prev=timeline[0];
    for(const entry of timeline.slice(1)){
        assert.ok(['still','legs','wave'].includes(entry.gesture));
        assert.ok([0,1,20,21].includes(entry.frame)||(entry.frame>=32&&entry.frame<=48));
        if(entry.gesture!=='still'&&prev.gesture==='still')started.push(entry);
        if(entry.gesture==='still'&&prev.gesture!=='still')ended.push(entry);
        if(entry.frame===1||entry.frame===21)blinks.push(entry);
        if(prev.frame===1||prev.frame===21){
            assert.equal(entry.at-prev.at,160,'closed eyes last 160 ms');
            assert.equal(entry.frame,prev.frame-1,'opening eyes cannot move the body');
        }
        prev=entry;
    }
    assert.deepEqual([...new Set(started.map(e=>e.gesture))].sort(),['legs','wave']);
    assert.equal(new Set(timeline.map(e=>e.frame)).size,21);
    assert.ok(blinks.length>400);
    for(let i=1;i<started.length;i++){
        assert.ok(started[i].at-ended[i-1].at>=20000,'at least 20 seconds quiet between actions');
        assert.ok(started[i].at-ended[i-1].at<41000,'bounded quiet delay');
        assert.ok(started[i-1].gesture!=='wave'||started[i].gesture!=='wave','no repeated wave');
    }
    for(let i=1;i<blinks.length;i++){
        const delta=blinks[i].at-blinks[i-1].at;
        assert.ok(delta>=3160 && delta<10500,'independent blink, bounded by one gesture');
    }
    for(let i=0;i<timeline.length;i++){
        const start=timeline[i];
        if(!(start.gesture in originalDurations)||i&&timeline[i-1].gesture===start.gesture)continue;
        const expected=originalDurations[start.gesture],base=start.gesture==='legs'?32:41;
        if(i+expected.length>=timeline.length)break;
        for(let j=0;j<expected.length;j++){
            assert.equal(timeline[i+j].frame,base+j);
            assert.equal(timeline[i+j+1].at-timeline[i+j].at,expected[j]);
        }
    }
    cancel();assert.equal(v.queue.size,0);
    const count=timeline.length;v.advance(v.now+1e6);assert.equal(count,timeline.length);
});
