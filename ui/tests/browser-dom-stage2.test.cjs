// Isolated-world DOM contract for browser 2.0. The independent model-browser
// native smoke exercises the full Rust / Tauri / composer route; this test
// targets the real Chromium DOM used by that route, without a model or network.
const test=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs/promises');
const path=require('node:path');
const {desktop}=require('./webview2.cjs');

test('Browser 2.0 isolated registry: stable refs, bounded snapshot, exact labels and scope', {timeout:65000},async t=>{
    const app=await desktop('');
    t.after(()=>app.stop());
    const chat=await app.view('chat'), main=chat.evaluate;
    const source=await fs.readFile(path.join(__dirname,'../src-tauri/src/browser_page.js'),'utf8');
    const page=await chat.command('Page.getFrameTree');
    const {executionContextId}=await chat.command('Page.createIsolatedWorld',{
        frameId:page.frameTree.frame.id,worldName:'VeraBrowserStage2Test',
    });
    let revision=100,documentEpoch=1;
    const origin=await main('location.origin'), initialUrl=await main('location.href');
    const make=html=>main(`document.body.replaceChildren();document.body.style.cssText='display:block;position:static;overflow:auto;color:black;background:white;';document.body.innerHTML=${JSON.stringify(html)};true`);
    const run=async (op,extra={})=>{
        const url=await main('location.href');
        const request={op,workflow:true,location:url,document:documentEpoch,...extra};
        const expression=`(${source})(${JSON.stringify(request)},${Date.now()+10000},${++revision})`;
        const result=await chat.command('Runtime.evaluate',{contextId:executionContextId,expression,returnByValue:true});
        assert.ok(!result.exceptionDetails,JSON.stringify(result.exceptionDetails));
        return result.result.value;
    };
    const obs=async extra=>{
        const s=await run('observe',extra);
        assert.equal(s.code,'ok',JSON.stringify(s));
        assert.ok(s.text.length<=1200 && s.facts.length<=1050 && s.refs.length<=22);
        assert.equal(new Set(s.refs.map(r=>r.element)).size,s.refs.length);
        return s;
    };
    const id=(s,label,kind='link')=>{
        const matches=s.refs.filter(r=>r.label===label&&r.kind===kind);
        assert.equal(matches.length,1,`expected one ${kind} ${label}: ${JSON.stringify(s.refs)}`);
        return matches[0].element;
    };
    const click=element=>run('click',{element});
    await make(`<main><h1>Primary document</h1><p>Verified body record</p>
        <a id="first" href="https://fixture.invalid/a">First source</a>
        <a id="second" href="https://fixture.invalid/b">Second source</a>
        <span id="visible-name">Accessible record</span><a id="named" href="https://fixture.invalid/named" aria-labelledby="visible-name">Icon</a>
        <span hidden id="secret">CANARY-HIDDEN</span><a href="https://fixture.invalid/private" aria-labelledby="visible-name secret">Unknown</a>
        <a href="https://fixture.invalid/long">${'x'.repeat(101)} suffix</a>
        <a href="https://fixture.invalid/dup1">Duplicate</a><a href="https://fixture.invalid/dup2">Duplicate</a>
        <button onclick="window.forbidden=true">Dangerous action</button>
        <details><summary>More details</summary><p>DISCLOSED-831</p></details>
        <form id="site-search" method="get" action="/find">
           <input id="search" type="search" name="q" placeholder="Find record" value="PRIVATE-INPUT-CANARY"></form>
        <form method="post" action="/submit"><input type="search" name="q" placeholder="Post search"></form>
        <a href="https://fixture.invalid/logout">Blocked action</a>
    </main>`);
    const first=await obs();
    assert.match(first.text,/H1: Primary document/);
    assert.match(first.facts,/Verified body record/);
    assert.ok(!JSON.stringify(first).match(/PRIVATE-INPUT-CANARY|CANARY-HIDDEN|DISCLOSED-831/));
    assert.ok(!first.refs.some(r=>['Dangerous action','Blocked action','Post search','Unknown'].includes(r.label)));
    assert.equal(first.refs.filter(r=>r.label==='Duplicate').length,2);
    assert.ok(first.refs.some(r=>r.kind==='link'&&!('label' in r)),'Truncated names are ID-only, never exact locators');
    assert.equal(first.truncated,true);
    const a=id(first,'First source'),b=id(first,'Second source'),f=id(first,'Find record','search'),more=id(first,'More details','disclosure');
    id(first,'Accessible record');
    // Main-world script cannot read or replace the isolated observation.
    assert.equal(await main('!!window.veraBrowserSnapshot'),false);
    await main('window.veraBrowserSnapshot={elements:new Map()};window.veraBrowserRefCounter={prefix:"attacker",next:0};true');
    const again=await obs();
    assert.deepEqual(again.refs,first.refs);
    const filtered=await obs({query:'First source'});
    assert.equal(filtered.truncated,true);
    assert.equal(id(filtered,'First source'),a);
    assert.equal((await click(b)).code,'stale_ref');
    const unfiltered=await obs();
    assert.equal(id(unfiltered,'First source'),a);
    const b2=id(unfiltered,'Second source');assert.notEqual(b2,b);

    // Replaced node with identical label/href, redirected same node, and
    // relabelled node each invalidate their capability before any action.
    await main('const el=document.querySelector("#first");el.replaceWith(el.cloneNode(true));true');
    assert.equal((await click(a)).code,'stale_ref');
    let fresh=await obs();
    let a2=id(fresh,'First source');assert.notEqual(a2,a);
    assert.equal(id(fresh,'Second source'),b2);
    await main('document.querySelector("#first").href="https://fixture.invalid/changed";true');
    assert.equal((await click(a2)).code,'stale_ref');
    fresh=await obs();const a3=id(fresh,'First source');assert.notEqual(a3,a2);
    await main('document.querySelector("#first").textContent="Renamed source";true');
    assert.equal((await click(a3)).code,'stale_ref');
    fresh=await obs();const a4=id(fresh,'Renamed source');assert.notEqual(a4,a3);

    const searchId=id(fresh,'Find record','search');assert.notEqual(searchId,f,'Filtered refs cannot reclaim IDs');
    await main('document.querySelector("#site-search").action="/another";true');
    assert.equal((await run('fill',{element:searchId,submit:true,text:'public'})).code,'stale_element');
    fresh=await obs();assert.notEqual(id(fresh,'Find record','search'),searchId);
    const disclosure=id(fresh,'More details','disclosure');assert.notEqual(disclosure,more);
    assert.equal((await click(disclosure)).code,'changed');
    assert.equal((await click(a4)).code,'stale_ref','No action may use an invalidated snapshot before the new observation');
    fresh=await obs();
    assert.match(fresh.facts,/DISCLOSED-831/);
    assert.equal(id(fresh,'Renamed source'),a4);
    assert.notEqual(id(fresh,'More details','disclosure'),disclosure,'Opening changes disclosure semantics');
    assert.equal((await click('forged-id')).code,'stale_ref');
    assert.equal(await main('!!window.forbidden'),false);

    // Document epoch and URL are independent scope boundaries, even when
    // the same DOM object survives in a real isolated world.
    ++documentEpoch;
    assert.equal((await click(a4)).code,'stale_document');
    fresh=await obs();const a5=id(fresh,'Renamed source');assert.notEqual(a5,a4);
    await main('history.replaceState(null,"","#browser-stage2-test");true');
    assert.equal((await run('observe',{location:initialUrl})).code,'stale_document');
    assert.equal((await click(a5)).code,'stale_document');
    fresh=await obs();assert.notEqual(id(fresh,'Renamed source'),a5);
    assert.ok(fresh.url.endsWith('#browser-stage2-test'));
    // Native workflow returns a navigation target, never sends arbitrary events.
    assert.deepEqual(await click(id(fresh,'Renamed source')),{navigate:'https://fixture.invalid/changed'});
    assert.equal((await click(id(fresh,'Second source'))).code,'stale_ref');

    // Selected state has its own field, and a real CSS radio-tab transition
    // never calls onclick/onchange or exposes an inaccessible panel.
    await make(`<main><div role="tablist"><input type="radio" name="tabs" role="tab" id="one" aria-controls="p1" aria-label="Overview" checked>
      <input type="radio" name="tabs" role="tab" id="two" aria-controls="p2" aria-label="Data" onchange="window.forbidden=true"></div>
      <section id="p1" role="tabpanel" aria-labelledby="one"><p>Visible overview</p></section>
      <section id="p2" role="tabpanel" aria-labelledby="two"><p>RADIO-417</p></section></main>`);
    // The test chat's CSP can suppress style elements inserted via innerHTML.
    // Install this fixture-only CSS via CSSOM and assert the actual state before
    // judging whether the native observation leaked invisible content.
    await main('const css=new CSSStyleSheet();css.replaceSync("main:has(#one:not(:checked)) #p1{display:none!important}main:has(#two:not(:checked)) #p2{display:none!important}");document.adoptedStyleSheets=[...document.adoptedStyleSheets,css];true');
    assert.deepEqual(await main('["#p1","#p2"].map(q=>getComputedStyle(document.querySelector(q)).display==="none")'),[false,true],'CSS radio fixture must really hide its second panel');
    fresh=await obs();
    assert.equal(fresh.refs.find(r=>r.label==='Overview').selected,true);
    assert.ok(!JSON.stringify(fresh).includes('RADIO-417'));
    assert.equal((await click(id(fresh,'Data','tab'))).code,'changed');
    fresh=await obs();
    assert.equal(fresh.refs.find(r=>r.label==='Data').selected,true);
    assert.match(fresh.facts,/RADIO-417/);
    assert.equal(await main('!!window.forbidden'),false);

    // Same visible label in independent sibling regions: preserve actual
    // context, never borrow a sibling or hidden heading to guess a ref.
    await make(`<main><h1>Catalog</h1><section id="former"><h2>Past records</h2><a href="https://fixture.invalid/former">Details</a></section>
       <section id="latest"><div role="heading" aria-level="2">Present records</div><a href="https://fixture.invalid/latest">Details</a><a href="https://fixture.invalid/one">Unique link</a></section>
       <section><h2 hidden>HIDDEN-HEADING-827</h2><a href="https://fixture.invalid/no-heading">Details</a></section></main>`);
    fresh=await obs();
    const contextRefs=s=>s.refs.filter(r=>r.kind==='link'&&r.label==='Details');
    assert.deepEqual(contextRefs(fresh).map(r=>r.section),['Past records','Present records',undefined]);
    assert.ok(!fresh.refs.find(r=>r.label==='Unique link').section);
    assert.ok(!JSON.stringify(fresh).includes('HIDDEN-HEADING-827'));
    const prevIds=contextRefs(fresh).map(r=>r.element);
    await main('document.querySelector("main").append(document.querySelector("#former"));true');
    fresh=await obs();
    assert.deepEqual(contextRefs(fresh).map(r=>r.section),['Present records',undefined,'Past records']);
    assert.deepEqual(contextRefs(fresh).map(r=>r.element),[prevIds[1],prevIds[2],prevIds[0]]);
    await main('document.querySelector("#latest [role=heading]").textContent="Revised heading";true');
    fresh=await obs({query:'Details'});
    assert.deepEqual(contextRefs(fresh).map(r=>r.section),['Revised heading',undefined,'Past records']);
    assert.deepEqual(contextRefs(fresh).map(r=>r.element),[prevIds[1],prevIds[2],prevIds[0]]);
    await main('document.querySelector("#latest [role=heading]").hidden=true;true');
    fresh=await obs();
    assert.deepEqual(contextRefs(fresh).map(r=>r.section),[undefined,undefined,'Past records']);
    assert.deepEqual(contextRefs(fresh).map(r=>r.element),[prevIds[1],prevIds[2],prevIds[0]]);

    // Priority and deterministic caps even on huge, deeply nested/duplicated
    // catalogs: main content survives a thousand surrounding navigation links.
    await make(`<nav>${'<a href="https://fixture.invalid/nav">Navigation</a>'.repeat(2500)}</nav><main><h1>Essential record</h1>
      <p>FACT-341</p>${'<a href="https://fixture.invalid/entry">Entry</a>'.repeat(50)}
      ${'<div></div>'.repeat(2500)}<p>OUTSIDE-BUDGET-671</p></main>`);
    fresh=await obs();assert.equal(fresh.truncated,true);assert.equal(fresh.refs.length,22);
    assert.match(fresh.text,/H1: Essential record/);assert.match(fresh.facts,/FACT-341/);
    assert.ok(!JSON.stringify(fresh).includes('OUTSIDE-BUDGET-671'));
    await make('<header><div>NOT-EVIDENCE advertising banner</div></header><main><h1><span>Long heading-only NOT-EVIDENCE claim</span></h1><div>Plain visible text record PLAIN-741.</div><div hidden>HIDDEN-FACT-777</div><div id="css-hidden"><span>CSS-HIDDEN-FACT-951 is not visible.</span></div><details><summary><span>Long unopened NOT-EVIDENCE summary</span></summary><p>NEVER-EXPOSE-CLOSED</p></details><nav><div>NOT-EVIDENCE navigation entry</div></nav><ul><li><a href="https://fixture.invalid/list">NOT-EVIDENCE link-only row</a></li><li>Actual source prose <a href="https://fixture.invalid/ref">with reference</a>.</li></ul></main>');
    await main('document.querySelector("#css-hidden").style.opacity="0";true');
    assert.equal(await main('getComputedStyle(document.querySelector("#css-hidden")).opacity'),'0');
    fresh=await obs();
    assert.match(fresh.facts,/PLAIN-741/);
    assert.match(fresh.facts,/Actual source prose/);
    assert.ok(!fresh.facts.includes('NOT-EVIDENCE')&&!/HIDDEN-FACT-777|CSS-HIDDEN-FACT-951|NEVER-EXPOSE-CLOSED/.test(JSON.stringify(fresh)));
    await make('<main><h1>Manual verification</h1><form id="captcha-form"><input type=password value=NEVER-EXPOSE></form></main>');
    assert.deepEqual(await run('observe'),{code:'needs_user'});
    // Ordinary native preview still returns its original plain snapshot format.
    await make('<main><h1>Fixture heading</h1><button>Preview button</button></main>');
    const legacy=await run('observe',{workflow:false});
    assert.match(legacy.text,/Fixture heading/);assert.match(legacy.text,/button: Preview button/);
    assert.equal(legacy.refs,undefined);
    assert.equal(await main('location.origin'),origin);
});
