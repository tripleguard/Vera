const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const path = require('node:path');
const {execFileSync,spawn} = require('node:child_process');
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
const probe=(pid,drag=0,action="probe")=>JSON.parse(execFileSync('powershell.exe',['-NoProfile','-ExecutionPolicy','Bypass','-File',path.join(__dirname,'win32-taskbar-seat.ps1'),String(pid),String(drag),action],{encoding:'utf8',windowsHide:true,timeout:10000}));
async function withBackdrop(pid,action){
    const backdrop=spawn('powershell.exe',['-NoProfile','-ExecutionPolicy','Bypass','-File',path.join(__dirname,'win32-taskbar-seat.ps1'),String(pid),'0','backdrop'],{windowsHide:true,stdio:['ignore','pipe','pipe']});
    let state='',failure;
    backdrop.on('error',error=>{failure=error;});
    backdrop.stdout.on('data',data=>{state+=data.toString();});
    try{
        await until(()=>{if(failure)throw failure;if(backdrop.exitCode!==null)throw new Error('Test backdrop closed');return state.includes('ready');},'ordinary test window ready');
        return await action(backdrop.pid);
    }finally{if(backdrop.exitCode===null)backdrop.kill();}
}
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
    for(const result of pixels){assert.ok(result.changed>0);assert.equal(result.outside,0,JSON.stringify(pixels));assert.equal(result.alpha,0,JSON.stringify(pixels));}
    assert.ok(trace.every(v=>['still','legs','wave'].includes(v.kind)&&([0,1,20,21].includes(v.frame)||(v.frame>=32&&v.frame<=48))), 'no unapproved idle gesture or pose');
    await w('window.testPose("searching")');await wait('!'+im+' && document.querySelector(".vera-widget").dataset.pose==="searching"','magnifier takes priority');
    await w('window.testPose("idle")');await wait(im+'?.dataset.gesture==="still"','work returns to seated');
    await w('window.testPose("listening")');await wait('!'+im+' && document.querySelector(".vera-widget").dataset.pose==="listening"','listening takes priority');
    await w('window.testPose("idle");window.seatMusic=true');
    await wait(im+'?.dataset.gesture==="music"','music plays without leaving the seat');
    await w('window.seatMusic=false');await wait(im+'?.dataset.gesture==="still"','silence returns to seated');
    await widget.command('Emulation.setEmulatedMedia',{features:[{name:'prefers-reduced-motion',value:'reduce'}]});
    await wait(im+'?.dataset.gesture==="still" && '+im+'?.dataset.ready==="false" && '+im+'?.dataset.breathing==="false"','reduced motion is static');
    await widget.command('Emulation.setEmulatedMedia',{features:[]});
    await wait(im+'?.dataset.ready==="true"','idle gestures resume');
    await click('[role=switch][aria-label="Самостоятельные занятия мини-Веры"]');await wait(im+'?.dataset.ready==="false" && '+im+'?.dataset.gesture==="still"','autonomy off stays still');
    await click(selector);
    await wait('document.querySelector(".vera-widget").dataset.perch==="floating" && !'+im,'floating sprite returns');
    const after=probe(app.child.pid);assert.deepEqual([after.x,after.y,after.transparent],[before.x,before.y,before.transparent]);
}));

// Native music-player classification is covered by media_music::tests. Inject only the
// resulting boolean here: no player, audio capture or real song is needed for an art test.
test('seated music keeps one canvas, identical seat and feet through playback, pause and reduced motion', {timeout:50000},()=>renderer(fixture,async(_chat,app,widget)=>{
    const w=widget.evaluate;
    const art='document.querySelector(".mini-seated-art")';
    const wait=(expression,msg)=>until(()=>w(expression),msg);
    await wait(art+'?.dataset.ready==="true" && '+art+'?.dataset.frame==="0"','neutral renderer ready');
    probe(app.child.pid,0,'focus'); // avoid accidental occlusion, but focus is not an art invariant
    const before=probe(app.child.pid);
    await w(`(()=>{
        const el=document.querySelector('.mini-seated-art'), cv=el.querySelector('canvas'), ctx=cv.getContext('2d');
        const base=ctx.getImageData(0,0,144,192).data;
        const box=()=>{const r=cv.getBoundingClientRect();return [r.x,r.y,r.width,r.height];};
        const origin=box();
        const q=window.musicQA={frames:[],phases:[],footDifferences:0,sizeChanges:0,upperChanged:false,canvasLost:false};
        new MutationObserver(()=>{
            if(document.querySelector('.mini-seated-art canvas')!==cv){q.canvasLost=true;return;}
            if(el.dataset.gesture!=='music')return;
            q.phases.push(el.dataset.musicPhase);q.frames.push(+el.dataset.frame);
            if(box().some((v,i)=>v!==origin[i]))q.sizeChanges++;
            const data=ctx.getImageData(0,0,144,192).data;
            for(let i=138*144*4;i<data.length;i++) if(data[i]!==base[i]){q.footDifferences++;break;}
            if(!q.upperChanged && el.dataset.musicPhase==='listening')q.upperChanged=data.subarray(0,138*144*4).some((v,i)=>v!==base[i]);
        }).observe(document.querySelector('.vera-widget'),{attributes:true,childList:true,subtree:true,attributeFilter:['data-gesture','data-frame','data-music-phase']});
        window.seatMusic=true;
    })()`);
    await wait('window.musicQA.frames.includes(32)','all music drawings rendered').catch(async error=>{
        console.log('Music probe:',await w('({q:window.musicQA,hidden:document.hidden,music:window.seatMusic,perch:document.querySelector(".vera-widget").dataset.perch,art:document.querySelector(".mini-seated-art")?.dataset.gesture,motion:document.querySelector(".vera-widget").dataset.motion})'),probe(app.child.pid));
        throw error;
    });
    const listening=probe(app.child.pid);
    assert.deepEqual([listening.x,listening.y,listening.width,listening.height,listening.top],[before.x,before.y,before.width,before.height,before.top]);
    await w('window.seatMusic=false');
    await wait('window.musicQA.phases.includes("take-off") && '+art+'?.dataset.gesture==="still"','pause removes headphones without standing');
    const result=await w('window.musicQA');
    assert.ok(result.phases.includes('put-on')&&result.phases.includes('listening'));
    assert.equal(new Set(result.frames).size,33);
    assert.equal(result.footDifferences,0,'pixel-exact neutral feet below the rail');
    assert.equal(result.sizeChanges,0); assert.equal(result.canvasLost,false); assert.equal(result.upperChanged,true);
    await w('window.seatMusic=true');
    await wait(art+'?.dataset.musicPhase==="listening"','playback resumes seated');
    await widget.command('Emulation.setEmulatedMedia',{features:[{name:'prefers-reduced-motion',value:'reduce'}]});
    await wait(art+'?.dataset.gesture==="still" && !'+art+'?.dataset.musicPhase && '+art+'?.dataset.frame==="0"','reduced motion stops the music animation in place');
    await w('window.seatMusic=false');
}, {seed:async dir=>{
    await fs.mkdir(path.join(dir,'profile'),{recursive:true});
    await fs.writeFile(path.join(dir,'profile','widget-preferences.json'),JSON.stringify({widgetVisible:true,widgetAutonomy:true,widgetSeated:true}));
}}));

