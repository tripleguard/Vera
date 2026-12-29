const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const path = require('node:path');
const { renderer, until } = require('./webview2.cjs');

const init = locale => `
    agent.profile.language = () => '${locale}';
    localStorage.setItem('vera.interface.language','${locale}');
    localStorage.setItem('vera_theme','obsidian');
    Object.defineProperty(navigator,'clipboard',{ configurable:true, value:{
        writeText: async value => { window.testRichCopy = value; }
    }});
`;
const send = (chat, event) => chat.evaluate('window.testAgent.emit('+JSON.stringify(event)+');true');
const wait = (chat, probe, label) => until(() => chat.evaluate(probe), label, 18000);
const ready = chat => wait(chat, '!!window.testAgent.output && !!document.querySelector(".vera-workspace-composer-wrap")', 'chat ready');
const fence = String.fromCharCode(96).repeat(3);

test('rich replies preserve source, parse tables, copy and stream in the desktop chat', {timeout:80000}, () =>
    renderer(init('en'), async chat => {
        await ready(chat);
        const code = ['def fetch():', '    # Keep spacing, blank lines, URLs and HTML literal', '',
            '    return "https://example.test/items?q=1"   ', '', '    # <b>safe text</b>'].join('\n');
        const table = ['| File | Size |', '| :--- | ---: |', '| **Draft** | 12 |',
            '| A\\|B | `https://example.test/table` |'].join('\n');
        const text = ['A [manual](https://example.test/guide).', '', table, '', fence+'python', code, fence,
            '', '(sources: https://example.test/proof)', '', '![Remote image](https://example.test/no-fetch.png)'].join('\n');
        await send(chat,{type:'task_status',state:'running'});
        await send(chat,{type:'chat_chunk',text:text.slice(0,text.indexOf(code)+5)});
        await wait(chat,'document.querySelector(".rich-code code")?.textContent === "def f"', 'unclosed streaming fence displayed');
        await send(chat,{type:'chat',role:'assistant',text});
        await wait(chat,'!!document.querySelector(".rich-code .tok-keyword")', 'finished code highlights locally');
        const raw = await chat.evaluate('document.querySelector(".rich-code code").textContent');
        assert.equal(raw,code);
        assert.equal(await chat.evaluate('document.querySelector(".rich-code code b") === null'),true);
        assert.equal(await chat.evaluate('document.querySelector(".vera-rich-text img") === null'),true);
        assert.equal(await chat.evaluate('document.querySelector(".rich-table th")?.scope'),'col');
        assert.equal(await chat.evaluate('document.querySelector(".rich-table tbody tr:last-child td")?.textContent'),'A|B');
        assert.equal(await chat.evaluate('document.querySelector(".rich-table td code")?.textContent'),'https://example.test/table');
        assert.equal(await chat.evaluate('document.querySelector(".vera-rich-text .message-link")?.getAttribute("href")'),'https://example.test/guide');
        assert.deepEqual(await chat.evaluate('Array.from(document.querySelectorAll(".source-chip"), b => b.title)'),['https://example.test/proof']);
        await chat.evaluate('document.querySelector(".rich-code .rich-copy").click()');
        await wait(chat,'window.testRichCopy === '+JSON.stringify(code),'code clipboard preserves whitespace and URL');
        await chat.evaluate('document.querySelector(".rich-table .rich-copy").click()');
        await wait(chat,'window.testRichCopy === '+JSON.stringify(table),'table clipboard preserves markdown exactly');
        await send(chat,{type:'chat',role:'assistant',text:'not | a table\nstill | ordinary prose'});
        await wait(chat,'document.body.textContent.includes("still | ordinary prose")','malformed table stays prose');
        assert.equal(await chat.evaluate('document.querySelectorAll(".rich-table").length'),1);
        const receipt = 'Файл создан: C:\\Example\\Demo.txt';
        await send(chat,{type:'chat',role:'assistant',text:[fence+'text',receipt,fence].join('\n')});
        await wait(chat,'document.querySelectorAll(".rich-code pre").length === 2','example receipt displayed');
        assert.equal(await chat.evaluate('document.querySelectorAll(".message-file-action").length'),0);
        await send(chat,{type:'chat',role:'assistant',text:receipt});
        await wait(chat,'!!document.querySelector(".message-file-action")','real legacy receipt retained');
        await chat.command('Emulation.setDeviceMetricsOverride',{width:560,height:640,deviceScaleFactor:1,mobile:false});
        await send(chat,{type:'chat',role:'assistant',text:[fence+'unlisted','x'.repeat(6000),fence].join('\n')});
        await wait(chat,'document.querySelectorAll(".rich-code pre").length === 3','long unknown code shown as plain text');
        assert.equal(await chat.evaluate('(()=>{const e=[...document.querySelectorAll(".rich-code pre")].at(-1); return e.scrollWidth > e.clientWidth+1000 && e.getBoundingClientRect().right <= innerWidth+1;})()'),true);
    })
);

