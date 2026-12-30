// End-to-end desktop smoke: real chat + Rust + WebView2, synthetic local search engines,
// publishers and model. No credentials, real model, or live search service required.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const http = require('node:http');
const { once } = require('node:events');
const path = require('node:path');
const { desktop, until } = require('./webview2.cjs');
const { readMessages } = require('./profile-fixture.cjs');

const composer = '.vera-workspace-composer-input';
const hosts = ['harbor-atlas.test', 'mesa-catalog.test'];
const urls = hosts.map(h => 'https://' + h + '/catalog');
const facts = ['Aster Lantern', 'Ember Compass'];
const cookie = 'manual_profile=SMOKE_ONLY';
const engines = ['/search.brave.com/search', '/lite.duckduckgo.com/lite/'];
const denied = 'https://excluded.test/no';
const decoy = 'UNVERIFIED_SERP_ONLY';
const questions = {
    fast: 'Harbor catalog', empty: 'Архив обсерватории', down: 'Observatory catalog',
    broken: 'Northern observatory', excluded: 'Excluded catalog',
    sensitive: 'Shared catalog', full: 'Observatory atlas', implicit:'Астер', canonical:'Архив телескопа', 'changed-query':'Original catalog', 'changed-path':'Original public archive', 'extra-query':'Public catalog lookup', 'repeated-document':'Catalog record', 'client-redirect':'Public instrument catalog', 'nested-document':'Public source inventory', 'remote403':'Public instrument records', 'remote429':'Public observatory records', challenge: 'Public instrument catalog', 'challenge-redirect':'Public archive lookup', cooldown: 'Different public catalog', cancel: 'Old observatory catalog',
};

async function submit(chat, prompt) {
    await until(() => chat.evaluate(`!!document.querySelector('${composer}:enabled')`), 'Composer ready');
    await chat.evaluate(`(() => {
        const input = document.querySelector('${composer}'); input.focus();
        Object.getOwnPropertyDescriptor(Object.getPrototypeOf(input), 'value').set.call(input,${JSON.stringify(prompt)});
        input.dispatchEvent(new Event('input',{bubbles:true}));
    })()`);
    await until(() => chat.evaluate(`document.querySelector('${composer}').value === ${JSON.stringify(prompt)}`), 'Draft ready');
    await chat.evaluate(`document.querySelector('${composer}').form.requestSubmit()`);
}

