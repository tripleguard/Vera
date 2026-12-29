const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const path = require('node:path');
const { setTimeout: delay } = require('node:timers/promises');
const { renderer, until } = require('./webview2.cjs');
const catalog = require('../src/services/themeCatalog.json');

function luminance(hex) {
    const [r,g,b] = hex.slice(1).match(/../g).map(x=>parseInt(x,16)/255)
        .map(x=>x<=.04045 ? x/12.92 : ((x+.055)/1.055)**2.4);
    return .2126*r + .7152*g + .0722*b;
}
function contrast(a,b) { const x=luminance(a), y=luminance(b); return (Math.max(x,y)+.05)/(Math.min(x,y)+.05); }

test('color schemes: browse and search RU/EN, validate all 60 applied palettes, synchronize widget and restart', {timeout:100000}, async()=>{
    let directory;
    const fixture = "agent.profile.language=()=>localStorage.getItem('palette-qa-lang')||'ru';agent.profile.set_language=({language})=>(localStorage.setItem('palette-qa-lang',language),language);";
    await renderer(fixture, async(chat,app,widget)=>{
        directory = app.directory;
        const run=chat.evaluate;
        const wait=(probe,message)=>until(()=>run(probe),message);
        const click=selector=>run('document.querySelector('+JSON.stringify(selector)+').click()');
        const search=async(s)=>{ await run('(()=>{const e=document.querySelector(".palette-search input");e.focus();e.select()})()');
            await chat.command('Input.insertText',{text:s}); };
        await chat.command('Emulation.setDeviceMetricsOverride',{width:1200,height:800,deviceScaleFactor:1,mobile:false});
        await wait('!!document.querySelector(".sidebar-settings")','open chat');await click('.sidebar-settings');
        await wait('!!document.querySelector(".settings-nav-item[data-section=schemes]")','scheme navigation');await click('.settings-nav-item[data-section=schemes]');
        await wait('document.querySelectorAll(".palette-choice").length===30','dark schemes list');
        const tiles=()=>run('[...document.querySelectorAll(".palette-choice")].map(b=>b.dataset.themeId)');
        const dark=await tiles();assert.deepEqual(dark,Object.keys(catalog).filter(id=>catalog[id].mode==='dark'));
        assert.ok(dark.includes('obsidian')&&dark.includes('aurora')&&dark.includes('terminal')&&dark.includes('graphite'));
        const capture = async name=>{ if(process.env.VERA_SETTINGS_QA_DIR) {
            await fs.mkdir(process.env.VERA_SETTINGS_QA_DIR,{recursive:true});
            await delay(240);
            const shot=await chat.command('Page.captureScreenshot',{format:'png'});
            await fs.writeFile(path.join(process.env.VERA_SETTINGS_QA_DIR,name+'.png'),Buffer.from(shot.data,'base64'));
        } };
        await capture('vera-color-schemes-ru-dark');
        await search('Чернильница');await wait('document.querySelectorAll(".palette-choice").length===1','Russian title');
        assert.deepEqual(await tiles(),['inkwell']);await click('.palette-choice');await wait('document.documentElement.dataset.veraTheme==="inkwell"','apply Inkwell');
        await search('unmatched-xyz');await wait('!!document.querySelector(".palette-empty button")','empty state');await click('.palette-empty button');
        await click('.palette-modes [data-mode=light]');await wait('!!document.querySelector("[data-theme-id=daylight]")','light list');
        const light=await tiles();assert.deepEqual(light,Object.keys(catalog).filter(id=>catalog[id].mode==='light'));
        assert.ok(light.includes('sakura')&&light.includes('daylight'));
        assert.equal(await run('document.documentElement.dataset.veraTheme'),'inkwell','filter alone never changes applied theme');
        for(const [mode,ids] of [['light',light],['dark',dark]]){
            await click('.palette-modes [data-mode='+mode+']');
            for(const id of ids) {
                await click('.palette-choice[data-theme-id="'+id+'"]');
                await wait('document.documentElement.dataset.veraTheme==='+JSON.stringify(id),'applied '+id);
                const tokens=await run(`(()=>{const css=getComputedStyle(document.documentElement);return Object.fromEntries(
                    ['main-bg','panel-soft','sidebar-bg','input-bg','line','input-line','title','text','subtle','active','accent'].map(k=>[k,css.getPropertyValue('--vera-workspace-'+k).trim()]))})()`);
                if(id==='daylight') await capture('vera-color-schemes-ru-light');
                for(const v of Object.values(tokens)) assert.match(v,/^#[a-f0-9]{6}$/i,id);
                assert.equal(tokens['main-bg'],catalog[id].bg);
                for(const bg of ['main-bg','panel-soft','sidebar-bg','input-bg'])
                    for(const fg of ['text','subtle','title','accent']) assert.ok(contrast(tokens[bg],tokens[fg])>=4.5,id+': '+bg+'/'+fg);
                assert.ok(contrast(tokens.active,tokens.title)>=4.5 && contrast(tokens['main-bg'],tokens.accent)>=3,id+': selection and focus');
                assert.ok(contrast(tokens.line,tokens['main-bg'])>1.2 && contrast(tokens['input-line'],tokens['input-bg'])>1.3,id+': decorative edges distinguish surfaces');
            }
        }
        await click('.settings-nav-item[data-section=appearance]');
        await run('new Promise(resolve=>{document.querySelector("#settings-language [role=combobox]").scrollIntoView({block:"nearest"});requestAnimationFrame(()=>requestAnimationFrame(resolve))})');
        await click('#settings-language [role=combobox]');
        await wait('!!document.querySelector(".settings-control-popup [data-value=en]")','language options');await click('.settings-control-popup [data-value=en]');
        await wait('document.documentElement.lang==="en"','English locale');
        await click('.settings-nav-item[data-section=schemes]');
        await capture('vera-color-schemes-en-dark');
        await click('.palette-modes [data-mode=light]');await search('lagoon');
        await wait('document.querySelectorAll(".palette-choice").length===1','English title');assert.equal(await run('document.querySelector(".palette-name").textContent'),'Lagoon');
        await click('.palette-choice');await wait('localStorage.getItem("vera_theme")==="lagoon"','persist choice');
        await until(()=>widget.evaluate('document.documentElement.dataset.veraTheme==="lagoon"'),'native widget synchronization');
        assert.equal(await run('document.documentElement.style.colorScheme'),'light');
    });
    await renderer(fixture,async(chat,app,widget)=>{
        await until(()=>chat.evaluate('document.documentElement.dataset.veraTheme==="lagoon"&&document.documentElement.lang==="en"'),'restored chat theme and language');
        await until(()=>widget.evaluate('document.documentElement.dataset.veraTheme==="lagoon"'),'restored widget theme');
    },{directory});
});
