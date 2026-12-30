const test = require('node:test');
const assert = require('node:assert/strict');
const { execFileSync } = require('node:child_process');
const { once } = require('node:events');
const fs = require('node:fs/promises');
const path = require('node:path');
const { desktop, renderer, until, clickPoint } = require('./webview2.cjs');

const backend = '';

function nativeWindow(app, title) {
    const result = execFileSync('powershell.exe', ['-NoProfile', '-ExecutionPolicy', 'Bypass',
        '-File', path.join(__dirname, 'win32-window.ps1'), String(app.child.pid), title],
    { encoding: 'utf8', windowsHide: true, timeout: 5000 });
    return result.trim() ? JSON.parse(result) : null;
}

test('skill cards and mention menu share distinct custom glyphs across themes', { timeout: 50000 }, () => renderer(`${backend}
    window.__skills = [
        { name: 'browser', title: 'Браузер', description: 'Открывает и читает страницы во встроенном браузере Vera, переходит по ссылкам и использует поиск на странице.', allowed_tools: ['browser'], source: 'builtin', activation: '', model_profile: '' },
        { name: 'documents', title: 'Создание текстового документа', description: 'Создание содержательных докладов, отчетов, статей, заметок и текстовых документов.', allowed_tools: ['web_search', 'create_document'], source: 'builtin', activation: 'builtin', model_profile: 'small' },
        { name: 'presentations', title: 'Создание презентации', description: 'Создание исследованных, содержательных и визуально разнообразных презентаций PPTX.', allowed_tools: ['web_search', 'create_presentation'], source: 'builtin', activation: 'builtin', model_profile: 'small' },
    ];
    agent.profile.skills = () => ({ skills: window.__skills });
`, async (chat, app, widget) => {
    const run = chat.evaluate;
    await chat.command('Emulation.setDeviceMetricsOverride', { width: 1200, height: 820, deviceScaleFactor: 1, mobile: false });
    await until(() => run(`!![...document.querySelectorAll('.session-nav-item')].find(button => button.textContent.includes('Навыки'))`), 'Skills navigation');
    await run(`[...document.querySelectorAll('.session-nav-item')].find(button => button.textContent.includes('Навыки')).click()`);
    await until(() => run(`document.querySelectorAll('.skill-card-icon svg[data-skill-glyph]').length === 3`), 'Three individual skill glyphs');
    const shapes = selector => run(`Object.fromEntries([...document.querySelectorAll('${selector}')].map(svg =>
        [svg.dataset.skillGlyph, [...svg.querySelectorAll('path, rect')].map(element => element.outerHTML).join('')]))`);
    const cards = await shapes('.skill-card-icon svg');
    assert.deepEqual(Object.keys(cards), ['browser', 'documents', 'presentations']);
    assert.equal(new Set(Object.values(cards)).size, 3);
    for (const theme of ['sakura', 'obsidian']) {
        await widget.evaluate(`window.veraDesktop.send('theme-updated', '${theme}'); true`);
        await until(() => run(`document.documentElement.dataset.veraTheme === '${theme}'`), 'Theme changed');
        assert.ok(await run(`[...document.querySelectorAll('.skill-card-icon svg')].every(svg =>
            svg.getBoundingClientRect().width === 24 && getComputedStyle(svg).stroke === getComputedStyle(svg).color)`));
        if (theme === 'sakura' && process.env.VERA_SKILL_PREVIEW === '1') {
            const clip = await run(`(() => {
                const { x, y, width, height } = document.querySelector('.skills-view').getBoundingClientRect();
                return { x, y, width, height, scale: 1 };
            })()`);
            const shot = await chat.command('Page.captureScreenshot', { format: 'png', clip });
            await fs.writeFile(path.resolve(__dirname, '../../build/skill-icons.png'), Buffer.from(shot.data, 'base64'));
        }
    }
    await run(`window.__skills.push({ name: 'test-skill', title: 'Свой навык', description: 'Для проверки', allowed_tools: [], source: 'user', activation: '', model_profile: '' }); document.querySelector('.skills-view button[title="Обновить"]').click()`);
    await until(() => run(`document.querySelector('[data-skill-glyph="test-skill"] text')?.textContent === 'TS'`), 'Custom skill gets a monogram');
    await run(`document.querySelector('.skills-view button[title="Закрыть"]').click()`);
    await until(() => run(`!!document.querySelector('.vera-workspace-composer-input:enabled')`), 'Composer available');
    await run(`(() => {
        const input = document.querySelector('.vera-workspace-composer-input');
        input.focus();
        Object.getOwnPropertyDescriptor(Object.getPrototypeOf(input), 'value').set.call(input, '@');
        input.setSelectionRange(1,1);
        input.dispatchEvent(new Event('input', { bubbles: true }));
    })()`);
    await until(() => run(`document.querySelectorAll('.composer-skill-menu svg[data-skill-glyph]').length === 4`), 'Mention menu icons');
    const mentions = await shapes('.composer-skill-menu svg');
    for (const name of Object.keys(cards)) assert.equal(mentions[name], cards[name]);
}));

