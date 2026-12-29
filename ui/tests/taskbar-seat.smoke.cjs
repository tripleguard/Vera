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
// Keep real time for the visual component and Win32. Fast deterministic schedule
// coverage lives in seat-idle.test.cjs and does not mock the real native clock.
window.seatTrace=[];
window.seatRaster={};
window.seedSeatRandom=()=>{let seed=31337;Math.random=()=>((seed=(Math.imul(seed,1664525)+1013904223)>>>0)/4294967296);window.seatTrace=[];window.seatRaster={};};
const watch=()=>{const el=document.querySelector('.mini-seated-art');
    if(el?.dataset.ready==='true'){
        const current={kind:el.dataset.gesture,frame:Number(el.dataset.frame),at:performance.now()};
        const last=window.seatTrace.at(-1);
        if(!last||last.kind!==current.kind||last.frame!==current.frame)window.seatTrace.push(current);
        if([0,1,20,21].includes(current.frame)&&!window.seatRaster[current.frame]){
            const canvas=el.querySelector('canvas');
            if(canvas)window.seatRaster[current.frame]=canvas.getContext('2d').getImageData(0,0,144,192).data;
        }
    }};
new MutationObserver(watch).observe(document,{subtree:true,childList:true,attributes:true,attributeFilter:['data-gesture','data-frame','data-ready']});

`;
const probe=(pid,drag=0)=>JSON.parse(execFileSync('powershell.exe',['-NoProfile','-ExecutionPolicy','Bypass','-File',path.join(__dirname,'win32-taskbar-seat.ps1'),String(pid),String(drag)],{encoding:'utf8',windowsHide:true,timeout:10000}));
const selector='[role=switch][aria-label="На панели задач"]';
test('taskbar setting -> physical seat, gestures, click-through and return home', {timeout:170000},()=>renderer(fixture,async(chat,app,widget)=>{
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
    await click(selector);
    const im='document.querySelector(".mini-seated-art")';
    await wait(im+'?.dataset.ready==="true"','real seated WebP visible above Windows taskbar');
    const auto='[role=switch][aria-label="Самостоятельные занятия мини-Веры"]';
    const savedAutonomy=async enabled=>{
        const state=JSON.parse(await fs.readFile(path.join(app.directory,'profile','widget-preferences.json'),'utf8'));
        const control=await c('document.querySelector('+JSON.stringify(auto)+')?.getAttribute("aria-checked")==='+JSON.stringify(String(enabled))+' && !document.querySelector('+JSON.stringify(auto)+')?.disabled');
        return state.widgetAutonomy===enabled&&control;
    };
    await click(auto);await wait(im+'?.dataset.ready==="false"','quiet isolated widget');
    await until(()=>savedAutonomy(false),'Autonomy off saved and toggle enabled for another change');
    await w('window.seedSeatRandom()');
    await click(auto);await until(()=>savedAutonomy(true),'Autonomy on persisted in isolated profile');
    await wait(im+'?.dataset.ready==="true"','deterministic isolated motion');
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
    await wait(im+'?.dataset.blinking==="true"','approved eyes close naturally');
    if(process.env.VERA_SEAT_QA_DIR){
        const shot=await widget.command('Page.captureScreenshot',{format:'png'});
        await fs.writeFile(path.join(process.env.VERA_SEAT_QA_DIR,'widget-blink.png'),Buffer.from(shot.data,'base64'));
    }
    await wait(im+'?.dataset.blinking==="false"','eyes reopen');
    await wait(im+'?.dataset.breathing==="true"','rest uses a real one-pixel upper-body pose');
    assert.equal(await w('getComputedStyle(document.querySelector(".seated-tile")).transform'),'none');
    // Real time: both original gestures, with independent eye closures.
    const trace=await until(()=>w(`(()=>{
        const t=window.seatTrace, kinds=t.map(v=>v.kind);
        return new Set(t.map(v=>v.frame)).size>=6 &&
            kinds.includes("legs") && kinds.includes("wave") && Array.from({length:17},(_,j)=>j+32).every(f=>t.some(v=>v.frame===f)) && t.filter(v=>v.frame===1||v.frame===21).length>=2 && kinds.at(-1)==="still" ? t : null;
    })()`),'all original leg/wave frames and independent blinks',90000);
    console.log("Distinct seated drawings",new Set(trace.map(v=>v.frame)).size);
    const pixels=await until(()=>w(`(()=>{
        const frames=window.seatRaster;
        if(![0,1,20,21].every(f=>frames[f]))return null;
        return [[0,1,0],[20,21,-1]].map(([a,b,dy])=>{
            let changed=0,outside=0,alpha=0;
            for(let y=0;y<192;y++)for(let x=0;x<144;x++){
                const index=(y*144+x)*4;
                if(frames[a][index+3]!==frames[b][index+3])alpha++;
                if([0,1,2,3].some(c=>frames[a][index+c]!==frames[b][index+c])){
                    changed++;
                    if(y<73+dy||y>90+dy||!((x>=51&&x<=70)||(x>=74&&x<=95)))outside++;
                }
            }
            return{changed,outside,alpha};
        });
    })()`),'both normal and raised local eyelid frames',30000);
    for(const result of pixels){assert.ok(result.changed>0);assert.equal(result.outside,0);assert.equal(result.alpha,0);}
    assert.ok(trace.every(v=>['still','legs','wave'].includes(v.kind)&&([0,1,20,21].includes(v.frame)||(v.frame>=32&&v.frame<=48))), 'no unapproved idle gesture or pose');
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
    await wait(im+'?.dataset.gesture==="still" && '+im+'?.dataset.ready==="false" && '+im+'?.dataset.breathing==="false"','reduced motion is static');
    await widget.command('Emulation.setEmulatedMedia',{features:[]});
    await wait(im+'?.dataset.ready==="true"','idle gestures resume');
    await click('[role=switch][aria-label="Самостоятельные занятия мини-Веры"]');await wait(im+'?.dataset.ready==="false" && '+im+'?.dataset.gesture==="still"','autonomy off stays still');
    await click(selector);
    await wait('document.querySelector(".vera-widget").dataset.perch==="floating" && !'+im,'floating sprite returns');
    const after=probe(app.child.pid);assert.deepEqual([after.x,after.y,after.transparent],[before.x,before.y,before.transparent]);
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