async function fixture(t, language) {
    let mode, app, pending;
    const calls = [], payloads = [], manual = [];
    const server = http.createServer(async (req, res) => {
        const u = new URL(req.url, 'http://fixture');
        const p = u.pathname;
        const html = text => res.writeHead(200, {'Content-Type': 'text/html; charset=utf-8'}).end(text);
        if (p === '/v1/models') return res.writeHead(200, {'Content-Type':'application/json'}).end(JSON.stringify({data:[{id:'fixture'}]}));
        if (p === '/v1/chat/completions') {
            let body = ''; for await (const chunk of req) body += chunk;
            const payload=JSON.parse(body); payloads.push(payload);
            if(mode==='implicit' && payload.tools?.some(t=>t.function?.name==='web_search')) {
                const tool={index:0,id:'lookup1',type:'function',function:{name:'web_search',arguments:JSON.stringify({query:questions.implicit})}};
                const events=[{delta:{tool_calls:[tool]}},{delta:{},finish_reason:'tool_calls'}];
                return res.writeHead(200,{'Content-Type':'text/event-stream'}).end(events.map(c=>'data: '+JSON.stringify({choices:[c]})+'\n\n').join('')+'data: [DONE]\n\n');
            }
            const delta = {choices:[{delta:{content:facts.join('. ') + '.'}, finish_reason:'stop'}]};
            return res.writeHead(200, {'Content-Type':'text/event-stream'}).end('data: '+JSON.stringify(delta)+'\n\ndata: [DONE]\n\n');
        }
        if (p === '/manual-start') return res.writeHead(302, {'Set-Cookie':cookie+'; Path=/', Location:'/manual-tab'}).end();
        if (p === '/manual-tab') { manual.push(req.headers.cookie || ''); return html('<title>Original manual tab</title>'); }
        const query = u.searchParams.get('q');
        const event = {p, query, raw:req.url, cookie:req.headers.cookie || '', closed:false, at:performance.now()};
        calls.push(event);
        res.once('close', () => {event.closed = true;});
        const link = (url, i) => '<a class="result-link" href="'+url+'"><h3>Catalog '+i+'</h3></a>';
        if (engines.includes(p)) {
            if (mode === 'fast' || mode === 'broken' || mode === 'excluded') {
                const results = mode === 'fast' ? urls : mode === 'broken' ? ['https://'+hosts[0]+'/unavailable'] : [denied];
                return html('<div class="snippet">'+results.map(link).join('')+'</div>');
            }
            if (mode === 'down') return res.writeHead(502).end();
            return html('<main>No matching results</main>');
        }
        if (p === '/browser-search') {
            if (mode === 'cancel') { pending = res; return; }
            if (mode === 'client-redirect') return html('<title>Script transition</title><script>location.replace("/browser-search?q='+encodeURIComponent(query)+'&extra=1")</script>');
            if (mode === 'remote403' || mode === 'remote429') return res.writeHead(mode==='remote403'?403:429).end('Synthetic provider refusal');
            // Canonical encoding may change on a single server redirect, but
            // never the decoded query, path, extra parameters or document identity.
            if (mode === 'canonical' && req.url.includes('+'))
                return res.writeHead(302,{Location:'/browser-search?q='+encodeURIComponent(query)}).end();
            const rejected={
                'changed-query':'/browser-search?q=Unrequested+query',
                'changed-path':'/blocked-search-path?q='+encodeURIComponent(query),
                'extra-query':req.url+'&extra=1',
                'repeated-document':req.url,
            }[mode];
            if (rejected) return res.writeHead(302,{Location:rejected}).end();
            if (mode === 'challenge-redirect') return res.writeHead(302,{Location:'/sorry/index?q='+encodeURIComponent(query)}).end();
            if (mode === 'challenge') return html('<title>Unusual traffic</title><main>Our systems have detected unusual traffic. Verify you are human.</main><form id="captcha-form"></form>');
            // The raw response has no result anchors. Only a rendering engine can discover them.
            const candidates = [urls[0], urls[0], denied, 'http://127.0.0.1/private-canary', urls[1]];
            return html('<!doctype html><meta charset="utf-8"><title>Catalog</title><img src="/blocked-subresource.png">'+
                (mode==='nested-document'?'<iframe src="/browser-search?q='+encodeURIComponent(query)+'"></iframe>':'')+
                '<main id="search">'+decoy+'</main><script>'+
                'for (const [i,url] of '+JSON.stringify(candidates)+'.entries()) {'+
                'const a=document.createElement("a"), h=document.createElement("h3");a.href=url;h.textContent="Reference "+i;'+
                'a.append(h);document.querySelector("#search").append(a);}</script>');
        }
        const i = hosts.findIndex(host => p === '/'+host+'/catalog');
        if (i >= 0) return html('<title>'+['Harbor Atlas','Mesa Catalog'][i]+'</title><article><p>'+
            facts[i]+' is the instrument listed in the public observatory catalog. The archive documents its acquisition and field history.</p></article>');
        if (p.endsWith('/unavailable')) return res.writeHead(503).end();
        return res.writeHead(404).end();
    });
    t.after(async () => {
        if (pending && !pending.destroyed) pending.end();
        await app?.stop();
        if (server.listening) { server.closeAllConnections(); await new Promise(resolve => server.close(resolve)); }
    });
    server.listen(0, '127.0.0.1'); await once(server, 'listening');
    const port = server.address().port, origin = 'http://127.0.0.1:'+port;
    app = await desktop('window.__veraTestRenderer = true;', {
        args:['--rust-chat'], environment:root=>({
            VERA_RUST_CHAT_PROFILE:root, VERA_RUST_CHAT_MODEL:'fixture', VERA_RUST_CHAT_URL:origin+'/v1',
            VERA_SMOKE_WEB_FIXTURE:origin, VERA_BROWSER_FIXTURE_PORT:String(port),
        }),
        seed:async directory=>{
            const data = path.join(directory,'Vera','data'); await fs.mkdir(data,{recursive:true});
            await fs.writeFile(path.join(data,'config.json'),JSON.stringify({
                web_search:{allowed_domains:[...hosts,'www.google.com'],max_sources:2,page_timeout_sec:2},
                audio:{voice_enabled:false,wake_enabled:false},tts:{speak_responses:'off'},
                ...(language?{interface:{language}}:{}),
            }));
        },
    });
    const data = path.join(app.directory,'Vera','data'), chat = await app.view('chat');
    const session = () => chat.evaluate("localStorage.getItem('vera_active_session_id')");
    const state = (sid, command) => chat.evaluate(`window.__TAURI_INTERNALS__.invoke('browser_command',${JSON.stringify({session:sid,command})})`);
    async function begin(kind) {
        mode = kind;
        const marker = performance.now(), old = calls.length, llm = payloads.length, sid = await session();
        const lastId = sid ? readMessages(data,sid).at(-1)?.id ?? 0 : 0;
        const q = questions[kind];
        await submit(chat,(kind === 'implicit' ? 'Сравни Астер и конкурентов по ассортименту' : (kind === 'empty' || kind==='canonical' || language==='ru') ? 'Найди в интернете «'+q+'».' : 'Search the web for "'+q+'".')+
            (kind === 'fast' ? ' Answer briefly. PRIOR_SESSION_CANARY' : kind === 'sensitive' ? ' My private notes are unrelated.' : ''));
        return {old,llm,lastId,marker,q,kind};
    }
    async function finish(turn) {
        const row = await until(async () => {
            const sid = await session();
            return sid && readMessages(data,sid).find(r=>r.role==='assistant' && r.id>turn.lastId);
        }, 'Persisted answer for '+turn.kind, 30000);
        const hits = calls.slice(turn.old), browser = hits.filter(e=>e.p==='/browser-search');
        for (const e of hits.filter(e=>engines.includes(e.p)||e.p==='/browser-search')) {
            assert.equal(e.query,turn.q,'Only the current public query leaves the process');
        }
        const publishers = hits.filter(e=>hosts.some(h=>e.p==='/'+h+'/catalog'));
        assert.ok(!hits.some(e=>/excluded\.test|private-canary|blocked-subresource|blocked-search-path|\/sorry\//.test(e.p)),'Blocked candidate was never fetched');
        assert.ok(browser.every(e=>!e.cookie.includes(cookie)),'Manual browser cookie was not transmitted');
        const receipts=JSON.parse(row.metadata_json||'{}').tool_receipts||[];
        const receipt=receipts.find(r=>r.name==='web_search');
        const safeContent=String(row.content||'').replace(/(?:[A-Za-z]:[\\/]|\/(?:Users|home)\/)[^\r\n\x22]*/g,'[local path]').replace(/https?:\/\/[^\s]+/g,'[URL]').slice(0,320);
        assert.ok(receipt,'Expected actual web_search receipt: '+JSON.stringify({fixture:turn.kind,content:safeContent,
            receipts:receipts.map(({name,outcome,error_code})=>({name,outcome,error_code})),http_requests:hits.length,model_calls:payloads.length-turn.llm}));
        const llm=payloads.length-turn.llm, elapsed=Math.round(performance.now()-turn.marker);
        t.diagnostic(JSON.stringify({fixture:turn.kind,loopback_ms:elapsed,http_engines:hits.filter(e=>engines.includes(e.p)).length,browser:browser.length,publishers:publishers.length,model_calls:llm}));
        return {browser,publishers,llm,row,receipt,hits,elapsed};
    }
    return {app,chat,origin,calls,manual,session,state,begin,finish,payloads};
}

function verified(f, result, browserCount, rounds=1) {
    assert.equal(result.receipt.outcome,'ok');
    assert.equal(result.browser.length,browserCount);
    assert.deepEqual(result.publishers.map(e=>e.p).sort(), hosts.map(h=>'/'+h+'/catalog').sort(), 'Each distinct publisher was read exactly once');
    assert.equal(result.llm,rounds,'Verification and browser fallback add no model round');
    const synthesis = f.payloads.at(-1), evidence = synthesis.messages.filter(m=>m.role==='tool').map(m=>m.content).join(' ');
    if(rounds===1) assert.equal(synthesis.tool_choice,'none');
    for (const [i,fact] of facts.entries()) {
        assert.ok(evidence.includes(fact),'Article-only fact absent from model evidence');
        assert.ok(result.row.content.includes(urls[i]),'Answer lacks verified source');
    }
    assert.ok(!evidence.includes(decoy),'SERP text cannot become article evidence');
}

test('Chat: direct search stays cheap; rendered fallback reads verified sources but preserves the user tab and cookies', {timeout:110000}, async t=>{
    const f=await fixture(t);
    const fast=await f.finish(await f.begin('fast'));
    verified(f,fast,0);
    assert.equal(fast.hits.filter(e=>engines.includes(e.p)).length,1,'No DDG after a useful Brave response');
    const sid=await f.session(), hide={type:'layout',bounds:null};
    await assert.rejects(fs.access(path.join(f.app.directory,'profile','SearchWebView2')),{code:'ENOENT'});
    const before=await f.state(sid,hide);
    assert.equal(before.tabs.length,0);
    const manual=await f.state(sid,{type:'open',url:f.origin+'/manual-start'});
    await until(()=>f.manual.some(v=>v.includes(cookie)),'User tab has a real, distinct test cookie');
    for (const kind of ['empty','down','broken','canonical','nested-document']) {
        const result=await f.finish(await f.begin(kind));
        verified(f,result,kind==='canonical'?2:1);
        if(kind==='canonical') {
            assert.ok(result.browser[0].raw.includes('+'),'original query uses form encoding');
            assert.ok(result.browser[1].raw.includes('%20'),'one canonical redirect uses equivalently decoded spaces');
        }
        assert.equal(result.hits.filter(e=>engines.includes(e.p)).length,kind==='broken'?1:2);
        const snapshot=await f.state(sid,hide);
        assert.deepEqual(snapshot.tabs.map(t=>t.id),[manual.tabId]);
        assert.equal(snapshot.active,manual.tabId);
        assert.equal(snapshot.tabs[0].url,f.origin+'/manual-tab');
    }
});

test('Chat: a model-selected public lookup also recovers without an extra inference', {timeout:50000},async t=>{
    const f=await fixture(t),result=await f.finish(await f.begin('implicit'));
    verified(f,result,1,2); // Original model tool selection + ordinary final answer.
    assert.ok(f.payloads[0].tools.some(t=>t.function?.name==='web_search'));
});

test('Chat: domain exclusions, challenge and cooldown cannot manufacture a sourced answer', {timeout:90000}, async t=>{
    const f=await fixture(t);
    for (const [kind,attempts] of [['excluded',0],['sensitive',0],['full',0],['challenge',1],['cooldown',0]]) {
        const sid=await f.session(), hide={type:'layout',bounds:null}, reserved=[];
        if(kind==='full') {
            await f.state(sid,hide);
            for(let i=0;i<3;i++) reserved.push((await f.state(sid,{type:'open',url:null})).tabId);
        }
        const result=await f.finish(await f.begin(kind));
        if(kind==='full') {
            assert.deepEqual((await f.state(sid,hide)).tabs.map(t=>t.id),reserved);
            for(const tabId of reserved) await f.state(sid,{type:'close',tabId});
        }
        assert.notEqual(result.receipt.outcome,'ok');
        assert.equal(result.browser.length,attempts);
        assert.equal(result.llm,0);
        assert.equal(result.publishers.length,0);
        assert.ok(!result.row.content.includes(decoy));
        assert.ok(!urls.some(url=>result.row.content.includes(url)));
    }
});

test('Chat: Stop aborts a pending native fallback and leaves the next search usable', {timeout:75000}, async t=>{
    const f=await fixture(t);
    await f.begin('cancel');
    const visit=await until(()=>f.calls.find(e=>e.p==='/browser-search'),'Pending search navigation',20000);
    const stop='button[aria-label="Остановить ответ"]:enabled,button[aria-label="Stop response"]:enabled';
    await until(()=>f.chat.evaluate('!!document.querySelector('+JSON.stringify(stop)+')'),'Stop control');
    const start=performance.now();
    await f.chat.evaluate('document.querySelector('+JSON.stringify(stop)+').click()');
    await until(()=>visit.closed,'Stopped request released the loopback connection',5000);
    assert.equal(f.payloads.length,0);
    assert.equal(f.calls.filter(e=>e.p==='/browser-search').length,1);
    assert.ok(!f.calls.some(e=>hosts.some(h=>e.p.includes(h))),'No late article fetch');
    t.diagnostic('Stop to HTTP connection closed (loopback): '+Math.round(performance.now()-start)+' ms');
    await until(()=>f.chat.evaluate('!document.querySelector('+JSON.stringify(stop)+')'),'Previous turn stopped');
    verified(f,await f.finish(await f.begin('fast')),0);
});

test('Chat: switching sessions during a pending fallback releases the search and keeps both user tabs', {timeout:95000}, async t=>{
    const f=await fixture(t), chat=f.chat, data=path.join(f.app.directory,'Vera','data');
    const hide={type:'layout',bounds:null};
    const newChat=async()=>{
        if(await chat.evaluate("document.querySelector('#sessions-drawer')?.getAttribute('aria-hidden') !== 'false'"))
            await chat.evaluate("document.querySelector('#open-sessions-drawer')?.click()");
        await until(()=>chat.evaluate("!!document.querySelector('.session-new-button:not(:disabled)')"),'New-chat sidebar control');
        await chat.evaluate("document.querySelector('.session-new-button').click()");
        await until(async()=>!(await f.session()),'Empty new chat');
    };
    const switchTo=async sid=>{
        await until(()=>chat.evaluate("document.querySelectorAll('.session-row-main').length===2 && !!document.querySelector('.session-row.active .session-row-main')"),'Two real sessions in sidebar');
        await chat.evaluate("document.querySelector('.session-row:not(.active) .session-row-main').click()");
        await until(async()=>await f.session()===sid,'Sidebar switched the real chat');
    };
    const manualTab=async sid=>{
        await f.state(sid,hide);
        const tab=await f.state(sid,{type:'open',url:f.origin+'/manual-start'});
        await until(async()=>{
            const snap=await f.state(sid,hide);
            return snap.tabs.find(t=>t.id===tab.tabId && t.url===f.origin+'/manual-tab');
        },'Manual tab ready');
        return tab.tabId;
    };
    const preserved=async(sid,tabId)=>{
        const snap=await f.state(sid,hide);
        assert.deepEqual(snap.tabs.map(t=>t.id),[tabId]);
        assert.equal(snap.active,tabId);
        assert.equal(snap.tabs[0].url,f.origin+'/manual-tab');
    };
    verified(f,await f.finish(await f.begin('fast')),0);
    const a=await f.session(), tabA=await manualTab(a);
    await newChat();
    await submit(chat,'Hello from a different conversation.');
    const b=await until(async()=>{
        const id=await f.session();
        return id && id!==a && readMessages(data,id).some(r=>r.role==='assistant') && id;
    },'Second chat has its own persisted answer',20000);
    const tabB=await manualTab(b), savedB=readMessages(data,b);
    assert.ok(!savedB.some(row=>urls.some(url=>row.content.includes(url))));
    await switchTo(a);
    await preserved(a,tabA);
    const turn=await f.begin('cancel');
    const visit=await until(()=>f.calls.slice(turn.old).find(e=>e.p==='/browser-search'),'Fallback awaiting its document',20000);
    const started=performance.now();
    await switchTo(b);
    await until(()=>visit.closed,'Session switch closes the native fallback connection',5000);
    t.diagnostic('Session switch to closed loopback connection: '+Math.round(performance.now()-started)+' ms');
    await preserved(b,tabB);
    await until(()=>chat.evaluate("!document.querySelector('.session-row:not(.active) .session-status-dot.working')"),'Original session no longer working');
    assert.deepEqual(readMessages(data,b),savedB,'No late user message, response or tool receipt entered the second conversation');
    assert.equal(f.payloads.length-turn.llm,0);
    assert.ok(!f.calls.slice(turn.old).some(e=>hosts.some(h=>e.p.includes(h))),'Switched-away search made no article request');
    assert.ok(!await chat.evaluate(`document.querySelector('.vera-workspace-messages')?.textContent.includes(${JSON.stringify(turn.q)})`),'No switched-away query appeared in second chat');
    // A canceled WebView2 must relinquish the single native search slot without
    // starting the failure cooldown. A new search in the active session can
    // immediately create and close its own temporary view.
    verified(f,await f.finish(await f.begin('empty')),1);
    await preserved(b,tabB);
    await switchTo(a);
    await preserved(a,tabA);
    assert.ok(!readMessages(data,a).some(r=>r.id>turn.lastId && r.role==='assistant' && urls.some(url=>r.content.includes(url))),
        'The canceled search did not acquire or falsely cite any publisher');
});

function rejectedBrowserResult(result, message) {
    assert.notEqual(result.receipt.outcome,'ok');
    assert.equal(result.receipt.error_code,'invalid_source','Original HTTP search failure remains the tool receipt');
    assert.equal(result.browser.length,1,'One initial document only; forbidden target was not requested');
    assert.equal(result.llm,0);
    assert.equal(result.publishers.length,0);
    assert.ok(!urls.some(url=>result.row.content.includes(url)));
    assert.ok(result.row.content.includes(message),result.row.content);
}

for(const kind of ['changed-query','changed-path','extra-query','repeated-document','client-redirect']) {
    test('Chat: browser policy rejects '+kind+' without fetching the new document', {timeout:50000},async t=>{
        const f=await fixture(t,'en'),result=await f.finish(await f.begin(kind));
        rejectedBrowserResult(result,"The browser's security policy stopped the backup search.");
    });
}

for(const language of ['ru','en']) {
    const notes=language==='ru'
        ?{challenge:'Google требует ручной проверки.','challenge-redirect':'Google требует ручной проверки.',remote403:'Google вернул встроенному браузеру HTTP 403.',remote429:'Google вернул встроенному браузеру HTTP 429.'}
        :{challenge:'Google requires manual verification.','challenge-redirect':'Google requires manual verification.',remote403:'Google returned HTTP 403 to the built-in browser.',remote429:'Google returned HTTP 429 to the built-in browser.'};
    for(const kind of ['challenge','challenge-redirect','remote403','remote429']) {
        test('Chat: distinguishes original search failure from '+kind+' ('+language+')', {timeout:50000},async t=>{
            const f=await fixture(t,language), result=await f.finish(await f.begin(kind));
            rejectedBrowserResult(result,notes[kind]);
            assert.match(result.row.content,language==='ru'?/обычн.*вкладк|ручн.*проверк/i:/normal (?:browser )?tab|regular (?:browser )?tab|manual verification|check yourself/i);
        });
    }
}