// Test real window state (not CSS fullscreen) without waiting for idle one-shot art.
test('hide over a real foreground fullscreen window, not maximized; restore the native grip twice', {timeout:65000},()=>renderer(fixture,async(chat,app,widget)=>{
    const c=chat.evaluate,w=widget.evaluate,pid=app.child.pid;
    const widgetState=()=>w('document.querySelector(".vera-widget")?.dataset.perch');
    await until(async()=>await widgetState()==='seated','initial perch');
    const setFocus=async()=>until(()=>probe(pid,0,'focus').foregroundIsChat,'test chat must be the actual foreground HWND (not another app)');
    await setFocus();
    probe(pid,0,'maximize');
    await until(()=>probe(pid).chatMaximized,'maximize just the test chat in the work area');
    await setFocus();
    await new Promise(resolve=>setTimeout(resolve,1700)); // one native perch poll in this state
    assert.equal(await widgetState(),'seated','maximized ordinary window leaves the taskbar usable');
    assert.equal(probe(pid).gripVisible,true);
    probe(pid,0,'restore');
    await until(()=>!probe(pid).chatMaximized,'unmaximize before fullscreen');
    for(let i=0;i<2;i++){
        await setFocus();
        await c('window.veraDesktop.invoke("toggle-chat-fullscreen")');
        try {
            await until(()=>{
                const p=probe(pid,0,'focus');
                return p.foregroundIsChat && p.chatRect.every((v,n)=>v===p.monitor[n]);
            },'foreground test chat actually covers the selected monitor');
            await until(async()=>await widgetState()==='hidden','hide over a real fullscreen window');
            assert.equal(probe(pid).gripVisible,false,'hidden grip cannot intercept a fullscreen app');
        } finally {await c('window.veraDesktop.invoke("toggle-chat-fullscreen")');}
        await until(async()=>await widgetState()==='seated','restore after fullscreen');
        assert.equal(probe(pid).gripVisible,true);
    }
}, {seed:async dir=>{
    await fs.mkdir(path.join(dir,'profile'),{recursive:true});
    await fs.writeFile(path.join(dir,'profile','widget-preferences.json'),JSON.stringify({widgetVisible:true,widgetAutonomy:true,widgetSeated:true}));
}}));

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
        const pid=app.child.pid;
        await withBackdrop(pid,async()=>{
        probe(pid,0,'focus');
        await until(()=>{const s=probe(pid);return s.gripVisible&&s.headHit===pid;},'seated grip is the actual Win32 hit target');
        // Test actual Win32 capture/release on the native hit region, not DOM .click().
        assert.equal(probe(pid,0,'click').gripVisible,true);
        await until(()=>!probe(pid).chatVisible,'seated click hides the open harness');
        probe(pid,0,'cancel');
        assert.equal(probe(pid).chatVisible,false,'cancelled capture is not a click');
        const before=probe(pid);
        after=probe(pid,230);
        assert.equal(after.chatVisible,false,'drag does not open the harness');
        assert.ok(Math.abs(after.x-before.x-230)<=1,JSON.stringify({before,after}));
        const prefs=JSON.parse(await fs.readFile(profile,'utf8'));
        assert.ok(prefs.widgetSeatAnchor.fraction>0 && prefs.widgetSeatAnchor.display>0);
        assert.deepEqual(prefs.widgetFloatingHome,[195,160]);
        assert.notEqual(after.hit,app.child.pid,'feet did not consume a taskbar click');
        probe(pid,0,'click');
        await until(()=>probe(pid).chatVisible,'seated click opens the native harness');
        const clicked=probe(pid);
        assert.deepEqual([clicked.x,clicked.y],[after.x,after.y],'click did not drag the seated character');
        });
    },{directory});
    await renderer(fixture,async(_chat,app,widget)=>{
        await ready(widget);
        const restarted=probe(app.child.pid);
        assert.deepEqual([restarted.x,restarted.y],[after.x,after.y]);
    },{directory});
});