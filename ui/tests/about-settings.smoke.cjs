const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const path = require('node:path');
const { renderer, until } = require('./webview2.cjs');
const { version } = require('../package.json');

for (const language of ['ru', 'en']) {
  test('About: version, releases and external destinations (' + language + ')', { timeout: 50000 }, () =>
    renderer("agent.profile.language = () => '" + language + "';", async (chat, app) => {
      const run = chat.evaluate;
      const wait = (script, message) => until(() => run(script), message);
      const click = selector => run('document.querySelector('+JSON.stringify(selector)+').click()');
      await wait('!!document.querySelector(".sidebar-settings") && !!window.veraDesktop', 'desktop ready');
      // Observe calls at the desktop boundary: do not touch the user's clipboard,
      // open external windows, or contact GitHub from automated tests.
      await run(`(() => {
        window.aboutQA={checks:0,links:[],copied:null};
        const original=window.veraDesktop.invoke.bind(window.veraDesktop);
        window.veraDesktop.invoke=async (action,...args)=>{
          if(action!=='check-vera-release')return original(action,...args);
          ++aboutQA.checks;
          if (!aboutQA.result) throw Error('offline fixture');
          return aboutQA.result;
        };
        window.veraDesktop.openExternal=async url=>{aboutQA.links.push(url)};
        Object.defineProperty(navigator,'clipboard',{value:{writeText: async t=>{aboutQA.copied=t}},configurable:true});
        return true;
      })()`);
      await click('.sidebar-settings');
      await wait('!!document.querySelector(".settings-nav-item[data-section=about]")','About in sidebar');
      await click('.settings-nav-item[data-section=about]');
      await wait('!!document.querySelector("#settings-about.active [data-about-copy]")','About page visible');
      assert.equal(await run('document.querySelector("#vera-settings-title").textContent'), language === 'ru' ? 'О программе' : 'About');
      assert.equal(await run('document.querySelector(".about-version").textContent'),version);
      assert.equal(await run('aboutQA.checks'),0,'opening About never checks the network');
      await click('[data-about-copy]');
      await wait('aboutQA.copied==='+JSON.stringify(version),'copies exact installed version');
      await click('[data-about-check]');
      await wait('!!document.querySelector("[data-about-release=error]")','offline feedback');
      for (const [relation, tag, status] of [
        ['ahead', 'v1.1.2', language === 'ru' ? 'новее опубликованной' : 'ahead of the published'],
        ['current','v'+version, language === 'ru' ? 'последняя версия' : 'latest version'],
        ['newer','v9.0.0', language === 'ru' ? 'Доступна Vera' : 'update available']
      ]) {
        await run('aboutQA.result='+JSON.stringify({relation,tag}));
        await click('[data-about-check]');
        await wait('document.querySelector("[data-about-release=done]")?.textContent.includes('+JSON.stringify(status)+')','release '+relation);
        assert.ok(await run('document.querySelector("[data-about-release]").textContent.includes('+JSON.stringify(tag)+')'));
      }
      if (version === '1.1.3') {
        await click('.about-changes summary');
        assert.equal(await run('document.querySelectorAll(".about-changes[open] li").length'),3,'local build notes are readable offline');
      }
      await click('#settings-about-details summary');
      const urls = [
        'https://github.com/tripleguard/Vera/releases/latest',
        language==='ru'?'https://docs.agentvera.ru/':'https://docs.agentvera.ru/en.html',
        'https://github.com/tripleguard/Vera/issues',
        language==='ru'?'https://agentvera.ru/':'https://agentvera.ru/en/',
        'https://github.com/tripleguard/Vera',
        'https://github.com/tripleguard/Vera/blob/main/LICENSE'
      ];
      assert.deepEqual(await run('[...document.querySelectorAll(".about-settings a")].map(e=>e.href)'),urls);
      await run('document.querySelectorAll(".about-settings a").forEach(e=>e.click());true');
      assert.deepEqual(await run('aboutQA.links'),urls);
      assert.equal(await run('aboutQA.checks'),4);
      if (process.env.VERA_ABOUT_PREVIEW) {
        // Capture the verified published release, not the synthetic future version.
        await run('aboutQA.result={relation:"ahead",tag:"v1.1.2"}');
        await click('[data-about-check]');
        await wait('document.querySelector("[data-about-release=done]")?.textContent.includes("v1.1.2")','published release preview');
        const image=await chat.command('Page.captureScreenshot',{format:'png'});
        await fs.mkdir(process.env.VERA_ABOUT_PREVIEW,{recursive:true});
        await fs.writeFile(path.join(process.env.VERA_ABOUT_PREVIEW,language+'.png'),Buffer.from(image.data,'base64'));
      }
    }));
}
