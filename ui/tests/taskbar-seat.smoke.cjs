const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const path = require('node:path');
const {execFileSync} = require('node:child_process');
const {renderer,until,createSmokeDirectory} = require('./webview2.cjs');
// Advance only the perch's long rests and one-shot gestures; IPC and React use real time.
const fixture = `
let nativeDesktop;
Object.defineProperty(window,'veraDesktop',{configurable:true,get(){return nativeDesktop;},set(v){
    nativeDesktop=v; if(!v)return; const on=v.on.bind(v), invoke=v.invoke.bind(v); v.invoke=(name,...args)=>name==="widget-music-playing" && typeof window.seatMusic==="boolean"?Promise.resolve(window.seatMusic):invoke(name,...args);
    v.on=(e,cb)=>{if(e==='widget-state')window.testPose=pose=>cb(undefined,{pose,ready:true,deadline:null,micActive:false}); return on(e,cb)};
}});
agent.profile.language = () => localStorage.getItem('seat.locale') || 'ru';
agent.profile.set_language = ({language}) => {localStorage.setItem('seat.locale',language);return language;};
window.seatClockOn=false;
const originalSet=window.setTimeout.bind(window),originalClear=window.clearTimeout.bind(window),originalRandom=Math.random;
const queue=new Map(), blinks=new Map();let seq=-1000,randomIndex=0;
window.setTimeout=(cb,ms,...a)=>{if(window.seatClockOn && ((ms>=3000&&ms<=7000)||ms===145)){blinks.set(--seq,{cb:()=>cb(...a),ms});return seq;} if(!window.seatClockOn || !((ms>=20000&&ms<=40000)||ms===1750||ms===2750))return originalSet(cb,ms,...a);
  queue.set(--seq,{cb:()=>cb(...a),ms}); return seq;};
window.clearTimeout=id=>{if(!blinks.delete(id)&&!queue.delete(id))originalClear(id)};
window.seatTimes=()=>[...queue.values()].map(q=>q.ms);
window.advanceBlink=()=>{const item=[...blinks].find(([,e])=>e.ms===145||e.ms>=3000);if(!item)throw Error('missing blink timeout');blinks.delete(item[0]);item[1].cb();return item[1].ms;};
window.rollOnce=null;
window.advanceSeat=()=>{const item=[...queue][0]; if(!item) throw Error('missing scheduled gesture'); queue.delete(item[0]);item[1].cb();return item[1].ms;};
Math.random=()=>window.rollOnce!==null?(()=>{const n=window.rollOnce;window.rollOnce=null;return n;})():window.seatClockOn?[0.1,0.12,0.91,0.72,0.4,0.11][randomIndex++%6]:originalRandom();
`;
const probe=(pid,drag=0)=>JSON.parse(execFileSync('powershell.exe',['-NoProfile','-ExecutionPolicy','Bypass','-File',path.join(__dirname,'win32-taskbar-seat.ps1'),String(pid),String(drag)],{encoding:'utf8',windowsHide:true,timeout:10000}));
const selector='[role=switch][aria-label="На панели задач"]';
test('taskbar setting -> physical seat, gestures, click-through and return home', {timeout:110000},()=>renderer(fixture,async(chat,app,widget)=>{
    const c=chat.evaluate,w=widget.evaluate;
    const wait=(what,msg)=>until(()=>w(what),msg);
    const click=sel=>c('document.querySelector('+JSON.stringify(sel)+').click()');
    await until(()=>c('!!document.querySelector(\'button[title="Настройки"]\')'),'chat ready');
    await click('button[title="Настройки"]');
    await until(()=>c('!!document.querySelector(\'.settings-nav-item[data-section="general"]\')'),'settings');
    await click('.settings-nav-item[data-section="general"]');
    await until(()=>c('!!document.querySelector('+JSON.stringify(selector)+')'),'RU toggle');
    assert.equal(await c('document.querySelector('+JSON.stringify(selector)+').getAttribute("aria-checked")'),'false');
    const before=probe(app.child.pid);
    await w('window.seatClockOn=true');
    await click(selector);
    const im='document.querySelector(".mini-seated-art")';
    await wait(im+'?.complete && '+im+'?.naturalWidth===144','real seated WebP visible above Windows taskbar');
    const first=await until(()=>w('window.seatTimes().find(x=>x>=20000)'), 'rest scheduled');
    const pos=probe(app.child.pid);
    const geom=await w('(()=>{let r='+im+'.getBoundingClientRect();return {width:r.width,top:r.top,scale:devicePixelRatio}})()');
    assert.notEqual(pos.top,null,'actual Shell_TrayWnd intersects the isolated widget');
    assert.ok(Math.abs(pos.y+(geom.top+geom.width*138/144)*geom.scale-pos.top)<=1,'physical art seam matches real top edge');
    assert.ok(pos.transparent); assert.notEqual(pos.hit,null); assert.notEqual(pos.hit,app.child.pid,'real cursor hit-test goes through Vera onto the taskbar');
    console.log('Seat measurement:',{widgetTop:pos.y,taskbarTop:pos.top,artWidth:geom.width,scale:geom.scale});
    assert.equal((JSON.parse(await fs.readFile(path.join(app.directory,'profile','widget-preferences.json'),'utf8'))).widgetSeated,true);
    if(process.env.VERA_SEAT_QA_DIR) {
        const d=process.env.VERA_SEAT_QA_DIR; await fs.mkdir(d,{recursive:true});
        for (const [view,name] of [[widget,'widget-seated'],[chat,'settings-seated-ru']]) {
            const shot=await view.command('Page.captureScreenshot',{format:'png'});await fs.writeFile(path.join(d,name+'.png'),Buffer.from(shot.data,'base64'));
        }
    }
    assert.equal(pos.headHit,app.child.pid,'head belongs to the isolated drag handle');
    assert.equal(pos.gripBelowEdge,false,'grip ends above the Windows taskbar');
    const lids='document.querySelector(".seated-lids")';
    await wait(lids+'?.complete && '+lids+'?.naturalWidth===48','real approved eye frame loaded');
    const between=await w('window.advanceBlink()');assert.ok(between>=3000 && between<=7000);
    await wait(lids+'?.dataset.closed==="true"','eyes close');
    if(process.env.VERA_SEAT_QA_DIR){
        const shot=await widget.command('Page.captureScreenshot',{format:'png'});
        await fs.writeFile(path.join(process.env.VERA_SEAT_QA_DIR,'widget-blink.png'),Buffer.from(shot.data,'base64'));
    }
    assert.equal(await w('window.advanceBlink()'),145);
    await wait(lids+'?.dataset.closed==="false"','eyes reopen');
    assert.equal(await w('getComputedStyle(document.querySelector(".seated-breath")).animationName'),'vera-seated-breathe');
    const kinds=[],rests=[];
    for(let i=0;i<4;i++){
        rests.push(await w('window.rollOnce='+((i%2)?0.91:0.11)+';window.advanceSeat()'));
        kinds.push(await until(()=>w('(()=>{const k='+im+'?.dataset.gesture;return k&&k!=="still"&&k})()'),'finite gesture'));
        assert.equal(await w('window.advanceSeat()'),kinds[i]==='wave'?1750:2750);
        await wait(im+'?.dataset.gesture==="still"', 'rest resumes');
    }
    assert.ok(kinds.includes('legs')&&kinds.includes('wave'));assert.ok(rests.every(x=>x>=20000&&x<=40000));assert.ok(new Set(rests).size>1);assert.equal(rests[0],first);
    await w('window.testPose("searching")');await wait('!'+im+' && document.querySelector(".vera-widget").dataset.pose==="searching"','magnifier takes priority');
    await w('window.testPose("idle")');await wait(im+'?.dataset.gesture==="still"','work returns to seated');
    await w('window.testPose("listening")');await wait('!'+im+' && document.querySelector(".vera-widget").dataset.pose==="listening"','listening takes priority');
    await w('window.testPose("idle");window.seatMusic=true');await wait('!'+im+' && document.querySelector(".vera-widget").dataset.motion==="music"','music takes priority');
    await w('window.seatMusic=false');await wait(im+'?.dataset.gesture==="still"','silence returns to seated');
    // Only the isolated test app is made fullscreen, never another program.
    await c('window.veraDesktop.invoke("toggle-chat-fullscreen")');
    try { await wait('document.querySelector(".vera-widget").dataset.perch==="hidden"','hide over a real fullscreen window'); }
    finally { await c('window.veraDesktop.invoke("toggle-chat-fullscreen")'); }
    await wait(im+'?.dataset.gesture==="still"','returns to the taskbar after fullscreen');
    await widget.command('Emulation.setEmulatedMedia',{features:[{name:'prefers-reduced-motion',value:'reduce'}]});
    await wait(im+'?.dataset.gesture==="still" && window.seatTimes().length===0','reduced motion is static');
    await widget.command('Emulation.setEmulatedMedia',{features:[]});
    await wait('window.seatTimes().length===1','idle gestures resume');
    await click('[role=switch][aria-label="Самостоятельные занятия мини-Веры"]');await wait('window.seatTimes().length===0 && '+im+'?.dataset.gesture==="still"','autonomy off stays still');
    await click(selector);
    await wait('document.querySelector(".vera-widget").dataset.perch==="floating" && !'+im,'floating sprite returns');
    const after=probe(app.child.pid);assert.deepEqual([after.x,after.y,after.transparent],[before.x,before.y,before.transparent]);
    console.log('Gesture schedule:', {rests,kinds});
}));