for (const locale of ['ru', 'en']) test('sample table and Python reply: '+locale, { timeout:80000 }, () =>
    renderer(init(locale), async (chat,_app,widget) => {
        await ready(chat);
        const ru = locale === 'ru';
        await chat.command('Emulation.setDeviceMetricsOverride',{width:1250,height:800,deviceScaleFactor:1,mobile:false});
        await widget.evaluate('window.veraDesktop.send("theme-updated","obsidian");true');
        await wait(chat,'document.documentElement.dataset.veraTheme === "obsidian" && document.documentElement.lang === '+JSON.stringify(locale),'dark theme and locale');
        await send(chat,{type:'chat',role:'user',text: ru ? 'Как разобрать архив фотографий? Сравни форматы и покажи, как найти мастера TIFF.' : 'Help organize my photo archive. Compare formats and show me how to find the TIFF masters.'});
        const text = [
            ru ? '### Три формата для фотоархива' : '### Three formats for a photo archive',
            ru ? 'Оставьте оригиналы отдельно. Для обработанных кадров выбирайте формат по их назначению.' : 'Keep the originals separate. Choose the format of each edited photo by how you’ll use it.',
            '',
            ru ? '| Формат | Назначение | Сжатие |' : '| Format | Best for | Compression |',
            '| --- | --- | --- |',
            ru ? '| TIFF | Мастер для печати | Без потерь |' : '| TIFF | Print master | Lossless |',
            ru ? '| JPEG | Отправка и просмотр | С потерями |' : '| JPEG | Sharing and viewing | Lossy |',
            ru ? '| PNG | Графика с прозрачностью | Без потерь |' : '| PNG | Graphics with transparency | Lossless |',
            '',ru ? 'Этот пример найдёт все мастера в папке **Photos**, не изменяя ни одного файла:' : 'This finds masters in **Photos** without changing a single file:',
            '',fence+'python','from pathlib import Path','','for photo in Path("Photos").rglob("*"):','    if photo.suffix.lower() in {".tif", ".tiff"}:', '        print(photo.name)',fence,
        ].join('\n');
        await send(chat,{type:'chat',role:'assistant',text});
        await wait(chat,'!!document.querySelector(".rich-code .tok-keyword") && document.querySelectorAll(".rich-table tbody tr").length === 3','complete sample');
        assert.equal(await chat.evaluate('document.querySelector(".rich-code .rich-copy")?.getAttribute("aria-label")'),ru?'Скопировать код':'Copy code');
        if (process.env.VERA_RICH_CHAT_QA_DIR) {
            await fs.mkdir(process.env.VERA_RICH_CHAT_QA_DIR,{recursive:true});
            const shot=await chat.command('Page.captureScreenshot',{format:'png',captureBeyondViewport:false});
            await fs.writeFile(path.join(process.env.VERA_RICH_CHAT_QA_DIR,locale+'.png'),Buffer.from(shot.data,'base64'));
        }
    })
);