test('welcome, composer and settings fit compact and wide windows', { timeout: 35000 }, () => renderer(backend, async chat => {
    const resize = (width, height) => chat.command('Emulation.setDeviceMetricsOverride',
        { width, height, deviceScaleFactor: 1, mobile: false });
    await resize(1140, 730);
    await until(() => chat.evaluate("!!document.querySelector('.is-welcome .welcome-directory')"), 'Welcome ready');
    for (const [width, height] of [[1140, 730], [490, 610]]) {
        await resize(width, height);
        await until(() => chat.evaluate(`innerWidth === ${width}`), 'Window resized');
        assert.ok(await chat.evaluate(`(() => {
            const rect = selector => document.querySelector(selector).getBoundingClientRect();
            const folder = rect('.welcome-directory');
            const input = rect('.vera-workspace-composer-input');
            const send = rect('.composer-send');
            const hero = rect(".conversation-welcome");
            const form = rect(".vera-workspace-composer");
            const main = rect(".vera-workspace-main");
            return folder.width > 0 && hero.bottom <= input.top && input.bottom <= folder.top + 1 &&
                input.bottom <= send.top + 1 && send.right <= innerWidth && send.bottom < innerHeight &&
                form.width <= 620 && Math.abs((form.left + form.right) / 2 - (main.left + main.right) / 2) <= 2;
        })()`));
    }
    await chat.evaluate(`document.querySelector('[title="Настройки"]').click()`);
    await until(() => chat.evaluate("!!document.querySelector('.settings-window-layer:modal .settings-section-jump [role=combobox]')"), 'Settings modal and compact section selector');
    await chat.evaluate("document.querySelector('.settings-section-jump [role=combobox]').click()");
    await until(() => chat.evaluate("!!document.querySelector('.settings-control-popup [data-value=schemes]')"), 'Color scheme option');
    await chat.evaluate("document.querySelector('.settings-control-popup [data-value=schemes]').click()");
    await until(() => chat.evaluate("document.querySelectorAll('#settings-schemes.active .palette-choice').length === 30"), 'Thirty visible schemes in current mode');
    assert.ok(await chat.evaluate(`(() => {
        const dialog = document.querySelector('.settings-window-layer:modal');
        const content = dialog.querySelector('.settings-content');
        const rect=dialog.getBoundingClientRect();
        return content.scrollWidth <= content.clientWidth + 1 && rect.left>=0 && rect.right<=innerWidth && rect.top>=0 && rect.bottom<=innerHeight &&
            dialog.getAttribute('aria-label')==='Настройки' && !!dialog.querySelector('#vera-settings-title') &&
            !!dialog.querySelector('.settings-section-jump [role=combobox][data-value=schemes]');
    })()`));
    await chat.command('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
    await until(() => chat.evaluate("!document.querySelector('.vera-settings')"), 'Escape returns to chat');
}));

test('title-bar buttons work through WebView2 pointer input', { timeout: 65000 }, () => renderer(backend, async (chat, app, widget) => {
    async function click(title) {
        const selector = `.vera-workspace-window-actions button[aria-label=${JSON.stringify(title)}]`;
        const point = await until(() => chat.evaluate(`(() => {
            const button = document.querySelector(${JSON.stringify(selector)});
            if (!button) return null;
            const rect = button.getBoundingClientRect();
            return { x: rect.x + rect.width / 2, y: rect.y + rect.height / 2 };
        })()`), `Title-bar button ${title}`);
        for (const type of ['mousePressed', 'mouseReleased']) {
            await chat.command('Input.dispatchMouseEvent', { type, button: 'left', clickCount: 1, ...point });
        }
    }
    await click('Развернуть');
    await until(() => chat.evaluate(`window.veraDesktop.invoke('window-state').then(state => state.isFullScreen)`), 'Full screen from button');
    await click('Восстановить');
    await until(() => chat.evaluate(`window.veraDesktop.invoke('window-state').then(state => !state.isFullScreen)`), 'Restore from button');
    await click('Свернуть');
    await until(() => nativeWindow(app, 'Vera')?.minimized, 'Real Win32 window minimized');
    await widget.evaluate(`window.veraDesktop.send('toggle-chat'); true`);
    await until(() => !nativeWindow(app, 'Vera')?.minimized, 'Real Win32 window restored');
    const exited = once(app.child, 'exit', { signal: AbortSignal.timeout(6000) });
    await Promise.race([click('Закрыть приложение'), exited]);
    assert.deepEqual(await exited, [0, null]);
}));

test('transparent mini runs, jumps, toggles chat and hides from the close button and settings', { timeout: 65000 }, async () => {
    const app = await desktop(backend);
    try {
        const widget = await app.view('widget');
        const size = nativeWindow(app, 'Vera Widget');
        assert.ok(size?.visible, 'widget starts visible');
        assert.equal(size.width, Math.round(112 * size.dpi / 96));
        assert.equal(size.height, Math.round(176 * size.dpi / 96));

        const chat = await app.view('chat');
        assert.equal(nativeWindow(app, 'Vera')?.visible, true, 'chat opens on a manual launch');
        await until(() => widget.evaluate(`Boolean(document.querySelector('.widget-hide-button'))`), 'widget close button rendered');
        assert.equal(await widget.evaluate(`getComputedStyle(document.querySelector('.vera-widget')).backgroundColor`), 'rgba(0, 0, 0, 0)');
        const motion = () => widget.evaluate(`document.querySelector('.vera-widget').dataset.motion`);
        const click = async button => {
            for (const type of ['mousePressed', 'mouseReleased']) {
                await widget.command('Input.dispatchMouseEvent', { type, button, clickCount: 1, x: 52, y: 74 });
            }
        };
        const media = value => widget.command('Emulation.setEmulatedMedia', {
            features: [{ name: 'prefers-reduced-motion', value }],
        });
        await media('no-preference');



        // A visible background on the old secondary layer caused a second
        // character even with no cursor. Exercise stale gaze during state changes.
        const switches = await widget.evaluate(`(() => {
            const source = document.querySelector('.vera-widget');
            const cases = [
                ['still','idle','',false], ['still','idle','e',true],
                ['greet','idle','e',false], ['right','idle','e',false],
                ['left','idle','w',false], ['jump','idle','se',false],
                ['rest','idle','n',false], ['yawn','idle','sw',false],
                ['still','thinking','w',false], ['still','listening','n',false],
                ['still','speaking','e',false], ['still','idle','',false]
            ];
            const sample=source.cloneNode(true);
            sample.style.position='fixed'; sample.style.left='-10000px';
            document.body.append(sample);
            const cell=sample.querySelector('.mini-cell');
            try {
                return cases.map(([motion,pose,gaze,expected]) => {
                    Object.assign(sample.dataset,{motion,pose,paused:'false'});
                    if(gaze) cell.dataset.look=gaze; else delete cell.dataset.look;
                    const painted=[...cell.children].filter(element=>{
                        const visual=getComputedStyle(element);
                        return visual.display!=='none' && visual.visibility==='visible' && visual.backgroundImage.includes('.webp');
                    });
                    return {motion,pose,gaze,expected,
                        main:painted.map(element=>getComputedStyle(element).backgroundImage),
                        hasLook:painted.some(element=>getComputedStyle(element).backgroundImage.includes('vera-mini-look')),
                        hasOld:painted.some(element=>getComputedStyle(element).backgroundImage.includes('vera-mini-v2'))};
                });
            } finally { sample.remove(); }
        })()`);
        for(const c of switches) {
            assert.equal(c.main.length,1,`One main sprite in ${c.motion}/${c.pose}, gaze=${c.gaze || 'off'}`);
            assert.equal(c.hasLook,c.expected);
            assert.equal(c.hasOld,!c.expected && c.motion!=='greet');
        }
        const cycle = await widget.evaluate(`(async () => {
            const root = document.querySelector('.vera-widget');
            const states = [
                ['still','idle'], ['greet','idle'], ['right','idle'], ['left','idle'],
                ['jump','idle'], ['rest','idle'], ['still','thinking'], ['still','listening'], ['still','speaking']
            ];
            return Promise.all(states.map(async ([motion,pose],row) => {
                const sample = root.cloneNode(true);
                Object.assign(sample.dataset, {motion,pose,paused:'false'});
                Object.assign(sample.style,{position:'fixed',left:'-10000px',width:root.clientWidth+'px'});
                delete sample.querySelector('.mini-cell').dataset.look;
                document.body.append(sample);
                try {
                    const cell = sample.querySelector('.mini-cell');
                    const sprite = sample.querySelector('.mini-sprite');
                    const z = sample.querySelector('.mini-sleep-z');
                    const rect = cell.getBoundingClientRect();
                    const style = getComputedStyle(sprite);
                    const img = new Image();
                    img.src = style.backgroundImage.slice(5,-2);
                    await img.decode();
                    const anim = sprite.getAnimations()[0];
                    const {duration} = anim.effect.getTiming();
                    anim.pause();
                    const frameTimes = row===0 ? [.10,.33,.50,.525,.60,.86] : [.08,.25,.42,.58,.75,.92];
                    const animation = frameTimes.map(t => {
                        anim.currentTime = duration*t;
                        return style.backgroundPositionX;
                    });
                    const zAnimations = z.getAnimations({subtree:true});
                    const float = [750,1050].map(t=>zAnimations.map(a=>{
                        a.pause();
                        a.currentTime=t;
                        const letter=getComputedStyle(a.effect.target);
                        return [letter.transform, Number(letter.opacity)];
                    }));
                    sample.dataset.paused = 'true';
                    return { row, animation, float, zDisplay:getComputedStyle(z).display,
                        detachedParts:cell.querySelectorAll('.mini-fixed-head,.mini-wave-hand').length, y:style.backgroundPositionY, source:style.backgroundImage,
                        size:[img.naturalWidth,img.naturalHeight], ratio:rect.width/rect.height,
                        cut:style.clipPath,
                        glasses:getComputedStyle(sprite,'::after').backgroundImage,
                        paused:style.animationPlayState };
                } finally { sample.remove(); }
            }));
        })()`);
        const xPositions = ['0%', '20%', '40%', '60%', '80%', '100%'];
        for (const state of cycle) {
            assert.deepEqual(state.animation, xPositions, 'all six frames in row '+state.row);
            assert.equal(state.y, (state.row===1 ? 0 : state.row*12.5)+'%');
            assert.deepEqual(state.size, [864,state.row===1 ? 192 : 1728]);
            assert.ok(Math.abs(state.ratio-.75)<.005, 'uniform original aspect ratio');
            assert.match(state.source, state.row===1 ? /vera-mini-greet.*\.webp/ : /vera-mini-v2.*\.webp/);
            assert.equal(state.paused,'paused');
            assert.equal(state.detachedParts, 0, 'No separate head or hand in the wave');
            assert.equal(state.cut, 'none', 'Wave frames must not be clipped');
            assert.equal(state.zDisplay,state.row===5 ? 'block' : 'none');
            if (state.row===5) {
                assert.equal(state.float[0].length,3);
                assert.notDeepEqual(state.float[0],state.float[1], 'Sleep letters rise and fade');
                assert.ok(state.float.every(sample=>sample.some(([,opacity])=>opacity>.25)));
            } else assert.deepEqual(state.float,[[],[]]);
            if (state.row===6) assert.match(state.glasses,/vera-mini-glasses/);
            else assert.equal(state.glasses,'none');
        }
        const greeting = await widget.evaluate(`(async () => {
            const canvas = document.createElement('canvas');
            canvas.width = 864;
            canvas.height = 192;
            const ctx = canvas.getContext('2d', {willReadFrequently:true});
            const image = new Image();
            image.src = ${JSON.stringify(cycle[0].source.slice(5,-2))};
            await image.decode();
            ctx.drawImage(image,0,0);
            const idle = ctx.getImageData(0,0,144,192).data;
            ctx.clearRect(0,0,864,192);
            image.src = ${JSON.stringify(cycle[1].source.slice(5,-2))};
            await image.decode();
            ctx.drawImage(image,0,0);
            return Array.from({length:6}, (_,i) => {
                const frame = ctx.getImageData(i*144,0,144,192).data;
                let changedFace = false, changedBase = false;
                for (let k=0; k<frame.length; k++) {
                    // Separate WebP decodes can round premultiplied edge channels by 1–2 levels.
                    if (Math.abs(frame[k] - idle[k]) <= 2) continue;
                    const x = (k>>2)%144, y = Math.floor(k/576);
                    if (y<70 || y>=135 || x>=100) changedBase = true;
                    if (x>=56 && x<90 && y>=78 && y<96) changedFace = true;
                }
                return {changedFace,changedBase};
            });
        })()`);
        assert.ok(greeting.every(frame=>!frame.changedBase), 'Hair crown, shoes and hem stay aligned with idle');
        assert.deepEqual(greeting.map(frame=>frame.changedFace), [false,true,true,true,true,false]);
        const yawn = await widget.evaluate(`(() => {
            const root=document.querySelector('.vera-widget'), copy=root.cloneNode(true);
            Object.assign(copy.dataset,{motion:'yawn',pose:'idle',paused:'false'});
            copy.style.position='fixed'; copy.style.left='-10000px'; document.body.append(copy);
            try {
                const sprite=copy.querySelector('.mini-sprite'), mouth=copy.querySelector('.mini-yawn-mouth'),
                    hand=copy.querySelector('.mini-yawn-hand'), palm=hand.querySelector('g[clip-path]');
                const animations=copy.querySelector('.mini-art').getAnimations({subtree:true});
                for(const a of animations) a.pause();
                const at=ms=>{
                    for(const a of animations) a.currentTime=ms;
                    const matrix=palm.getCTM();
                    const cover=new DOMPoint(71.7,92).matrixTransform(mouth.getCTM()).matrixTransform(matrix.inverse());
                    return {
                        face:getComputedStyle(sprite).backgroundPositionX, mouth:getComputedStyle(mouth).visibility,
                        hand:getComputedStyle(hand).visibility, cut:getComputedStyle(sprite).clipPath,
                        covered:document.createElement('canvas').getContext('2d').isPointInPath(new Path2D(document.getElementById(palm.getAttribute('clip-path').slice(5,-1)).querySelector('path').getAttribute('d')),cover.x,cover.y),
                        rotation:getComputedStyle(hand).transform
                    };
                };
                return [at(0),at(360),at(900),at(1500),at(1799)];
            } finally { copy.remove(); }
        })()`);
        assert.equal(yawn[0].hand,'hidden');
        assert.equal(yawn[1].hand,'visible');
        assert.notEqual(yawn[1].rotation,yawn[2].rotation,'hand moves from chest to mouth');
        assert.deepEqual([yawn[2].face,yawn[2].mouth,yawn[2].hand],['60%','visible','visible']);
        assert.notEqual(yawn[2].cut,'none','original hanging arm is hidden');
        assert.equal(yawn[2].covered,true,'palm actually covers the mouth in the key pose');
        assert.equal(yawn[3].hand,'visible');
        assert.equal(yawn[4].hand,'hidden');
        assert.equal(yawn[4].cut,'none');
        const nativeGaze = await widget.evaluate(`window.veraDesktop.invoke('widget-gaze')`);
        assert.ok(nativeGaze === null || (Array.isArray(nativeGaze) && nativeGaze.length === 2));
        assert.equal(await chat.evaluate(`window.veraDesktop.invoke('widget-gaze').then(() => false, () => true)`), true);
        // Inject deterministic directions without moving the user's physical cursor.
        await widget.evaluate(`window.miniInvoke = window.veraDesktop.invoke;
            window.miniGaze = [1, 0];
            window.veraDesktop.invoke = (kind, value) => kind === 'widget-gaze' ? Promise.resolve(window.miniGaze) : window.miniInvoke(kind, value);
        `);

        const columns = {nw:0,n:1,ne:2,w:0,e:2,sw:0,s:1,se:2};
        const rows = {nw:0,n:0,ne:0,w:1,e:1,sw:2,s:2,se:2};
        const visited = new Set();
        for (let i=0;i<16;i++) {
            const x=Math.round(Math.cos(i*Math.PI/8)*1000)/1000, y=Math.round(Math.sin(i*Math.PI/8)*1000)/1000;
            await widget.evaluate(`window.miniGaze=${JSON.stringify([x,y])}`);
            // Win32 vectors are rounded to three decimals; compute the actual closest frame as the renderer does.
            const name=['e','se','s','sw','w','nw','n','ne'][Math.round(Math.atan2(y,x)*4/Math.PI+8.00001)%8];
            const frame=await until(()=>widget.evaluate(`(() => {
                const cell=document.querySelector('.mini-cell');
                if(cell.dataset.look!==${JSON.stringify(name)}) return null;
                const view=cell.querySelector('.mini-sprite');
                const style=getComputedStyle(view);
                if(!style.backgroundImage.includes('vera-mini-look')) return null;
                return [style.backgroundPositionX,style.backgroundPositionY,style.visibility,style.transform];
            })()`),'Complete sprite for gaze angle '+i);
            assert.deepEqual([parseFloat(frame[0]),parseFloat(frame[1]),...frame.slice(2)],[columns[name]*50,rows[name]*50,'visible','none']);
            visited.add(name);
        }
        assert.equal(visited.size,8);
        const pixels=await widget.evaluate(`(async()=>{
            const root=document.querySelector('.mini-cell');
            const load=async path=>{const img=new Image();img.src=path;await img.decode();return img;};
            const sprite=root.querySelector('.mini-sprite');
            const read=()=>getComputedStyle(sprite).backgroundImage.slice(5,-2);
            const lookUrl=read(), direction=root.dataset.look;
            delete root.dataset.look;
            const oldUrl=read();
            root.dataset.look=direction;
            const [look,old]=await Promise.all([load(lookUrl),load(oldUrl)]);
            const canvas=document.createElement('canvas');canvas.width=432;canvas.height=576;
            const ctx=canvas.getContext('2d',{willReadFrequently:true});ctx.drawImage(look,0,0);
            const pixels=ctx.getImageData(0,0,432,576).data;
            ctx.clearRect(0,0,432,576);ctx.drawImage(old,0,0,144,192,0,0,144,192);
            const original=ctx.getImageData(0,0,144,192).data;
            const frames=[];
            for(let cell=0;cell<9;cell++){
                const row=Math.floor(cell/3),col=cell%3;
                const p=(x,y)=>(432*(row*192+y)+col*144+x)*4;
                let min=16,same=true,bottom=0;
                for(let y=89;y<=115;y++){
                    let opaque=0;
                    for(let x=64;x<80;x++)if(pixels[p(x,y)+3]>132)opaque++;
                    min=Math.min(min,opaque);
                }
                for(let y=118;y<192;y++)for(let x=0;x<144;x++){
                    if(pixels[p(x,y)+3]>132)bottom=y;
                    for(let c=0;c<4;c++){
                        if(pixels[p(x,y)+c]!==original[(y*144+x)*4+c])same=false;
                    }
                }
                frames.push([min,same,bottom]);
            }
            return {size:[look.naturalWidth,look.naturalHeight],frames};
        })()`);
        assert.deepEqual(pixels.size,[432,576]);
        for(const [neck,same,bottom] of pixels.frames) {
            assert.ok(neck>=11,'No transparent seam between head and shoulders');
            assert.ok(same,'The original lower body is pixel-identical');
            assert.equal(bottom,175,'Feet stay at the original baseline');
        }
        assert.equal(await widget.evaluate("!!document.querySelector('.mini-look,.mini-look-head')"),false,'No separate transformable head layer');
        await widget.evaluate(`window.miniGaze = null`);
        await until(() => widget.evaluate("!document.querySelector('.mini-cell').dataset.look && getComputedStyle(document.querySelector('.mini-sprite')).visibility==='visible'"), 'Returns to the original idle frames');
        await widget.evaluate(`window.veraDesktop.invoke = window.miniInvoke`);
        await widget.evaluate(`window.miniPhases = []; window.veraDesktop.on('widget-motion', (_, value) => window.miniPhases.push(value))`);
        await click('right');
        await until(async () => ['left', 'right'].includes(await motion()), 'Right click starts a run');
        const mid = nativeWindow(app, 'Vera Widget');
        assert.ok(Math.abs(mid.x - size.x) > 10, `Native horizontal position ${size.x} → ${mid.x}`);
        await until(() => widget.evaluate(`window.miniPhases.includes('jump') && window.miniPhases.at(-1) === 'still'`), 'Jump and return');
        const home = nativeWindow(app, 'Vera Widget');
        assert.deepEqual([home.x, home.y], [size.x, size.y]);
        // Avoid grabbing the user's system cursor in the native Win32 move loop.
        await widget.evaluate(`(() => {
            window.miniSent = [];
            window.miniSend = window.veraDesktop.send;
            window.veraDesktop.send = type => window.miniSent.push(type);
        })()`);
        await widget.command('Input.dispatchMouseEvent', { type: 'mousePressed', button: 'left', buttons: 1, clickCount: 1, x: 52, y: 74 });
        await widget.command('Input.dispatchMouseEvent', { type: 'mouseMoved', button: 'left', buttons: 1, x: 35, y: 62 });
        await widget.command('Input.dispatchMouseEvent', { type: 'mouseReleased', button: 'left', clickCount: 1, x: 35, y: 62 });
        assert.deepEqual(await widget.evaluate('window.veraDesktop.send = window.miniSend; window.miniSent'), ['start-dragging']);
        await click('left');
        await until(() => !nativeWindow(app, 'Vera')?.visible, 'Mini hides chat');
        await click('left');
        await until(() => nativeWindow(app, 'Vera')?.visible, 'Mini restores chat');
        const dock = '.mini-dock';
        await widget.command('Input.dispatchMouseEvent', {type: 'mouseMoved', x: 56, y: 160});
        await until(() => widget.evaluate(`getComputedStyle(document.querySelector('${dock} .mini-dock-buttons')).opacity === '1'`),
            'Hover opens both dock buttons');
        await until(() => widget.evaluate(`document.querySelector('${dock}').getBoundingClientRect().width >= 83.9`),
            'Dock width transition reaches its expanded size');
        await widget.command('Input.dispatchMouseEvent', {type: 'mouseMoved', x: 56, y: 72});
        await until(() => widget.evaluate(`getComputedStyle(document.querySelector('${dock} .mini-dock-buttons')).opacity === '0'`),
            'Moving off dock collapses it');
        await media('reduce');
        await until(async () => (await motion()) === 'still', 'Reduced motion stops animation');
        const staticSleep = await widget.evaluate(`(() => {
            const root = document.querySelector('.vera-widget').cloneNode(true);
            root.dataset.motion = 'rest';
            root.style.cssText = 'position:fixed;left:-10000px';
            document.body.append(root);
            try {
                const z = root.querySelector('.mini-sleep-z');
                return [getComputedStyle(z).display,z.getAnimations({subtree:true}).length];
            } finally { root.remove(); }
        })()`);
        assert.deepEqual(staticSleep,['block',0], 'Reduced motion displays only static sleep letters');
        await click('right');
        assert.equal(await widget.evaluate(`document.querySelector('.mini-art').getAnimations({subtree:true}).length`), 0);
        const point = await widget.evaluate(`(() => {
            const rect = document.querySelector('.widget-hide-button').getBoundingClientRect();
            return { x: rect.x + rect.width / 2, y: rect.y + rect.height / 2 };
        })()`);
        await widget.command('Input.dispatchMouseEvent', { type: 'mouseMoved', ...point });
        await until(() => widget.evaluate(`getComputedStyle(document.querySelector('.widget-hide-button')).pointerEvents === 'auto'`), 'close button responds to hover');
        for (const type of ['mousePressed', 'mouseReleased']) {
            await widget.command('Input.dispatchMouseEvent', { type, button: 'left', clickCount: 1, ...point });
        }
        await until(() => nativeWindow(app, 'Vera Widget')?.visible === false, 'close button hides the native window');
        assert.equal(await chat.evaluate(`window.veraDesktop.invoke('get-widget-visibility')`), false);

        await until(() => chat.evaluate(`Boolean(document.querySelector('.vera-workspace-composer-wrap'))`), 'chat ready');
        await chat.evaluate(`document.querySelector('button[title="Настройки"]').click(); true`);
        await until(() => chat.evaluate(`Boolean(document.querySelector('#settings-general button[role="switch"]'))`), 'widget switch rendered');
        await chat.evaluate(`document.querySelector('.settings-nav-item[data-section=general]').click(); true`);
        const control = `document.querySelector('#settings-general button[role="switch"]')`;
        await until(() => chat.evaluate(`${control}?.getAttribute('aria-checked') === 'false'`), 'settings reflect the close button');
        await chat.evaluate(`${control}.click(); true`);
        await until(() => nativeWindow(app, 'Vera Widget')?.visible === true, 'settings show the native window');
        await chat.evaluate(`${control}.click(); true`);
        await until(() => nativeWindow(app, 'Vera Widget')?.visible === false, 'settings hide the native window');
        const saved = JSON.parse(await fs.readFile(path.join(app.directory, 'profile/widget-preferences.json'), 'utf8'));
        assert.equal(saved.widgetVisible, false);
    } finally {
        await app.stop();
    }
});

test('mini changes direction during a real Win32 pointer drag', {
    timeout: 35000, skip: !process.env.VERA_TEST_POINTER_DRAG,
}, async () => {
    const app = await desktop(backend, {args:['--autostart']});
    try {
        const widget = await app.view('widget');
        await until(() => widget.evaluate(`!!document.querySelector('.mini-button')`), 'Mini ready for drag');
        await widget.command('Emulation.setEmulatedMedia', {
            features: [{ name: 'prefers-reduced-motion', value: 'no-preference' }],
        });
        await widget.evaluate(`window.directions = [];
            const mini = document.querySelector('.vera-widget');
            new MutationObserver(() => window.directions.push(mini.dataset.motion))
                .observe(mini, {attributes:true, attributeFilter:['data-motion']});
        `);
        const widgetBefore = nativeWindow(app, 'Vera Widget');
        execFileSync('powershell.exe', ['-NoProfile', '-ExecutionPolicy', 'Bypass',
            '-File', path.join(__dirname, 'win32-mini-drag.ps1'), String(app.child.pid)],
        { encoding: 'utf8', windowsHide: true, timeout: 7000 });
        const directions = await until(async () => {
            const observed = await widget.evaluate('window.directions');
            return observed.includes('right') && observed.at(-1) === 'still' && observed;
        }, 'Native drag ended', 6000);
        assert.ok(directions.indexOf('left') < directions.indexOf('right') && directions.includes('left'), directions);
        assert.notEqual(nativeWindow(app, 'Vera Widget').x, widgetBefore.x);
        assert.notEqual(nativeWindow(app, 'Vera')?.visible, true, 'Dragging does not open chat');
        await widget.command('Input.dispatchMouseEvent', {type: 'mouseMoved', x: 56, y: 160});
        await until(() => widget.evaluate(`getComputedStyle(document.querySelector('.mini-dock-buttons')).opacity === '1'`),
            'Dock expands even before chat is initialized');
        for (const type of ['mousePressed','mouseReleased']) {
            await widget.command('Input.dispatchMouseEvent', {type, button:'left', clickCount:1, x:38, y:159});
        }
        const chat = await app.view('chat');
        await until(() => chat.evaluate(`!!document.querySelector('.vera-workspace-composer')`), 'New chat opens from the dock at autostart');
        assert.equal(nativeWindow(app, 'Vera')?.visible, true);
    } finally {
        await app.stop();
    }
});

test('mini starts activities on idle, stops for work and remembers the autonomy setting', { timeout: 65000 }, async () => {
    const script = backend + `
        const set = window.setTimeout.bind(window);
        const clear = window.clearTimeout.bind(window);
        const idleTimers = new Map();
        window.setTimeout = (handler, delay, ...args) => {
            const kind = delay >= 26000 && delay < 35000 ? 'activity' : delay === 50000 ? 'yawn' : delay === 60000 ? 'sleep' : '';
            if (!location.hash.endsWith('/widget') || !kind) return set(handler, delay, ...args);
            const id = set(() => {}, 65000);
            idleTimers.set(id, { kind, delay, tick: () => handler(...args) });
            return id;
        };
        window.clearTimeout = id => { idleTimers.delete(id); clear(id); };
        window.miniTimers = () => [...idleTimers].map(([id, value]) => ({ id, kind: value.kind, delay: value.delay }));
        window.hasMiniTimer = () => idleTimers.size > 0;
        window.fireMiniTimer = (kind, choice = .6) => {
            const timer = [...idleTimers].find(([, value]) => value.kind === kind);
            if (!timer) throw new Error('No timer: ' + kind);
            const [id, { tick }] = timer;
            window.clearTimeout(id);
            const random = Math.random;
            Math.random = () => choice;
            try { tick(); } finally { Math.random = random; }
        };
        window.miniHover = enter => document.querySelector('.mini-button').dispatchEvent(new PointerEvent(enter ? 'pointerover' : 'pointerout', { bubbles:true, pointerType:'mouse', relatedTarget:null }));
        window.miniPose = pose => agent.widget({ pose, deadline: null, micActive: false, ready: true });
    `;
    let app = await desktop(script);
    try {
        const widget = await app.view('widget');
        const chat = await app.view('chat');
        await widget.command('Emulation.setEmulatedMedia', {
            features: [{ name: 'prefers-reduced-motion', value: 'no-preference' }],
        });
        const mini = `document.querySelector('.vera-widget').dataset`;
        const home = nativeWindow(app, 'Vera Widget');
        const timers = () => widget.evaluate('window.miniTimers()');
        const ready = () => until(async () => (await timers()).length === 3, 'A complete quiet interval');
        await ready();
        const scheduled = await timers();
        assert.deepEqual(scheduled.map(t=>t.kind), ['activity','yawn','sleep']);
        assert.ok(scheduled[0].delay >= 26000 && scheduled[0].delay < 35000);
        assert.deepEqual(scheduled.slice(1).map(t=>t.delay), [50000,60000]);
        await widget.evaluate("window.fireMiniTimer('activity', .6)");
        await until(() => widget.evaluate(`${mini}.motion === 'jump'`), 'Mini can jump on its own');
        await until(() => widget.evaluate(`${mini}.motion === 'still'`), 'Jump finishes');
        assert.deepEqual(await timers(), scheduled.slice(1), 'Autonomous movement never restarts the sleep clock');
        await widget.evaluate("window.fireMiniTimer('yawn')");
        await until(() => widget.evaluate(`${mini}.motion === 'yawn'`), 'Yawn starts at 50 seconds');
        await until(() => widget.evaluate(`${mini}.motion === 'still'`), 'Yawn finishes');
        assert.deepEqual(await timers(), scheduled.slice(2), 'Sleep deadline survives the yawn');
        await widget.evaluate("window.fireMiniTimer('sleep')");
        await until(() => widget.evaluate(`${mini}.motion === 'rest'`), 'Sleep starts at 60 seconds');
        await new Promise(resolve=>setTimeout(resolve,8500));
        assert.equal(await widget.evaluate(`${mini}.motion`),'rest','Sleep outlasts the old 6.6-second timeout');
        assert.equal(await widget.evaluate(`getComputedStyle(document.querySelector('.mini-sleep-z')).display`),'block');
        assert.deepEqual(await timers(), [], 'No roaming, polling or automatic wake timer during sleep');
        await widget.evaluate('window.miniHover(true)');
        await until(() => widget.evaluate(`${mini}.motion !== 'rest' && getComputedStyle(document.querySelector('.mini-sleep-z')).display === 'none'`),'Hover wakes the mini');
        assert.deepEqual(await timers(), []);
        await widget.evaluate('window.miniHover(false)');
        await ready();
        assert.ok((await timers()).every(t=>!scheduled.some(old=>old.id===t.id)), 'Leaving hover starts a fresh minute');
        await widget.evaluate("window.fireMiniTimer('yawn')");
        await until(() => widget.evaluate(`${mini}.motion === 'yawn'`),'Second yawn');
        await widget.evaluate("window.miniPose('thinking')");
        await until(() => widget.evaluate(`${mini}.pose === 'thinking' && ${mini}.motion === 'still'`), 'A task interrupts the yawn');
        assert.match(await widget.evaluate(`getComputedStyle(document.querySelector('.mini-sprite'), '::after').backgroundImage`), /vera-mini-glasses/);
        assert.deepEqual(await timers(),[]);
        await widget.evaluate("window.miniPose('idle')");
        await ready();
        await widget.evaluate("window.fireMiniTimer('sleep')");
        await until(() => widget.evaluate(`${mini}.motion === 'rest'`), 'Mini sleeps again');
        await widget.evaluate("window.miniPose('listening')");
        await until(() => widget.evaluate(`${mini}.pose === 'listening' && ${mini}.motion === 'still'`), 'Listening wakes the mini');
        assert.deepEqual(await timers(),[]);
        await widget.evaluate("window.miniPose('idle')");
        await ready();

        await chat.evaluate(`document.querySelector('button[title="Настройки"]').click()`);
        await until(() => chat.evaluate(`!!document.querySelector('#settings-general button[role="switch"]')`), 'General settings loaded');
        await chat.evaluate(`document.querySelector('.settings-nav-item[data-section=general]').click()`);
        const control = `[...document.querySelectorAll('#settings-general button[role="switch"]')]
            .find(button => button.textContent.includes('Самостоятельные занятия мини-Веры'))`;
        await until(() => chat.evaluate(`${control}?.getAttribute('aria-checked') === 'true'`), 'Autonomy switch on');
        await until(() => widget.evaluate('window.hasMiniTimer()'), 'Next autonomous activity scheduled');
        await widget.evaluate("window.fireMiniTimer('activity', .1)");
        await until(() => widget.evaluate(`['left','right'].includes(${mini}.motion)`), 'Mini runs without a click');
        const running = nativeWindow(app, 'Vera Widget');
        assert.notEqual(running.x, home.x);
        await chat.evaluate(`${control}.click()`);
        await until(() => widget.evaluate(`${mini}.autonomy === 'false' && ${mini}.motion === 'still'`), 'Turning off autonomy interrupts the run');
        assert.equal(nativeWindow(app, 'Vera Widget').x, home.x);
        assert.equal(await widget.evaluate('window.hasMiniTimer()'), false);
        const directory = app.directory;
        const saved = JSON.parse(await fs.readFile(path.join(directory, 'profile/widget-preferences.json'), 'utf8'));
        assert.deepEqual(saved, { widgetVisible: true, widgetAutonomy: false, widgetSeated: false });
        await app.stop();
        app = await desktop(script, { directory });
        const restored = await app.view('widget');
        await until(() => restored.evaluate(`!!document.querySelector('.mini-cell')`), 'Restored widget loaded');
        assert.equal(await restored.evaluate(`window.veraDesktop.invoke('get-widget-autonomy')`), false);
        assert.equal(await restored.evaluate('window.hasMiniTimer()'), false);
    } finally {
        await app.stop();
    }
});

test('image attachments open full-window before and after sending', { timeout: 65000 }, () => renderer(`
    window.__attachment = { commands: [], uploads: [] };
    window.__attachment.commands = agent.actions;
    const session = { id: 'preview-fixture', title: 'Вложение', source: 'chat', created_at: 1, updated_at: 1 };
    let sessionCreated = false;
    agent.session = action => {
        if (action.type === 'create') sessionCreated = true;
        return { session, sessions: sessionCreated ? [session] : [], messages: [], has_more: false };
    };
    agent.upload = (bytes, headers) => {
        const name = new TextDecoder().decode(Uint8Array.from(atob(headers.get('x-vera-name')), c => c.charCodeAt(0)));
        window.__attachment.uploads.push({ name, hasMode: headers.has('x-vera-image-mode') });
        return { kind: 'image', attachment_id: 'image-id', image_preview_data_url: window.__attachment.preview };
    };
    agent.profile.attachment_preview = () => ({image_data_url: window.__attachment.preview});
    window.__attachment.paste = async () => {
        const canvas = document.createElement('canvas');
        canvas.width = 800;
        canvas.height = 1200;
        const ctx = canvas.getContext('2d');
        ctx.fillStyle = '#227d86';
        ctx.fillRect(0, 0, canvas.width, canvas.height);
        window.__attachment.preview = canvas.toDataURL();
        const blob = await new Promise(resolve => canvas.toBlob(resolve));
        const transfer = new DataTransfer();
        transfer.items.add(new File([blob], 'Снимок.png', { type: 'image/png' }));
        window.dispatchEvent(new ClipboardEvent('paste', { clipboardData: transfer, cancelable: true }));
        return true;
    };
`, async (chat, _app, widget) => {
    const run = chat.evaluate;
    const check = (expression, message) => until(() => run(expression), message);
    const thumb = '.composer-image-open';
    const viewer = `document.querySelector('.image-preview-overlay')`;
    async function clickAt(x, y) {
        for (const type of ['mousePressed', 'mouseReleased']) {
            await chat.command('Input.dispatchMouseEvent', { type, button: 'left', clickCount: 1, x, y });
        }
    }
    async function click(selector) {
        const element = `document.querySelector(${JSON.stringify(selector)})`;
        await run(`${element}.scrollIntoView({ block: 'nearest', behavior: 'instant' }); true`);
        const point = await run(`(() => {
            const button = ${element};
            const rect = button.getBoundingClientRect();
            const x = rect.x + rect.width / 2, y = rect.y + rect.height / 2;
            return { x, y, hit: button.contains(document.elementFromPoint(x, y)) };
        })()`);
        assert.ok(point.hit, `Pointer can reach ${selector}`);
        await clickAt(point.x, point.y);
    }
    await check(`Boolean(document.querySelector('.vera-workspace-composer'))`, 'Composer rendered');
    await run(`window.__attachment.paste()`);
    await check(`document.querySelector('${thumb} img')?.naturalWidth === 800`, 'Draft thumbnail shows the uploaded image');
    assert.equal(await run(`Boolean(document.querySelector('${thumb}').closest('form'))`), true);
    assert.equal(await run(`Boolean(document.querySelector('.attachment-preview-wrap, [aria-label="Обработка прикреплённого изображения"]'))`), false);

    await click(thumb);
    await check(`${viewer}?.matches(':modal') && ${viewer}.querySelector('img')?.naturalWidth === 800`, 'Draft opens in a native modal');
    const bounds = await run(`(() => {
        const dialog = ${viewer};
        const image = dialog.querySelector('img').getBoundingClientRect();
        const rect = dialog.getBoundingClientRect();
        return { width: rect.width, height: rect.height, innerWidth, innerHeight, imageRatio: image.width / image.height,
            imageHeight: image.height, controls: dialog.querySelectorAll('button').length };
    })()`);
    assert.equal(bounds.width, bounds.innerWidth);
    assert.equal(bounds.height, bounds.innerHeight);
    assert.ok(bounds.imageHeight > bounds.height * 0.8 && bounds.imageHeight <= bounds.height);
    assert.ok(Math.abs(bounds.imageRatio - 2 / 3) < 0.01);
    assert.equal(bounds.controls, 1);
    await chat.command('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
    await chat.command('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
    await check(`!${viewer} && document.activeElement?.matches('${thumb}')`, 'Escape closes the preview and restores focus');

    await widget.evaluate(`window.veraDesktop.send('theme-updated', 'daylight'); true`);
    await check(`document.documentElement.dataset.veraTheme === 'daylight'`, 'Light theme is active');
    await chat.command('Emulation.setDeviceMetricsOverride', { width: 680, height: 620, deviceScaleFactor: 1, mobile: false });
    await check(`innerWidth === 680 && innerHeight === 620`, 'Narrow viewport is active');
    await run(`document.querySelector('${thumb}').click(); true`);
    await check(`${viewer}?.getBoundingClientRect().width === 680 && ${viewer}.getBoundingClientRect().height === 620`, 'Preview fills the narrow viewport');
    await run(`${viewer}.querySelector('button').click(); true`);
    await chat.command('Emulation.clearDeviceMetricsOverride');
    await check(`innerWidth === ${bounds.innerWidth} && !${viewer}`, 'Desktop viewport is restored');
    await click('.composer-image-remove');
    await check(`!document.querySelector('${thumb}') && document.activeElement?.matches('.vera-workspace-composer-input')`, 'Removing the image returns focus to the composer');
    await run(`window.__attachment.paste()`);
    await check(`Boolean(document.querySelector('${thumb} img')?.complete)`, 'Attachment can be pasted again');
    await run(`document.querySelector('.vera-workspace-composer').dispatchEvent(new Event('submit',{bubbles:true,cancelable:true})); true`);
    await check(`window.__attachment.commands.some(item => item.attachment_id === 'image-id')`, 'Selected image was sent');
    assert.deepEqual(await run(`window.__attachment.uploads`), [{ name: 'Снимок.png', hasMode: false }]);
    await check(`document.querySelector('.user-message-image-button img')?.naturalWidth === 800 && !document.querySelector('${thumb}')`, 'Sent image appears in history');
    await click('.user-message-image-button');
    await check(`${viewer}?.querySelector('img')?.src.startsWith('data:image/png')`, 'Sent image uses the same viewer');
    await clickAt(24, Math.round(bounds.height / 2));
    await check(`!${viewer}`, 'Clicking the backdrop closes the viewer');
}));

test('Disabled mini releases WebView2 after grace period and can reopen', { timeout: 75000 }, async () => {
    const app = await desktop(backend);
    try {
        const chat = await app.view('chat');
        const mini = await app.view('widget');
        const toggle = visible => chat.evaluate(`window.veraDesktop.invoke('set-widget-visibility', ${visible})`);
        await mini.evaluate('window.retained = true');
        await toggle(false);
        await toggle(true);
        assert.equal(await mini.evaluate('window.retained'), true);
        await toggle(false);
        await new Promise(resolve => setTimeout(resolve, 32000));
        assert.ok(!nativeWindow(app, 'Vera Widget'));
        await toggle(true);
        const fresh = await app.view('widget');
        assert.equal(await fresh.evaluate('Boolean(window.retained)'), false);
        assert.equal(nativeWindow(app, 'Vera Widget')?.visible, true);
    } finally {
        await app.stop();
    }
});

test('Windows autostart leaves the chat closed until requested', { timeout: 65000 }, async () => {
    const app = await desktop(backend, { args: ['--autostart'] });
    try {
        const widget = await app.view('widget');
        assert.equal(nativeWindow(app, 'Vera Widget')?.visible, true);
        assert.notEqual(nativeWindow(app, 'Vera')?.visible, true);
        await widget.evaluate(`window.veraDesktop.send('toggle-chat'); true`);
        const chat = await app.view('chat');
        await until(() => chat.evaluate(`Boolean(document.querySelector('.vera-workspace-composer-input'))`), 'chat opens on request');
        assert.equal(nativeWindow(app, 'Vera')?.visible, true);
    } finally {
        await app.stop();
    }
});

test('local model resource settings and text-only mode are sent to the backend', { timeout: 65000 }, () =>
    renderer(`${backend}
        agent.profile.config = () => ({ model: { device: 'none' } });
        agent.profile.update_model = action => {
            window.savedResourceSettings = action;
            return { restart_required: true, config: agent.profile.config() };
        };
    `, async (chat) => {
        const run = chat.evaluate;
        await until(() => run(`Boolean(document.querySelector('.vera-workspace-composer-wrap'))`), 'chat ready');
        await run(`document.querySelector('button[title="Настройки"]').click(); true`);
        const navigate = async section => {
            const row = "document.querySelector("+JSON.stringify(".settings-nav-item[data-section="+section+"]")+")";
            await until(() => run(`Boolean(${row})`), 'Settings page available');
            await run(`${row}.click(); true`);
            await until(() => run(`Boolean(document.querySelector('#settings-${section}.active'))`), 'Settings section active');
        };
        const device = `document.querySelector('#settings-model input[placeholder="auto, none, Vulkan1"]')`;
        const engine = `document.querySelector('[aria-label="Движок модели"]')`;
        await until(() => run(`${engine}?.textContent.includes('CPU')`), 'saved device loaded');
        await navigate('model');
        await run(`${engine}.closest('details').open = true; ${engine}.scrollIntoView({block:'nearest'}); ${engine}.click(); true`);
        await until(() => run(`Boolean([...document.querySelectorAll('[role="option"]')].find(item => item.textContent.includes('Вручную')))`), 'Model engine options');
        await run(`Array.from(document.querySelectorAll('[role="option"]')).find(item => item.textContent.includes('Вручную')).click(); true`);
        await until(() => run(`!!${device}`), 'manual device field');
        await run(`(() => {
            const input = ${device};
            input.closest('details').open = true;
            input.focus();
            Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, 'Vulkan1');
            input.dispatchEvent(new Event('input', {bubbles: true}));
            input.blur();
            return true;
        })()`);
        await until(() => run(`['idle','saved'].includes(document.querySelector('[data-settings-save-state]')?.dataset.settingsSaveState)`), 'Resource edit saved before opening another control');
        await run(`(() => {const kv=document.querySelector('[aria-label="Точность KV-кэша модели"]');kv.scrollIntoView({block:'center'});kv.focus({preventScroll:true});return new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(()=>resolve(true))));})()`);
        await chat.command('Input.dispatchKeyEvent',{type:'keyDown',key:'Enter',code:'Enter',windowsVirtualKeyCode:13});
        await chat.command('Input.dispatchKeyEvent',{type:'keyUp',key:'Enter',code:'Enter',windowsVirtualKeyCode:13});
        await until(() => run(`document.querySelector('[aria-label="Точность KV-кэша модели"]')?.getAttribute('aria-expanded')==='true' && Boolean([...document.querySelectorAll('[role="option"]')].find(item => item.textContent.includes('KV-кэш Q8')))`), 'KV cache options');
        await run(`Array.from(document.querySelectorAll('[role="option"]')).find(item => item.textContent.includes('KV-кэш Q8')).click(); true`);
        await navigate('voice');
        const voice = `document.querySelector('#settings-voice button[role="switch"]')`;
        assert.equal(await run(`${voice}.getAttribute('aria-checked')`), 'true');
        await run(`${voice}.click(); true`);
        const settings = await until(() => run(`window.savedResourceSettings?.voice?.enabled === false ? window.savedResourceSettings : null`), 'all resource settings auto-saved');
        assert.equal(settings.patch.device, 'Vulkan1');
        assert.equal(settings.patch.kv_cache, 'q8_0');
        assert.equal(settings.voice.enabled, false);
    }));

test('memory map lays out saved data, keeps zoom anchored and opens entry cards', { timeout: 65000 }, () => renderer(`${backend}
    const memoryFixture = {
        profile: { имя: 'Мира', город: 'Нижний Новгород' }, categories: ['project', 'preference', 'fact'],
        facts: [
            { id: 'vera', text: 'Общая ширина рабочей панели Vera', category: 'project', pinned: true, source: 'user', timestamp: 1770000000 },
            { id: 'laptop', text: 'Экономить память на ноутбуках', category: 'project' },
            { id: 'keyboard', text: 'Управление с клавиатуры', category: 'preference' },
            { id: 'graph', text: 'Связи на карте памяти', category: 'fact' },
        ],
    };
    window.__memoryMapTest = { empty: false, writes: [] };
    agent.profile.memory = ({ operation }) => {
        if (operation.action !== 'read') window.__memoryMapTest.writes.push(operation);
        return window.__memoryMapTest.empty ? { profile: {}, facts: [], categories: [] } : memoryFixture;
    };
`, async (chat, _app, widget) => {
    const run = chat.evaluate;
    const check = (expression, message) => until(() => run(expression), message);
    const viewport = `document.querySelector('.memory-map-viewport')`;
    const details = `document.querySelector('.memory-map-details')`;
    const layer = `document.querySelector('.memory-map-layer')`;
    const camera = () => run(`(() => {
        const matrix = new DOMMatrixReadOnly(getComputedStyle(${layer}).transform);
        return { x: matrix.e, y: matrix.f, scale: matrix.a };
    })()`);
    const openMemory = async () => {
        await run(`document.querySelector('button[title="Настройки"]').click(); true`);
        await check(`!!document.querySelector('.settings-nav-item[data-section=memory]')`, 'Memory settings navigation is present');
        await run(`document.querySelector('.settings-nav-item[data-section=memory]').click(); true`);
    };
    const pointer = (type, x, y, extra = {}) => chat.command('Input.dispatchMouseEvent', { type, x, y, ...extra });
    const press = async (key, code, windowsVirtualKeyCode) => {
        for (const type of ['keyDown', 'keyUp']) await chat.command('Input.dispatchKeyEvent', { type, key, code, windowsVirtualKeyCode });
    };

    await check(`Boolean(document.querySelector('.vera-workspace-composer'))`, 'Chat is ready');
    await openMemory();
    await check(`Boolean(${layer}?.style.transform) && ${details}?.textContent.includes('Мира')`, 'The map opens with the saved profile');
    const geometry = await run(`(() => {
        const nodes = [...document.querySelectorAll('.memory-map-node')].map(button => button.getBoundingClientRect());
        const lines = [...document.querySelectorAll('.memory-map-edges line')];
        const box = ${viewport}.getBoundingClientRect();
        return {
            nodes: nodes.length,
            edges: lines.length,
            overlaps: nodes.some((a, index) => nodes.slice(index + 1).some(b => a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top)),
            fitted: nodes.every(node => node.left >= box.left && node.right <= box.right && node.top >= box.top && node.bottom <= box.bottom),
            headingsFit: [...document.querySelectorAll('.memory-map-node.root span, .memory-map-node.branch span')]
                .every(label => label.scrollWidth <= label.clientWidth),
        };
    })()`);
    assert.deepEqual(geometry, { nodes: 8, edges: 7, overlaps: false, fitted: true, headingsFit: true });
    assert.equal(await run(`(() => {
        const box = document.querySelector('.memory-map-viewport').getBoundingClientRect();
        const root = document.querySelector('.memory-map-node.root').getBoundingClientRect();
        return Math.abs(root.x+root.width/2-box.x-box.width/2)<1.5 && Math.abs(root.y+root.height/2-box.y-box.height/2)<1.5;
    })()`), true, 'Profile is centered even in a mixed graph');
    const fact = await run(`(() => {
        const button = ${layer}.querySelector('[title="Общая ширина рабочей панели Vera"]');
        const rect = button.getBoundingClientRect();
        return { x: rect.x + rect.width / 2, y: rect.y + rect.height / 2 };
    })()`);
    await pointer('mousePressed', fact.x, fact.y, { button: 'left', clickCount: 1 });
    await pointer('mouseReleased', fact.x, fact.y, { button: 'left', clickCount: 1 });
    await check(`${details}.textContent.includes('Общая ширина рабочей панели Vera') && ${details}.textContent.includes('Закреплено')`, 'Clicking a fact shows its full text and saved metadata');
    assert.equal(await run(`document.querySelectorAll('.memory-map-edges .active').length`), 1);

    // Opening details resizes the graph. Measure after ResizeObserver has fitted it.
    await run('new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve(true))))');
    const initial = await camera();
    const anchor = await run(`(() => {
        const rect = ${viewport}.getBoundingClientRect();
        return { screenX: rect.x + rect.width / 3, screenY: rect.y + rect.height / 3, x: rect.width / 3, y: rect.height / 3 };
    })()`);
    await pointer('mouseWheel', anchor.screenX, anchor.screenY, { deltaX: 0, deltaY: -180 });
    const zoomed = await until(async () => { const view = await camera(); return view.scale > initial.scale && view; }, 'Mousewheel zooms the map');
    assert.ok(Math.abs((anchor.x - initial.x) / initial.scale - (anchor.x - zoomed.x) / zoomed.scale) < 1);
    assert.ok(Math.abs((anchor.y - initial.y) / initial.scale - (anchor.y - zoomed.y) / zoomed.scale) < 1);

    const { x, y } = await run(`(() => { const rect = ${viewport}.getBoundingClientRect(); return { x: rect.x + 26, y: rect.y + 26 }; })()`);
    await pointer('mousePressed', x, y, { button: 'left', clickCount: 1 });
    await pointer('mouseMoved', x + 36, y + 22, { button: 'left', buttons: 1 });
    await pointer('mouseReleased', x + 36, y + 22, { button: 'left', clickCount: 1 });
    const panned = await camera();
    assert.ok(Math.abs(panned.x - zoomed.x - 36) < 1 && Math.abs(panned.y - zoomed.y - 22) < 1);
    await press('0', 'Digit0', 48);
    assert.deepEqual(await camera(), initial);

    await widget.evaluate(`window.veraDesktop.send('theme-updated', 'daylight'); true`);
    await check(`document.documentElement.dataset.veraTheme === 'daylight'`, 'Light theme is active');
    await chat.command('Emulation.setDeviceMetricsOverride', { width: 690, height: 680, deviceScaleFactor: 1, mobile: false });
    const narrow = await until(async () => {
        const view = await camera();
        return await run(`innerWidth === 690`) && view.scale < initial.scale && view;
    }, 'The map fits the narrow viewport');
    if(process.env.VERA_GRAPH_PREVIEW==='1'){
        const shot=await chat.command('Page.captureScreenshot',{format:'png'});
        await fs.writeFile(path.resolve(__dirname,'../../build/graph-narrow.png'),Buffer.from(shot.data,'base64'));
    }
    await run(`document.querySelector('[aria-label="Увеличить масштаб"]').click(); true`);
    assert.ok((await camera()).scale > narrow.scale);
    await run(`document.querySelector('[aria-label="Показать всю карту"]').click(); true`);
    assert.deepEqual(await camera(), narrow);
    await run(`document.querySelector('.memory-view-switch button:last-child').click(); true`);
    assert.equal(await run(`Boolean(document.querySelector('.memory-profile-input')) && Boolean(document.querySelector('.memory-fact')) && !${viewport}`), true);
    assert.deepEqual(await run(`window.__memoryMapTest.writes`), []);
    await run(`window.__memoryMapTest.empty = true; document.querySelector('.settings-close-button').click(); true`);
    await check(`!document.querySelector('.settings-close-button')`, 'Settings close');
    await openMemory();
    await run(`document.querySelector('.memory-view-switch button:first-child').click(); true`);
    await check(`${details}?.textContent.includes('Обо мне') && !document.querySelector('.memory-map').textContent.includes('Память пока пуста')`, 'An empty map shows the profile without a caption');
    assert.equal(await run(`document.querySelectorAll('.memory-map-node').length`), 1);
    assert.equal(await run(`document.querySelector('.memory-map-details').textContent.trim()`), 'Обо мне');
    assert.equal(await run(`document.querySelectorAll('.memory-map .mg-empty').length`), 0);
    if(process.env.VERA_GRAPH_PREVIEW==='1'){
        const shot=await chat.command('Page.captureScreenshot',{format:'png'});
        await fs.writeFile(path.resolve(__dirname,'../../build/graph-empty.png'),Buffer.from(shot.data,'base64'));
    }
}));

test('memory map explores shared words and filters without writing', { timeout: 50000 }, () => renderer(`${backend}
    const subjects = ['Орион', 'Сириус', 'Сатурн', 'Арктур', 'Меркурий', 'Каллисто'];
    const facts = Array.from({ length: 30 }, (_, i) => ({
        id: 'm'+i, category: ['project','fact','preference','identity','contact'][i%5],
        pinned: i===0, text: subjects[i%6] + ' · ' + ['телескоп','обсерватория','снимки','экспедиция','каталог'][Math.floor(i/6)]
    }));
    agent.profile.memory = () => ({profile:{имя:'Мира',город:'Пермь'},categories:[],facts});
`, async chat => {
    const run=chat.evaluate;
    const view=async name=>{
        if(process.env.VERA_GRAPH_PREVIEW==='1'){
            await new Promise(resolve=>setTimeout(resolve,300));
            const shot=await chat.command('Page.captureScreenshot',{format:'png'});
            await fs.writeFile(path.resolve(__dirname,'../../build/graph-'+name+'.png'),Buffer.from(shot.data,'base64'));
        }
    };
    const click=selector=>run(`document.querySelector('${selector}').click();true`);
    const wait=expression=>until(()=>run(expression),expression);
    await wait('!!document.querySelector(".vera-workspace-composer")');
    await click('button[title="Настройки"]');
    await wait('!!document.querySelector(".settings-nav-item")');
    await run(`document.querySelector('.settings-nav-item[data-section=memory]').click();true`);
    await wait("!!document.querySelector('.memory-map-edges line[stroke-dasharray]')");
    await view('inline');
    await click('[title="Развернуть граф"]');
    await wait("!!document.querySelector('.memory-map:modal .mg-settings')");
    await view('full');
    await run('new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve(true))))');
    const nodePos=()=>run(`(() => {
        const rect=document.querySelector('.memory-map-node.entry').getBoundingClientRect();
        return {x:rect.left+rect.width/2,y:rect.top+rect.height/2};
    })()`);
    const original=await nodePos();
    for(const [type, dx] of [['mousePressed',0],['mouseMoved',24],['mouseReleased',24]]){
        await chat.command('Input.dispatchMouseEvent',{ type, x:original.x+dx, y:original.y, button:'left', buttons:type==='mouseReleased'?0:1, clickCount:1 });
    }
    await until(async()=>Math.abs((await nodePos()).x-original.x-24)<1,'A dragged node follows the pointer');
    await click('.mg-toggle');
    await wait("document.querySelectorAll('.memory-map-node.entry').length===1");
    await click('.memory-map-node.entry');
    await wait("document.querySelector('.memory-map-details').textContent.includes('Закреплено')");
    await click('[title="Сбросить параметры"]');
    await run(`(() => {const el=document.querySelector('.mg-search input'); el.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(el,'Орион'); el.dispatchEvent(new Event('input',{bubbles:true}));return true;})()`);
    await wait("document.querySelectorAll('.memory-map-node.entry').length===5");
    await click('.memory-map-node.entry');
    await wait("document.querySelector('.memory-map-details').textContent.includes('«орион»')");
    await click('.mg-group:first-of-type button');
    await wait("document.querySelectorAll('.memory-map-node.entry').length===4");
    await click('[title="Очистить поиск"]');
    await chat.command('Input.dispatchKeyEvent',{type:'keyDown',key:'Escape',code:'Escape',windowsVirtualKeyCode:27});
    await chat.command('Input.dispatchKeyEvent',{type:'keyUp',key:'Escape',code:'Escape',windowsVirtualKeyCode:27});
    await wait("!!document.querySelector('.memory-map[open]:not(:modal)')");
}));

test('workspace context menu creates files in the chosen directory without overwriting', { timeout: 65000 }, () => renderer(backend, async (chat, app, widget) => {
    const run = chat.evaluate;
    const check = (expression, message) => until(() => run(expression), message);
    const root = path.join(app.directory, 'workspace');
    const nested = path.join(root, 'subfolder');
    const tree = '.workspace-tree';
    const menu = '.workspace-file-context-menu';
    const dialog = '.workspace-file-name-dialog';
    await fs.mkdir(root);
    await chat.command('Emulation.setDeviceMetricsOverride', { width: 980, height: 640, deviceScaleFactor: 1, mobile: false });
    await check(`!!document.querySelector('.vera-workspace-composer')`, 'Chat ready');
    await run(`localStorage.setItem('vera_workspace_directory', ${JSON.stringify(root)});
        window.dispatchEvent(new Event('vera-workspace-directory-changed'));
        document.querySelector('button[title="Показать рабочую панель"]').click(); true`);
    await check(`document.querySelector('.workspace-panel-heading strong')?.textContent === 'workspace'`, 'Empty workspace selected');

    async function rightClick(selector, bottomRight = false) {
        const point = await clickPoint(chat, selector, { bottomRight });
        await chat.command('Input.dispatchMouseEvent', { type: 'mousePressed', button: 'right', buttons: 2, clickCount: 1, ...point });
        await chat.command('Input.dispatchMouseEvent', { type: 'mouseReleased', button: 'right', buttons: 0, clickCount: 1, ...point });
        await check(`document.querySelector('${menu} [role="menuitem"]')?.textContent.includes('Создать файл')`, 'Vera context menu opened');
        assert.ok(await run(`(() => {
            const rect = document.querySelector('${menu}').getBoundingClientRect();
            return rect.left >= 0 && rect.top >= 0 && rect.right <= innerWidth && rect.bottom <= innerHeight;
        })()`), 'Menu fits the window');
    }

    async function openNameDialog(directory) {
        await run(`document.querySelector('${menu} [role="menuitem"]').click(); true`);
        await check(`document.querySelector('${dialog}')?.open`, 'File name dialog opened');
        assert.equal(await run(`document.querySelector('.workspace-file-target').title`), directory);
        assert.ok(await run(`document.activeElement?.matches('${dialog} input')`), 'File name receives focus');
    }

    async function enterName(name) {
        await run(`document.querySelector('${dialog} input').select(); true`);
        await chat.command('Input.insertText', { text: name });
        await run(`document.querySelector('${dialog} button[type="submit"]').click(); true`);
    }

    async function escape() {
        await chat.command('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
        await chat.command('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
    }

    await widget.evaluate(`window.veraDesktop.send('theme-updated', 'sakura'); true`);
    await check(`document.documentElement.dataset.veraTheme === 'sakura'`, 'Light theme applied');
    await rightClick(tree, true);
    await openNameDialog(root);
    await enterName('Пример.txt');
    await check(`!document.querySelector('${dialog}') && document.querySelector('${tree}').textContent.includes('Пример.txt')`, 'Created file appears immediately');
    assert.equal((await fs.stat(path.join(root, 'Пример.txt'))).size, 0);

    await fs.writeFile(path.join(root, 'Пример.txt'), 'existing data');
    await fs.mkdir(nested);
    await run(`document.querySelector('.workspace-heading-actions button[title="Обновить"]').click(); true`);
    await check(`document.querySelector('${tree} .is-directory')?.textContent.includes('subfolder')`, 'Nested folder appears');
    await widget.evaluate(`window.veraDesktop.send('theme-updated', 'obsidian'); true`);
    await check(`document.documentElement.dataset.veraTheme === 'obsidian'`, 'Dark theme applied');
    await rightClick(tree, true);
    await openNameDialog(root);
    await enterName('Пример.txt');
    await check(`document.querySelector('${dialog} [role="alert"]')?.textContent.includes('существует')`, 'Duplicate is reported');
    assert.equal(await fs.readFile(path.join(root, 'Пример.txt'), 'utf8'), 'existing data');
    await enterName('../outside.txt');
    await check(`document.querySelector('${dialog} [role="alert"]')?.textContent.includes('имя файла')`, 'Path input is rejected');
    await assert.rejects(fs.access(path.join(app.directory, 'outside.txt')), { code: 'ENOENT' });
    await escape();
    await check(`!document.querySelector('${dialog}')`, 'Escape closes the dialog');

    await rightClick(`${tree} .is-directory`);
    await openNameDialog(nested);
    await enterName('index.html');
    await check(`!document.querySelector('${dialog}') && document.querySelector('${tree}').textContent.includes('index.html')`, 'New child appears in expanded folder');
    assert.equal((await fs.stat(path.join(nested, 'index.html'))).size, 0);
    await rightClick(`${tree} button[title$="index.html"]`);
    await openNameDialog(nested);
    await enterName('style.css');
    await check(`!document.querySelector('${dialog}') && document.querySelector('${tree}').textContent.includes('style.css')`, 'File context menu creates a sibling');
    assert.equal((await fs.stat(path.join(nested, 'style.css'))).size, 0);

    await rightClick(tree, true);
    await escape();
    await check(`!document.querySelector('${menu}')`, 'Escape closes menu');
    await run(`document.querySelector('${tree} .is-directory').focus(); true`);
    await chat.command('Input.dispatchKeyEvent', { type: 'keyDown', key: 'F10', code: 'F10', modifiers: 8, windowsVirtualKeyCode: 121 });
    await chat.command('Input.dispatchKeyEvent', { type: 'keyUp', key: 'F10', code: 'F10', modifiers: 8, windowsVirtualKeyCode: 121 });
    await check(`!!document.querySelector('${menu}')`, 'Keyboard opens folder menu');
    await escape();
    await check(`!document.querySelector('${menu}') && document.activeElement?.matches('${tree} .is-directory')`, 'Keyboard focus returns to folder');
    await run(`document.querySelector('.workspace-heading-actions button[title="Создать файл"]').click(); true`);
    await check(`document.querySelector('${dialog}')?.open`, 'Toolbar opens the same dialog');
    await escape();
    await check(`!document.querySelector('${dialog}')`, 'Toolbar dialog canceled');
    for(let start=0;start<410;start+=10) {
        await Promise.all(Array.from({length:10},(_,i)=>fs.writeFile(path.join(root,'item-'+String(start+i).padStart(4,'0')+'.txt'),'')));
    }
    await run('window.dispatchEvent(new Event("vera-workspace-files-changed"));true');
    await check('!!document.querySelector(".workspace-page-next")','Large directory has a second page');
    const pageNames='Array.from(document.querySelectorAll(".workspace-tree .workspace-tree-row:not(.workspace-parent-row) .workspace-tree-name"),n=>n.textContent)';
    const firstPage=await run(pageNames);
    assert.equal(firstPage.length,200);
    assert.equal(firstPage[0],'subfolder');
    await run('document.querySelector(".workspace-page-next").click();true');
    await check('!!document.querySelector(".workspace-page-prev")','Move forward in global order');
    const secondPage=await run(pageNames);
    assert.equal(secondPage.length,200);
    assert.equal(new Set([...firstPage,...secondPage]).size,400);
    await run('document.querySelector(".workspace-page-prev").click();true');
    await check('!document.querySelector(".workspace-page-prev")','Back to the first page');
    assert.deepEqual(await run(pageNames),firstPage);
    await run(`document.querySelector('.workspace-heading-actions button[title="Создать файл"]').click(); true`);
    await check(`document.querySelector('${dialog}')?.open`, 'Create after partial load');
    await enterName('zzzz-created.txt');
    await check('document.querySelector(".workspace-tree").textContent.includes("zzzz-created.txt")','New file is visible beyond first page');
    assert.equal((await fs.stat(path.join(root,'zzzz-created.txt'))).size,0);
    assert.equal(await run(`window.veraDesktop.invoke('workspace-create-file', ${JSON.stringify({ root, directory: app.directory, name: 'outside.txt' })}).then(() => false, () => true)`), true);
    await assert.rejects(fs.access(path.join(app.directory, 'outside.txt')), { code: 'ENOENT' });
}));

test('files, browser and CMD share a single native workspace width', { timeout: 65000 }, () => renderer(backend, async (chat, app) => {
    const run = chat.evaluate;
    const check = (expression, message) => until(() => run(expression), message);
    const panel = `document.querySelector('.workspace-panel')`;
    const handle = `${panel}.querySelector('[role="separator"]')`;
    const width = `${panel}.getBoundingClientRect().width`;
    const screenWidth = `document.querySelector('.xterm-screen')?.getBoundingClientRect().width`;
    async function dragBy(delta) {
        const { x, y } = await run(`(() => {
            const rect = ${handle}.getBoundingClientRect();
            return { x: rect.x + rect.width / 2, y: rect.y + 24 };
        })()`);
        await chat.command('Input.dispatchMouseEvent', { type: 'mousePressed', x, y, button: 'left', clickCount: 1 });
        await chat.command('Input.dispatchMouseEvent', { type: 'mouseMoved', x: x + delta, y, button: 'left', buttons: 1 });
        await chat.command('Input.dispatchMouseEvent', { type: 'mouseReleased', x: x + delta, y, button: 'left', clickCount: 1 });
    }

    await fs.writeFile(path.join(app.directory, 'Пример.txt'), 'files fixture');
    await check(`Boolean(document.querySelector('.vera-workspace-composer'))`, 'Chat is ready');
    await run(`localStorage.setItem('vera_workspace_directory', ${JSON.stringify(app.directory)});
        localStorage.setItem('vera_browser_panel_width', '340');
        const api = window.veraDesktop;
        const send = api.send;
        const startTerminal = api.startTerminal;
        window.__panelTest = { starts: 0, sizes: [], output: '' };
        api.send = (action, value) => {
            if (action === 'terminal-resize') window.__panelTest.sizes.push(value);
            return send(action, value);
        };
        api.startTerminal = (size, callback) => {
            window.__panelTest.starts++;
            window.__panelTest.callback=callback;
            return startTerminal(size, event => {
                if (event.type === 'output') window.__panelTest.output += event.value;
                if (window.clearDuringOutput && window.__panelTest.output.includes('STREAM-20')) {
                    window.clearDuringOutput=false;
                    document.querySelector('button[title="Очистить терминал"]').click();
                }
                if (event.type === 'cleared') window.__panelTest.clears=(window.__panelTest.clears||0)+1;
                callback(event);
            });
        };
        document.querySelector('button[title="Показать рабочую панель"]').click(); true`);
    await check(`document.querySelector('.workspace-tree')?.textContent.includes('Пример.txt')`, 'Explorer lists a known file');
    assert.ok(await run(`Boolean(${handle}.querySelector('svg'))`));
    assert.equal(await run(`getComputedStyle(${handle}).backgroundColor`), 'rgba(0, 0, 0, 0)');
    const initialFilesWidth = await run(width);
    assert.equal(initialFilesWidth, 340, 'The previous browser preference becomes the common width');
    await dragBy(-80);
    const filesWidth = await check(`${width} >= ${initialFilesWidth + 75} && ${width}`, 'Dragging widens Explorer');
    assert.equal(await run(`Number(localStorage.getItem('vera_workspace_panel_width'))`), filesWidth);
    assert.match(await run(`document.querySelector('.workspace-tree').textContent`), /Пример\.txt/);

    await run(`${panel}.querySelector('button[title="CMD"]').click(); true`);
    await check(`window.__panelTest.output.includes('>') && window.__panelTest.sizes.length > 0`, 'Real CMD starts with fitted columns');
    await run(`window.nativeInvoke=window.veraDesktop.invoke;
        window.busyRejects=0;
        window.veraDesktop.invoke=(action,...args)=>{
            if(action==='terminal-input' && busyRejects++<3)return Promise.reject('terminal_busy');
            return nativeInvoke(action,...args);
        };
        window.pasteCmd=text=>{
            const clipboardData=new DataTransfer();
            clipboardData.setData('text/plain',text);
            document.querySelector('.workspace-terminal-output textarea').dispatchEvent(new ClipboardEvent('paste',{clipboardData,bubbles:true,cancelable:true}));
        };
        for(const c of 'echo VERA_БЫСТРО_1234567890\\r')pasteCmd(c);
        true`);
    await check('window.__panelTest.output.split("VERA_БЫСТРО_1234567890").length>=3','Busy input is delivered in order');
    await run('window.veraDesktop.invoke=nativeInvoke;pasteCmd("я".repeat(32769));true');
    await check('!!document.querySelector(".workspace-terminal-view [role=alert]")','Oversized paste visibly rejected');
    await run('document.querySelector(".workspace-terminal-view [role=alert] button").click();true');
    const clearButton=`document.querySelector('button[title="Очистить терминал"]')`;
    const rowsText='document.querySelector(".xterm-rows").textContent';
    await check(rowsText+'.includes("БЫСТРО")','xterm received the previous text');
    await run(`window.veraDesktop.invoke=(type,...args)=>type==='terminal-clear'
        ? Promise.resolve(__panelTest.callback({type:'cleared',value:false})):nativeInvoke(type,...args);
        ${clearButton}.click();true`);
    await check('!!document.querySelector(".workspace-terminal-view [role=alert]")','Failed ConPTY clear is visible');
    assert.equal(await run(rowsText+'.includes("БЫСТРО")'),true);
    await run('window.veraDesktop.invoke=nativeInvoke;true');
    for(let n=1;n<=2;n++){
        await run(clearButton+'.click();true');
        await check(`__panelTest.clears===${n} && !${clearButton}.disabled && !${rowsText}.includes("БЫСТРО")`,'Confirmed clear applied');
    }
    const cursor='document.querySelector(".xterm-cursor")';
    await check(cursor+'?.parentElement===document.querySelector(".xterm-rows").firstElementChild','Cursor is on first row');
    await run('pasteCmd("echo FIRST_OK\\r");true');
    await check(rowsText+'.includes("FIRST_OK") && __panelTest.output.split("FIRST_OK").length>=3','First command after clear');
    const initialTerminal = await run(`({ width: ${width}, screen: ${screenWidth}, cols: window.__panelTest.sizes.at(-1).cols })`);
    assert.equal(initialTerminal.width, filesWidth);
    await run(`window.clearDuringOutput=true;
        pasteCmd("for /L %i in (1,1,1200) do @echo STREAM-%i\\r");true`);
    await check('__panelTest.clears===3','Clear delivered during output');
    await dragBy(-120);
    await check('__panelTest.output.includes("STREAM-1200")','Output still delivered after clear');
    await run(clearButton+'.click();true');
    await check(`__panelTest.clears===4 && !${clearButton}.disabled && !${rowsText}.includes("STREAM-")`,'Clear after a long stream');
    const terminalWidth = await check(`${width} >= ${initialTerminal.width + 115} && ${width}`, 'Dragging widens CMD');
    await check(`${screenWidth} > ${initialTerminal.screen} && window.__panelTest.sizes.at(-1).cols > ${initialTerminal.cols}`, 'xterm fits and sends the new dimensions to ConPTY');
    assert.equal(await run(`Number(localStorage.getItem('vera_workspace_panel_width'))`), terminalWidth);

    await run(`${handle}.focus(); true`);
    await chat.command('Input.dispatchKeyEvent', { type: 'keyDown', key: 'ArrowRight', code: 'ArrowRight', windowsVirtualKeyCode: 39 });
    await chat.command('Input.dispatchKeyEvent', { type: 'keyUp', key: 'ArrowRight', code: 'ArrowRight', windowsVirtualKeyCode: 39 });
    await check(`${width} === ${terminalWidth - 24}`, 'Keyboard narrows CMD');
    await run(`${panel}.querySelector('button[title="Файлы"]').click(); true`);
    assert.equal(await run(width), terminalWidth - 24);
    await run(`${panel}.querySelector('button[title="Браузер"]').click(); true`);
    await check(`Boolean(document.querySelector('.browser-address-bar'))`, 'Browser panel is visible');
    assert.equal(await run(width), terminalWidth - 24);
    await run(`${panel}.querySelector('button[title="CMD"]').click(); true`);
    assert.equal(await run(width), terminalWidth - 24);
    assert.equal(await run(`window.__panelTest.starts`), 1);

    await chat.command('Emulation.setDeviceMetricsOverride', { width: 980, height: 640, deviceScaleFactor: 1, mobile: false });
    await check(`innerWidth === 980 && document.querySelector('.vera-workspace-main').getBoundingClientRect().width >= 300`, 'A narrow window leaves room for the chat');
    assert.equal(await run(`Number(localStorage.getItem('vera_workspace_panel_width'))`), terminalWidth - 24);
    await chat.command('Emulation.clearDeviceMetricsOverride');
    await check(`${width} === ${terminalWidth - 24}`, 'Preferred width returns after enlarging the window');
    await run(`window.oldCallback=__panelTest.callback;
        window.veraDesktop.invoke=(type,...args)=>type==='terminal-clear'?Promise.resolve():nativeInvoke(type,...args);
        ${clearButton}.click();pasteCmd("exit\\r");true`);
    await check('!!document.querySelector(".workspace-terminal-view[data-phase=exited]")','Exit while awaiting clear');
    await run(`window.veraDesktop.invoke=nativeInvoke;
        document.querySelector('button[title="Перезапустить CMD"]').click();true`);
    await check('!!document.querySelector(".workspace-terminal-view[data-phase=running]")','Manual restart');
    await run('pasteCmd("echo NEW_SESSION\\r");true');
    await check(rowsText+'.includes("NEW_SESSION")','New session ready');
    await run('oldCallback({type:"cleared",value:true});true');
    await new Promise(resolve=>setTimeout(resolve,100));
    assert.equal(await run(rowsText+'.includes("NEW_SESSION")'),true);
}));

test('native windows, widget persistence, IPC permissions, binary files and CMD', { timeout: 75000 }, () =>
    renderer(backend, async (chat, app, widget) => {
        const run = chat.evaluate;
        const fixture = path.join(app.directory, 'Пример.bin');
        await fs.writeFile(fixture, Buffer.from([0, 255, 13, 10, 65]));
        const target = JSON.stringify(fixture);
        assert.equal(await run(`'getApiToken' in window.veraDesktop`), false);
        await until(() => fs.access(path.join(app.directory, 'profile/legacy-import.applied.json')).then(() => true, () => false), 'legacy import committed');
        assert.equal(await run(`localStorage.getItem('vera_thinking_enabled')`), 'true');
        assert.equal(await run(`new Promise((resolve, reject) => {
            const open = indexedDB.open('vera-notes');
            open.onerror = () => reject(open.error);
            open.onsuccess = () => {
                const db = open.result;
                const get = db.transaction('notes-v2').objectStore('notes-v2').get('legacy');
                get.onsuccess = () => { db.close(); resolve(get.result.note.title); };
                get.onerror = () => reject(get.error);
            };
        })`), 'Старая заметка');
        assert.deepEqual(await run(`(async () => {
            const { name, data } = await window.veraDesktop.invoke('workspace-read-file', ${target});
            return { name, bytes: Array.from(new Uint8Array(data)) };
        })()`), { name: 'Пример.bin', bytes: [0, 255, 13, 10, 65] });
        assert.equal(await widget.evaluate(`window.__TAURI_INTERNALS__.invoke('read_workspace_file', { path: ${target} })
            .then(() => false, () => true)`), true);
        assert.equal(await run(`window.veraDesktop.openExternal('file:///C:/Windows').then(() => false, () => true)`), true);
        const listing = await run(`window.veraDesktop.invoke('workspace-list-directory', ${JSON.stringify(app.directory)})`);
        assert.equal(listing.find(entry => entry.name === 'Пример.bin').size, 5);

        await run(`window.veraDesktop.send('toggle-chat-fullscreen'); true`);
        await until(() => run(`window.veraDesktop.invoke('window-state').then(state => state.isFullScreen)`), 'native fullscreen');
        await run(`window.veraDesktop.send('toggle-chat-fullscreen'); true`);
        await until(() => run(`window.veraDesktop.invoke('window-state').then(state => !state.isFullScreen)`), 'exit native fullscreen');
        await run(`window.veraDesktop.send('theme-updated', 'daylight'); true`);
        await until(() => widget.evaluate(`document.documentElement.dataset.veraTheme === 'daylight'`), 'theme reaches widget');
        assert.deepEqual(await run(`window.veraDesktop.invoke('set-widget-visibility', false)`), { visible: false });
        assert.equal(JSON.parse(await fs.readFile(path.join(app.directory, 'profile/widget-preferences.json'), 'utf8')).widgetVisible, false);
        await run(`window.veraDesktop.invoke('set-widget-visibility', true)`);

        await run(`window.__terminal = { text: '', exited: null };
            window.veraDesktop.startTerminal({ cols: 100, rows: 24 }, event => {
                if (event.type === 'exit') window.__terminal.exited = event.value;
                else {
                    window.__terminal.text += event.value;
                    window.veraDesktop.send('terminal-ack', event.value.length);
                }
            });`);
        await until(() => run(`window.__terminal.text.includes('>')`), 'real CMD prompt');
        await run(`window.veraDesktop.send('terminal-input', 'echo VERA_NATIVE_OK\\r'); true`);
        await until(() => run(`window.__terminal.text.split('VERA_NATIVE_OK').length >= 3`), 'real CMD command and echo');
        await run(`window.veraDesktop.send('terminal-input', 'exit 3\\r'); true`);
        await until(() => run(`window.__terminal.exited === 3`), 'CMD exit code');
    }, { seed: async directory => {
        const profile = path.join(directory, 'profile');
        await fs.mkdir(profile);
        await fs.writeFile(path.join(profile, 'legacy-import.json'), JSON.stringify({
            version: 1, notes: [{ id: 'legacy', title: 'Старая заметка' }], settings: { vera_thinking_enabled: 'true' },
        }));
    } }));

test('memory map merges saved profile fields into one centered card', { timeout: 50000 }, () => renderer(`${backend}
    agent.profile.memory = () => ({profile:{имя:'Мира',пол:'женщина',возраст:'24 года',город:'Пермь'},categories:[],facts:[]});
`, async (chat, app, widget) => {
    const run = chat.evaluate;
    await until(() => run("!!document.querySelector('.vera-workspace-composer')"), 'Chat ready');
    await run(`document.querySelector('button[title="Настройки"]').click(); true`);
    await until(() => run(`!!document.querySelector('.settings-nav-item[data-section=memory]')`), 'Memory navigation');
    await run(`document.querySelector('.settings-nav-item[data-section=memory]').click(); true`);
    await widget.evaluate(`window.veraDesktop.send('theme-updated', 'obsidian'); true`);
    const check = () => run(`(() => {
        const box = document.querySelector('.memory-map-viewport')?.getBoundingClientRect();
        const root = document.querySelector('.memory-map-node.root');
        if (!box || !root) return false;
        const bounds = root.getBoundingClientRect();
        const nodes = [...document.querySelectorAll('.memory-map-node')];
        const lines = [...document.querySelectorAll('.memory-map-edges line')];
        const x = parseFloat(root.style.left), y = parseFloat(root.style.top);
        return { center: Math.abs(bounds.x+bounds.width/2-box.x-box.width/2) < 1.5 && Math.abs(bounds.y+bounds.height/2-box.y-box.height/2) < 1.5,
            name: root.textContent.trim(), nodes: nodes.length, branches: nodes.filter(n=>n.classList.contains('branch')).length,
            lines: lines.length, direct: lines.every(l=>Math.abs(Number(l.getAttribute('x1'))-x)<.02 && Math.abs(Number(l.getAttribute('y1'))-y)<.02),
            redundant: document.querySelector('.memory-map').textContent.includes('Обо мне') };
    })()`);
    const expected = {center:true,name:'Мира',nodes:1,branches:0,lines:0,direct:true,redundant:false};
    for(const [width,height] of [[1440,820],[690,680]]) {
        await chat.command('Emulation.setDeviceMetricsOverride',{width,height,deviceScaleFactor:1,mobile:false});
        await until(async()=>await run(`innerWidth===${width}`) && (await check())?.center, 'Profile root centered after resize');
        assert.deepEqual(await check(),expected);
    }
    const before = await run(`(() => {
        const root = document.querySelector('.memory-map-node.root').getBoundingClientRect();
        return {x:root.x+root.width/2,y:root.y+root.height/2};
    })()`);
    await chat.command('Input.dispatchMouseEvent',{type:'mousePressed',x:before.x,y:before.y,button:'left',clickCount:1});
    await chat.command('Input.dispatchMouseEvent',{type:'mouseMoved',x:before.x+30,y:before.y,button:'left',buttons:1,clickCount:1});
    await chat.command('Input.dispatchMouseEvent',{type:'mouseReleased',x:before.x+30,y:before.y,button:'left',clickCount:1});
    await until(async()=>Math.abs(await run(`document.querySelector('.memory-map-node.root').getBoundingClientRect().x + document.querySelector('.memory-map-node.root').getBoundingClientRect().width/2`)-before.x-30)<1.5,'Dragging the root pans the map');
    await run(`document.querySelector('[aria-label="Показать всю карту"]').click(); true`);
    await until(async()=> (await check())?.center, 'Fit restores the center after panning');
    await run(`document.querySelector('.memory-map-node.root').click(); true`);
    assert.deepEqual(await run(`[...document.querySelectorAll('.mg-profile-card div')].map(el=>[el.querySelector('dt').textContent,el.querySelector('dd').textContent])`),[['пол','женщина'],['возраст','24 года'],['город','Пермь']]);
    await run(`(() => {const el=document.querySelector('.mg-search input'); el.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(el,'Пермь'); el.dispatchEvent(new Event('input',{bubbles:true}));return true;})()`);
    await until(() => run(`document.querySelector('.mg-count').textContent.includes('1 из 4') && document.querySelector('.mg-profile-card').textContent.includes('Пермь')`),'Profile search finds city in the root');
    for (const type of ['keyDown','keyUp']) await chat.command('Input.dispatchKeyEvent',{type,key:'Enter',code:'Enter',windowsVirtualKeyCode:13});
    await run(`document.querySelector('[title="Очистить поиск"]').click(); document.querySelector('[aria-label="Показать всю карту"]').click(); true`);
    await until(async()=> (await check())?.center, 'Fit centers the profile again');
    assert.deepEqual(await check(),expected);
    if(process.env.VERA_GRAPH_PREVIEW==='1'){
        await chat.command('Emulation.setDeviceMetricsOverride',{width:1440,height:820,deviceScaleFactor:1,mobile:false});
        await until(async()=>await run('innerWidth===1440') && (await check())?.center, 'Wide centered graph');
        const shot=await chat.command('Page.captureScreenshot',{format:'png'});
        await fs.writeFile(path.resolve(__dirname,'../../build/graph-profile-only.png'),Buffer.from(shot.data,'base64'));
    }
}));

test('mini dances only while music plays and yields to work and user interaction', { timeout: 65000 }, async () => {
    const script = backend + `
        window.musicPose = pose => agent.widget({ pose, deadline: null, micActive: false, ready: true });
        const set = window.setTimeout.bind(window);
        const clear = window.clearTimeout.bind(window);
        const idleTimers = new Set();
        window.setTimeout = (handler, delay, ...args) => {
            if (!location.hash.endsWith('/widget') || delay < 26000 || delay > 60000) return set(handler, delay, ...args);
            const id = set(() => {}, 65000);
            idleTimers.add(id);
            return id;
        };
        window.clearTimeout = id => { idleTimers.delete(id); clear(id); };
        window.musicIdleTimers = () => idleTimers.size;
    `;
    const app = await desktop(script);
    try {
        const widget = await app.view('widget');
        const chat = await app.view('chat');
        const mini = 'document.querySelector(".vera-widget").dataset';
        const motion = () => widget.evaluate(mini + '.motion');
        await widget.command('Emulation.setEmulatedMedia', {
            features: [{ name: 'prefers-reduced-motion', value: 'no-preference' }],
        });
        await until(() => widget.evaluate('!!document.querySelector(".mini-cell") && window.veraDesktop'), 'Widget loaded');
        assert.equal(await chat.evaluate('window.veraDesktop.invoke("widget-music-playing").then(() => false, () => true)'), true, 'Music command restricted to the widget');
        assert.equal(await widget.evaluate('window.veraDesktop.invoke("widget-music-playing")'), false, 'Isolated smoke does not read real media');
        await widget.evaluate(`
            window.testMusic = false;
            window.testMusicSamples = 0;
            window.originalMusicInvoke = window.veraDesktop.invoke;
            window.veraDesktop.invoke = (kind, value) => {
                if (kind !== 'widget-music-playing') return window.originalMusicInvoke(kind, value);
                window.testMusicSamples++;
                return Promise.resolve(window.testMusic);
            };
        `);
        await widget.evaluate("document.querySelector('.mini-button').dispatchEvent(new PointerEvent('pointerout', { bubbles:true, pointerType:'mouse', relatedTarget:null }))");
        await until(() => widget.evaluate('window.testMusicSamples > 0 && window.musicIdleTimers() === 3'), 'Quiet mini polls music and queues idle activity');
        await widget.evaluate('window.testMusic = true');
        await until(() => widget.evaluate(mini + '.motion === "music" && window.musicIdleTimers() === 0'), 'Playing music starts dance and cancels sleep/roam');
        const paint = await widget.evaluate(`
            (() => {
                const cell = document.querySelector('.mini-cell');
                const sprite = cell.querySelector('.mini-sprite');
                const style = getComputedStyle(sprite);
                return { background: style.backgroundImage, size: style.backgroundSize, animation: style.animationName,
                    w: cell.offsetWidth, h: cell.offsetHeight, sprites: cell.querySelectorAll('.mini-sprite').length,
                    gaze: Boolean(cell.dataset.look), z: getComputedStyle(cell.querySelector('.mini-sleep-z')).display };
            })()
        `);
        assert.match(paint.background, /vera-mini-music.*\.webp/);
        assert.equal(paint.size, '100% 100%');
        assert.equal(paint.animation, 'none');
        assert.equal(paint.sprites, 1);
        assert.equal(paint.gaze, false);
        assert.equal(paint.z, 'none');
        assert.equal(paint.w, 108);
        assert.equal(paint.h, 144);
        for (const pose of ['thinking','listening','speaking']) {
            await widget.evaluate('window.musicPose(' + JSON.stringify(pose) + ')');
            await until(() => widget.evaluate(mini + '.pose === ' + JSON.stringify(pose) + ' && ' + mini + '.motion === "still"'), 'Work interrupts dance');
            assert.doesNotMatch(await widget.evaluate('getComputedStyle(document.querySelector(".mini-sprite")).backgroundImage'), /vera-mini-music/);
        }
        await widget.evaluate('window.musicPose("idle")');
        await until(() => widget.evaluate(mini + '.motion === "music"'), 'Dance resumes after work');
        await widget.evaluate('window.testMusic = false');
        await until(() => widget.evaluate(mini + '.motion === "still" && window.musicIdleTimers() === 3'), 'Paused music restores quiet activity');
        await widget.evaluate('window.testMusic = true');
        await until(() => widget.evaluate(mini + '.motion === "music"'), 'Dance resumes before interaction');
        await widget.command('Input.dispatchMouseEvent', { type: 'mousePressed', button: 'left', buttons: 1, clickCount: 1, x: 52, y: 74 });
        await until(() => widget.evaluate(mini + '.motion !== "music"'), 'Pointer interaction interrupts dance');
        await widget.command('Input.dispatchMouseEvent', { type: 'mouseReleased', button: 'left', clickCount: 1, x: 52, y: 74 });
        await until(() => widget.evaluate(mini + '.motion === "music"'), 'Dance resumes after interaction');
        await widget.evaluate("document.querySelector('.mini-button').dispatchEvent(new PointerEvent('pointerout', { bubbles:true, pointerType:'mouse', relatedTarget:null }))");
        await widget.evaluate('window.testMusic = false');
        await until(() => widget.evaluate(mini + '.motion !== "music"'), 'Paused music stops dance after interaction');
        await widget.evaluate('window.testMusic = true');
        await until(() => widget.evaluate(mini + '.motion === "music"'), 'Playback resumes');
        await widget.command('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'reduce' }] });
        await until(() => widget.evaluate(mini + '.motion === "still"'), 'Reduced motion disables dance');
        const count = await widget.evaluate('window.testMusicSamples');
        await new Promise(resolve => setTimeout(resolve, 1800));
        assert.equal(await widget.evaluate('window.testMusicSamples'), count, 'Reduced motion stops music polling');
        await widget.command('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'no-preference' }] });
        await until(() => widget.evaluate(mini + '.motion === "music"'), 'Animation resumes when motion allowed');
        await chat.evaluate('window.veraDesktop.invoke("set-widget-visibility", false)');
        await until(() => widget.evaluate(mini + '.paused === "true" && ' + mini + '.motion === "still"'), 'Hidden widget stops animation');
        const hiddenSamples = await widget.evaluate('window.testMusicSamples');
        await new Promise(resolve => setTimeout(resolve, 1800));
        assert.equal(await widget.evaluate('window.testMusicSamples'), hiddenSamples, 'Hidden widget stops polling');
    } finally { await app.stop(); }
});


test('mini plays contextual reactions once after work and returns to music or idle', { timeout: 65000 }, async () => {
    const script = backend + `
        window.reactionPose = pose => agent.widget({ pose, deadline: null, micActive: false, ready: true });
        window.reactionEvent = (id, kind) => agent.widgetReaction(id ? {id, kind} : null);
    `;
    const app = await desktop(script);
    try {
        const widget = await app.view('widget');
        const chat = await app.view('chat');
        const mini = 'document.querySelector(".vera-widget").dataset';
        const motion = () => widget.evaluate(mini + '.motion');
        const expectMotion = name => until(() => widget.evaluate(mini + '.motion === ' + JSON.stringify(name)), 'Mini displays ' + name);
        const pause = ms => new Promise(resolve => setTimeout(resolve, ms));
        await widget.command('Emulation.setEmulatedMedia',{features:[{name:'prefers-reduced-motion',value:'no-preference'}]});
        await until(() => widget.evaluate('!!document.querySelector(".mini-cell") && Boolean(window.testAgent.widgetReaction)'), 'Ready for mini reactions');
        await widget.evaluate(`
            window.originalReactionInvoke = window.veraDesktop.invoke;
            window.reactionMusic = true;
            window.veraDesktop.invoke = (kind,value) => kind === 'widget-music-playing'
                ? Promise.resolve(window.reactionMusic) : window.originalReactionInvoke(kind,value);
        `);
        await expectMotion('music');

        await widget.evaluate('window.reactionPose("thinking"); window.reactionEvent("one","shy")');
        await expectMotion('still');
        await widget.evaluate('window.reactionPose("speaking")');
        await pause(450);
        assert.equal(await motion(),'still','Speech wins over pending reaction');
        await widget.evaluate('window.reactionPose("listening")');
        await pause(450);
        assert.equal(await motion(),'still','Listening wins over pending reaction');
        await widget.evaluate('window.reactionPose("idle")');
        await expectMotion('shy');
        const art = () => widget.evaluate(`
            (async () => {
                const cell=document.querySelector('.mini-cell'), sprite=cell.querySelector('.mini-sprite');
                const style=getComputedStyle(sprite);
                const image=new Image();
                image.src=style.backgroundImage.slice(5,-2);
                await image.decode();
                return { url: image.src, w:image.naturalWidth,h:image.naturalHeight, size:style.backgroundSize,
                    count:cell.querySelectorAll('.mini-sprite').length, look:Boolean(cell.dataset.look), animation:style.animationName,
                    shown: getComputedStyle(cell.querySelector('.mini-sleep-z')).display };
            })()
        `);
        const first=await art();
        assert.match(first.url,/vera-mini-shy.*\.webp\?play=/);
        assert.deepEqual([first.w,first.h,first.size,first.count,first.look,first.animation,first.shown],
            [144,192,'100% 100%',1,false,'none','none']);
        await expectMotion('music');
        await pause(1100);
        await widget.evaluate('window.reactionEvent("one","shy")');
        await pause(500);
        assert.equal(await motion(),'music','Same event never replays');

        await widget.evaluate('window.reactionEvent("two","puzzled")');
        await expectMotion('puzzled');
        const second=await art();
        assert.match(second.url,/vera-mini-puzzled.*\.webp\?play=/);
        // A newly queued task clear arrives before its work pose.
        await widget.evaluate('window.reactionEvent(null); window.reactionPose("thinking")');
        await expectMotion('still');
        await widget.evaluate('window.reactionPose("idle")');
        await expectMotion('music');
        await pause(3100);

        await widget.evaluate('window.reactionEvent("three","shy")');
        await expectMotion('shy');
        const third=await art();
        assert.notEqual(third.url,first.url,'Same asset has a fresh playback instance');
        await widget.command('Input.dispatchMouseEvent',{ type:'mousePressed',button:'left',buttons:1,clickCount:1,x:52,y:74 });
        await until(()=>widget.evaluate(mini + '.motion !== "shy"'),'Pointer press interrupts a reaction');
        await widget.command('Input.dispatchMouseEvent',{ type:'mouseReleased',button:'left',clickCount:1,x:52,y:74 });
        await expectMotion('music');
        await pause(2800);

        await widget.command('Emulation.setEmulatedMedia',{features:[{name:'prefers-reduced-motion',value:'reduce'}]});
        await expectMotion('still');
        await widget.evaluate('window.reactionEvent("four","puzzled")');
        await pause(450);
        assert.equal(await motion(),'still','Reduced motion discards emotion');
        await widget.command('Emulation.setEmulatedMedia',{features:[{name:'prefers-reduced-motion',value:'no-preference'}]});
        await expectMotion('music');

        await widget.evaluate('window.reactionPose("thinking"); window.reactionEvent("five","puzzled")');
        await expectMotion('still');
        await chat.evaluate('window.veraDesktop.invoke("set-widget-visibility", false)');
        await until(()=>widget.evaluate(mini + '.paused === "true"'),'Widget hidden');
        await widget.evaluate('window.reactionPose("idle"); window.reactionEvent("six","shy")');
        await chat.evaluate('window.veraDesktop.invoke("set-widget-visibility", true)');
        await expectMotion('music');
        await pause(500);
        assert.equal(await motion(),'music','Hidden events not replayed after showing');

        await pause(3100);
        await widget.evaluate('window.reactionMusic=false; window.reactionEvent("seven","puzzled")');
        await expectMotion('puzzled');
        await expectMotion('still');
        assert.equal(await motion(),'still','Idle restored when music off');
    } finally { await app.stop(); }
});