test('restart with seated preference on; English controls restore saved floating origin', {timeout:50000},()=>renderer(
    fixture+"localStorage.setItem('seat.locale','en');",async(chat,app,widget)=>{
    const c=chat.evaluate,w=widget.evaluate;
    await until(()=>w('document.querySelector(".vera-widget")?.dataset.perch==="seated"'), 'seated at startup');
    const onbar=probe(app.child.pid);assert.equal(onbar.x,Math.round(16*onbar.dpi/96),'legacy preferences start on the left independently of floating origin');
    await until(()=>c('!!document.querySelector(\'button[title="Settings"]\')'),'English startup');
    await c('document.querySelector(\'button[title="Settings"]\').click()');
    await until(()=>c('!!document.querySelector(\'.settings-nav-item[data-section="general"]\')'),'English overview');
    await c('document.querySelector(\'.settings-nav-item[data-section="general"]\').click()');
    const select='document.querySelector(\'[role=switch][aria-label="Sit on the taskbar"]\')';
    await until(()=>c(select+'?.getAttribute("aria-checked")==="true"'),'restored setting is on in English');
    if(process.env.VERA_SEAT_QA_DIR) {
        const shot=await chat.command('Page.captureScreenshot',{format:'png'});
        await fs.writeFile(path.join(process.env.VERA_SEAT_QA_DIR,'settings-seated-en.png'),Buffer.from(shot.data,'base64'));
    }
    await c(select+'.click()');
    await until(()=>w('document.querySelector(".vera-widget")?.dataset.perch==="floating"'),'restored floating after restart');
    const next=probe(app.child.pid);assert.deepEqual([next.x,next.y,next.transparent],[195,160,false]);
}, {seed:async dir=>{
    await fs.mkdir(path.join(dir,'profile'),{recursive:true});
    await fs.writeFile(path.join(dir,'profile','widget-preferences.json'),JSON.stringify({
        widgetVisible:true,widgetAutonomy:true,widgetSeated:true, widgetFloatingHome:[195,160]}));
}}));

