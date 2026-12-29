const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const path = require('node:path');
const { renderer, until, createSmokeDirectory } = require('./webview2.cjs');

const wide = { width: 1200, height: 760, deviceScaleFactor: 1, mobile: false };
const media = value => ({ features: [{name:'prefers-reduced-motion', value}] });
const left = '#sessions-drawer', right = '#workspace-drawer', toggleRight = '#toggle-workspace-drawer';
const hideLeft = '#hide-sessions-drawer', openLeft = '#open-sessions-drawer';
const q = JSON.stringify;
const fixture = `
  const fetch = window.fetch;
  window.drawerBounds=[];
  window.fetch=(input, options) => {
    if(String(input instanceof Request ? input.url : input).endsWith('/browser_command') && options?.body) {
      const c=JSON.parse(options.body).command;
      if(c?.type==='layout') window.drawerBounds.push(c.bounds);
    }
    return fetch(input, options);
  };
`;
test('left and right drawers slide through real intermediate positions without restarting native tools', {timeout:80000}, async () => {
    const directory = await createSmokeDirectory('drawer-motion-');
    await renderer(fixture, async chat => {
        const run=chat.evaluate;
        const wait=(s,m)=>until(()=>run(s),m);
        const click=s=>run(`document.querySelector(${q(s)}).click(); true`);
        await chat.command('Emulation.setDeviceMetricsOverride', wide);
        await chat.command('Emulation.setEmulatedMedia', media('no-preference'));
        await wait("!!document.querySelector('.vera-workspace-composer')", 'Chat ready');
        if(await run("document.querySelector('#sessions-drawer').inert")) await click(openLeft);
        await wait("!document.querySelector('#sessions-drawer').getAnimations().length", 'Sessions open');
        await click('.sidebar-search-button');
        await run("window.drawerSearch=document.querySelector('.session-search input'); true");
        // Seek the real CSS transition rather than relying on timer precision on slower PCs.
        const captured=new Set();
        async function sample(button,id,property,opening) {
            const result=await run(`(async()=>{
                const toggle=document.querySelector(${q(button)});toggle.click();
                await new Promise(resolve=>setTimeout(resolve,0));
                const el=document.querySelector(${q(id)}),a=el.getAnimations().find(x=>x.transitionProperty===${q(property)});
                if(!a) return {missing:true,open:el.dataset.open};
                const duration=a.effect.getComputedTiming().duration;
                a.pause();a.currentTime=duration*.21;window.drawerSample=a;
                const middle=el.getBoundingClientRect(), main=document.querySelector('main').getBoundingClientRect();
                const fraction=${q(id)}==='#sessions-drawer'?middle.right/middle.width:(innerWidth-middle.left)/middle.width;
                const contiguous=Math.abs(${q(id)}==='#sessions-drawer'?middle.right-main.left:middle.left-main.right)<1;
                return {duration,fraction,contiguous,open:el.dataset.open};
            })()`);
            assert.equal(result.missing,undefined, button+' has a real CSS transition '+JSON.stringify(result));
            assert.ok(result.duration>0 && result.duration<=240, 'short transition');
            assert.ok(result.fraction>0 && result.fraction<1, 'intermediate visible geometry '+JSON.stringify(result));
            assert.ok(result.contiguous, 'no gap to chat');
            assert.equal(result.open,String(opening));
            const output=process.env.VERA_DRAWER_QA_DIR;
            if(output && opening && !captured.has(id)) {
                captured.add(id);
                if(id===right) await wait("document.querySelector('.workspace-tree')?.textContent.includes('Project notes.md')",'Only the synthetic screenshot folder is shown');
                const screenshot=await chat.command('Page.captureScreenshot',{format:'png',captureBeyondViewport:false});
                await fs.mkdir(output,{recursive:true});
                await fs.writeFile(path.join(output,id===left?'sessions-mid-open.png':'workspace-mid-open.png'),Buffer.from(screenshot.data,'base64'));
            }
            await run("window.drawerSample.play();window.drawerSample.finished.then(()=>true)");
        }
        await sample(hideLeft,left,'margin-left',false);
        assert.ok(await run("document.querySelector('#sessions-drawer').inert && document.activeElement?.id==='open-sessions-drawer'"));
        await sample(openLeft,left,'margin-left',true);
        assert.ok(await run("window.drawerSearch===document.querySelector('.session-search input') && document.activeElement?.id==='hide-sessions-drawer'"));
        // Only a synthetic folder is visible when exporting a QA screenshot.
        if(process.env.VERA_DRAWER_QA_DIR) {
            const demo=path.join(directory,'Demo');
            await fs.mkdir(demo,{recursive:true});
            await fs.writeFile(path.join(demo,'Project notes.md'),'# Demo\n');
            await run(`(async()=>{const p=await window.veraDesktop.invoke('workspace-confirm-folder',${q(demo)});localStorage.setItem('vera_workspace_directory',p);window.dispatchEvent(new Event('vera-workspace-directory-changed'));return true;})()`);
        }
        await sample(toggleRight,right,'margin-right',true);
        await run(`const api=window.veraDesktop, start=api.startTerminal.bind(api), send=api.send.bind(api);
            window.drawerTerminal={starts:0, fits:0};
            api.startTerminal=(...a)=>{window.drawerTerminal.starts++;return start(...a)};
            api.send=(cmd,...a)=>{if(cmd==='terminal-resize')window.drawerTerminal.fits++;return send(cmd,...a)};
            document.querySelector('#workspace-drawer button[title="CMD"]').click();true`);
        await wait("document.querySelector('.workspace-terminal-view')?.dataset.phase==='running' && window.drawerTerminal.fits>0", 'Real ConPTY ready');
        await run("window.drawerTerminal.fits=0;true");
        await sample(toggleRight,right,'margin-right',false);
        await sample(toggleRight,right,'margin-right',true);
        assert.ok(await run("window.drawerTerminal.starts===1 && window.drawerTerminal.fits<=3"), 'same CMD, no per-frame resizing');
        await click('#workspace-drawer button:has(.lucide-globe-2), #workspace-drawer button[title="Браузер"], #workspace-drawer button[title="Browser"]');
        await wait("window.drawerBounds.some(Boolean)",'Native browser receives bounds');
        await run("window.drawerBounds.length=0;true");
        await sample(toggleRight,right,'margin-right',false);
        await sample(toggleRight,right,'margin-right',true);
        await wait("window.drawerBounds.at(-1)!=null",'Native view restored');
        assert.equal(await run("window.drawerBounds.filter(Boolean).length"),1,'only final native rectangle is sent');
        await run(`(async()=>{const t=document.querySelector('#toggle-workspace-drawer');
            for(let i=0;i<5;i++){t.click();await new Promise(r=>setTimeout(r,15));} return true;})()`);
        await wait("getComputedStyle(document.querySelector('#workspace-drawer')).display==='none' && window.drawerBounds.at(-1)==null",'Reversals settle closed');
        await chat.command('Emulation.setEmulatedMedia',media('reduce'));
        await chat.command('Emulation.setDeviceMetricsOverride',{...wide,width:510});
        await click(hideLeft);
        await click(toggleRight);
        await wait("window.drawerBounds.at(-1)!=null",'Browser visible in compact mode');
        await click(openLeft);
        await wait("window.drawerBounds.at(-1)==null",'Compact left menu shields native child');
        assert.ok(await run("!document.querySelector('#sessions-drawer').getAnimations().length && !document.querySelector('#workspace-drawer').getAnimations().length"));
        await click(hideLeft);
        await wait("window.drawerBounds.at(-1)!=null",'No hidden overlay after closing');
    }, { directory });
    await renderer('', async chat => {
        await until(()=>chat.evaluate("!!document.querySelector('#toggle-workspace-drawer')"),'Restart ready');
        assert.equal(await chat.evaluate("document.querySelector('#toggle-workspace-drawer').getAttribute('aria-expanded')"),'false');
        assert.ok(await chat.evaluate("!document.querySelector('#workspace-drawer')"), 'native panes are still lazy on restart');
    }, { directory });
});
