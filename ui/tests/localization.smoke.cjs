const test = require('node:test');
const assert = require('node:assert/strict');
const { renderer, until } = require('./webview2.cjs');
// Isolated real WebView2 renderer, mock only agent IPC. Native persistence is tested in vera-core.
const fixture = [
 "agent.profile.language = () => localStorage.getItem('test.native.language') || 'ru';",
 "agent.profile.set_language = ({language}) => { localStorage.setItem('test.native.language', language); return language; };",
].join('\n');

test('RU ↔ EN changes the open UI and widget in place; drafts and locale survive as intended', { timeout: 85000 }, () =>
  renderer(fixture, async (chat, app, widget) => {
    const run = chat.evaluate;
    const wait = (code, msg) => until(() => run(code), msg, 20000);
    const change = (selector, value) => run('(()=>{const n=document.querySelector('+JSON.stringify(selector)+');'+
      'Object.getOwnPropertyDescriptor(n instanceof HTMLSelectElement ? HTMLSelectElement.prototype : HTMLInputElement.prototype,"value").set.call(n,'+JSON.stringify(value)+');'+
      'n.dispatchEvent(new Event(n instanceof HTMLSelectElement?"change":"input",{bubbles:true}));})()');
    const click = selector => run('document.querySelector('+JSON.stringify(selector)+').click()');
    const select='[role=combobox][aria-label="Язык интерфейса"]', selectEn='[role=combobox][aria-label="Interface language"]';
    const choose = async (selector, value) => {
      await click(selector);
      const option='.settings-control-popup [role=option][data-value='+JSON.stringify(value)+']';
      await wait('!!document.querySelector('+JSON.stringify(option)+')','language options');
      await click(option);
    };
    await wait('document.documentElement.lang==="ru" && !!document.querySelector(".vera-workspace-composer-input") && !!document.querySelector(\'button[title="Настройки"]\')', 'Russian default');
    const draft = 'Привет: Настройки / Логи / Hello! Алматы №123';
    await change('.vera-workspace-composer-input', draft);
    await click('button[title="Настройки"]');
    await wait('!!document.querySelector(".settings-nav-item[data-section=appearance]")','settings index');
    await click('.settings-nav-item[data-section=appearance]');
    await wait('!!document.querySelector("#settings-appearance.active "+'+JSON.stringify(select)+')', 'language selector');
    await choose(select,'en');
    await wait('document.documentElement.lang==="en" && !!document.querySelector('+JSON.stringify(selectEn)+') && !!document.querySelector(\'button[title="Settings"]\')', 'English window and native cache');
    assert.equal(await run('document.querySelector(".vera-workspace-composer-input").value'), draft);
    assert.equal(await run('localStorage.getItem("test.native.language")'), 'en');
    await until(()=>widget.evaluate('document.documentElement.lang==="en"'), 'widget follows locale');
    await run('window.__previousLocaleTestDocument = true');
    await chat.command('Page.reload', {ignoreCache:true});
    await wait('!window.__previousLocaleTestDocument && document.documentElement.lang==="en" && !!document.querySelector(".vera-workspace-composer-input") && !!document.querySelector(\'button[title="Settings"]\')', 'English after page relaunch');
    assert.equal(await run('document.querySelector(".vera-workspace-composer-input").placeholder'), 'Write a message…');
    await click('button[title="Settings"]');
    await wait('!!document.querySelector(".settings-nav-item[data-section=appearance]")','settings index');
    await click('.settings-nav-item[data-section=appearance]');
    await wait('!!document.querySelector("#settings-appearance.active "+'+JSON.stringify(selectEn)+')', 'selector in English');
    await choose(selectEn,'ru');
    await wait('document.documentElement.lang==="ru" && !!document.querySelector('+JSON.stringify(select)+')', 'switch back to Russian');
    assert.equal(await run('localStorage.getItem("test.native.language")'), 'ru');
  })
);