test('drag real native grip, relaunch isolated profile, preserve seat and independent floating home', {timeout:80000},async()=>{
    const directory=await createSmokeDirectory('seat-restart-');
    const profile=path.join(directory,'profile','widget-preferences.json');
    await fs.mkdir(path.dirname(profile),{recursive:true});
    await fs.writeFile(profile,JSON.stringify({widgetVisible:true,widgetAutonomy:true,widgetSeated:true, widgetFloatingHome:[195,160]}));
    let after;
    async function ready(widget){await until(()=>widget.evaluate('document.querySelector(".vera-widget")?.dataset.perch==="seated"'),'real seated window');}
    await renderer(fixture,async(_chat,app,widget)=>{
        await ready(widget);
        const before=probe(app.child.pid);
        after=probe(app.child.pid,230);
        assert.ok(Math.abs(after.x-before.x-230)<=1,JSON.stringify({before,after}));
        const prefs=JSON.parse(await fs.readFile(profile,'utf8'));
        assert.ok(prefs.widgetSeatAnchor.fraction>0 && prefs.widgetSeatAnchor.display>0);
        assert.deepEqual(prefs.widgetFloatingHome,[195,160]);
        assert.notEqual(after.hit,app.child.pid,'feet did not consume a taskbar click');
    },{directory});
    await renderer(fixture,async(_chat,app,widget)=>{
        await ready(widget);
        const restarted=probe(app.child.pid);
        assert.deepEqual([restarted.x,restarted.y],[after.x,after.y]);
    },{directory});
});