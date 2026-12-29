const test = require('node:test');
const assert = require('node:assert/strict');
const { desktop, until } = require('./webview2.cjs');
const fs=require('node:fs/promises');
const path=require('node:path');
const { setTimeout: delay } = require('node:timers/promises');

// Local fonts and storage belong to the actual WebView. Mock only unrelated agent IPC.
const fixture = [
    "agent.profile.language = () => localStorage.getItem('test.native.language') || 'ru';",
    "agent.profile.set_language = ({language}) => { localStorage.setItem('test.native.language', language); return language; };",
].join('\n');

test('interface font switches all UI text, stays offline and survives a process restart', {timeout: 85000}, async()=>{
    const selector='#settings-interface-font [role=combobox]';
    const key='vera_interface_preferences_v1';
    const options=[
        ['inter','Vera Inter','Inter'],
        ['system','Segoe UI','Segoe UI'],
        ['arial','Arial','Arial'],
        ['tahoma','Tahoma','Tahoma'],
        ['verdana','Verdana','Verdana'],
        ['calibri','Calibri','Calibri'],
    ];
    let app=await desktop(fixture);
    const open=async(chat,language='ru')=>{
        const run=chat.evaluate;
        const button=language==='ru'?'Настройки':'Settings';
        await until(()=>run('!!document.querySelector('+JSON.stringify('button[title="'+button+'"]:enabled')+')'),'Settings available');
        await run('document.querySelector('+JSON.stringify('button[title="'+button+'"]')+').click()');
        await until(()=>run('!!document.querySelector(".settings-window-layer:modal .settings-nav-item[data-section=appearance]")'),'Appearance available');
        await run('document.querySelector(".settings-nav-item[data-section=appearance]").click()');
        await until(()=>run('!!document.querySelector("#settings-appearance.active #settings-interface-font [role=combobox]")'),'Appearance open');
    };
    const choose=async(chat,target,value)=>{
        const run=chat.evaluate;
        // The native menu closes in response to scroll events, including programmatic centering.
        await run('new Promise(resolve=>{document.querySelector('+JSON.stringify(target)+').scrollIntoView({block:"center"});requestAnimationFrame(()=>requestAnimationFrame(()=>resolve(true)))})');
        await run('document.querySelector('+JSON.stringify(target)+').click()');
        const option='.settings-control-popup [data-value='+value+']';
        await until(()=>run('!!document.querySelector('+JSON.stringify(option)+')'),'Font/language choice present: '+value);
        await run('document.querySelector('+JSON.stringify(option)+').click()');
        await until(()=>run('document.querySelector('+JSON.stringify(target)+').dataset.value==='+JSON.stringify(value)),'Selected: '+value);
    };
    const check=async(chat,value,first)=>{
        const run=chat.evaluate;
        await until(()=>run('document.documentElement.dataset.veraUiFont==='+JSON.stringify(value)),'Font applied: '+value);
        const result=await run('(()=>{const q=s=>document.querySelector(s); const first=e=>getComputedStyle(e).fontFamily.split(",")[0].replaceAll(\'"\',"").trim();return [first(document.body),first(q(".session-new-button")),first(q(".vera-workspace-composer-input")),first(q(".settings-home-row")),first(q("#settings-interface-font [role=combobox]"))];})()');
        assert.deepEqual(result,[first,first,first,first,first], 'The same face reaches sidebar, chat composer and settings controls');
    };
    const actualFace=async chat=>{
        await chat.command('DOM.enable');
        await chat.command('CSS.enable');
        const {root}=await chat.command('DOM.getDocument',{depth:0});
        const {nodeId}=await chat.command('DOM.querySelector',{nodeId:root.nodeId,selector:'#settings-interface-font .settings-row-copy strong'});
        assert.ok(nodeId,'Actual UI label node');
        return (await chat.command('CSS.getPlatformFontsForNode',{nodeId})).fonts;
    };
    try {
        let chat=await app.view('chat');
        let widget=await app.view('widget');
        await chat.command('Emulation.setDeviceMetricsOverride',{width:1240,height:850,deviceScaleFactor:1,mobile:false});
        await open(chat);
        await check(chat,'inter','Vera Inter');
        assert.equal(await chat.evaluate('document.querySelector('+JSON.stringify(selector)+').getAttribute("aria-label")'),'Шрифт интерфейса');
        const discovered=[];
        for(const [id,family,expected] of options){
            await choose(chat,selector,id);
            await check(chat,id,family);
            await until(()=>widget.evaluate('document.documentElement.dataset.veraUiFont==='+JSON.stringify(id)),'Mini widget font synchronized: '+id);
            await chat.evaluate('document.fonts.ready.then(()=>new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(()=>r(true)))))');
            // Chrome reports glyphs that were actually painted, not just CSS's requested font.
            const fonts=await actualFace(chat);
            if ((id==='inter'||id==='system') && process.env.VERA_FONT_QA_DIR) {
                await fs.mkdir(process.env.VERA_FONT_QA_DIR,{recursive:true});
                const png=await chat.command('Page.captureScreenshot',{format:'png',captureBeyondViewport:false});
                await fs.writeFile(path.join(process.env.VERA_FONT_QA_DIR,'font-'+id+'.png'),Buffer.from(png.data,'base64'));
            }
            assert.ok(fonts.some(f=>f.glyphCount>0),'Actual Cyrillic glyphs for '+id);
            if(id==='inter') assert.ok(fonts.some(f=>f.isCustomFont&&f.familyName.includes(expected)),'Bundled Cyrillic font used');
            else if(id==='system') assert.ok(fonts.some(f=>f.familyName.includes(expected)),'System font resolved to Windows Segoe UI');
            discovered.push([id,fonts.map(f=>[f.familyName,f.isCustomFont,f.glyphCount])]);
        }
        console.log('Rendered Cyrillic fonts:',JSON.stringify(discovered));
        await choose(chat,selector,'system');
        await choose(chat,'#settings-language [role=combobox]','en');
        await until(()=>chat.evaluate('document.documentElement.lang==="en"'),'Localized English');
        assert.equal(await chat.evaluate('document.querySelector('+JSON.stringify(selector)+').getAttribute("aria-label")'),'Interface font');
        await check(chat,'system','Segoe UI');
        await chat.evaluate('document.querySelector(".settings-search").focus()');
        await chat.command('Input.insertText',{text:'Interface font'});
        await until(()=>chat.evaluate('[...document.querySelectorAll(".settings-search-result")].some(n=>n.textContent.includes("Interface font"))'),'Font searchable');
        await chat.evaluate('[...document.querySelectorAll(".settings-search-result")].find(n=>n.textContent.includes("Interface font")).click()');
        await until(()=>chat.evaluate('!!document.querySelector("#settings-appearance.active #settings-interface-font [role=combobox]")'),'Search opens font control');
        await choose(chat,selector,'tahoma');
        assert.equal(await chat.evaluate('JSON.parse(localStorage.getItem('+JSON.stringify(key)+')).fontFamily'),'tahoma');
        await chat.evaluate('document.querySelector(".settings-close-button").click()');
        await until(()=>chat.evaluate('!document.querySelector(".settings-window-layer:modal")'),'Settings closed');
        await chat.command('Page.reload');
        await open(chat,'en');
        await check(chat,'tahoma','Tahoma');
        // Explicitly restart the native executable with exactly the same private profile directory.
        const directory=app.directory;
        await delay(1200);
        await app.stop();
        app=await desktop(fixture,{directory});
        chat=await app.view('chat');
        widget=await app.view('widget');
        await until(()=>widget.evaluate('document.documentElement.dataset.veraUiFont==="tahoma"'),'Mini widget font persisted across native restart');
        await chat.command('Emulation.setDeviceMetricsOverride',{width:1240,height:850,deviceScaleFactor:1,mobile:false});
        await open(chat,'en');
        await check(chat,'tahoma','Tahoma');
        await choose(chat,selector,'inter');
        assert.equal(await chat.evaluate('JSON.parse(localStorage.getItem('+JSON.stringify(key)+')).fontFamily'),'inter');
        assert.ok(await chat.evaluate('performance.getEntriesByType("resource").filter(e=>/\\.(woff2?|ttf)(\\?|$)/i.test(e.name)).every(e=>new URL(e.name).origin===location.origin)'),'No external font fetch');
        // Unknown/retired preference from a stored profile safely returns to Inter.
        await chat.evaluate('localStorage.setItem('+JSON.stringify(key)+',JSON.stringify({fontFamily:"invalid",fontSize:17,density:"compact",logsOnStart:false}))');
        await chat.command('Page.reload');
        await open(chat,'en');
        await check(chat,'inter','Vera Inter');
        assert.equal(await chat.evaluate('document.documentElement.style.getPropertyValue("--vera-chat-font-size")'),'17px');
        assert.equal(await chat.evaluate('document.documentElement.dataset.veraChatDensity'),'compact');
    } finally { await app.stop(); }
});
