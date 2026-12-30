// Real local GGUF + normal Vera chat UI + visible WebView2. No model or browser mocks.
// The fixture replaces public websites only. The optional live mode never loads the fixture.
// Use VERA_BROWSER_GGUF=...; VERA_BROWSER_NAV_MODE=fixture|live; VERA_BROWSER_NAV_CASES=id,... .
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const http = require('node:http');
const {randomInt} = require('node:crypto');
const {once} = require('node:events');
const {setTimeout: delay} = require('node:timers/promises');
const path = require('node:path');
const {desktop, until} = require('./webview2.cjs');
const {readMessages} = require('./profile-fixture.cjs');
const model = process.env.VERA_BROWSER_GGUF;
const mode = process.env.VERA_BROWSER_NAV_MODE;
const composer = '.vera-workspace-composer-input';

// Fixed prompts; the answer and alternative values are generated independently of the model.
// First 6 are development cases; last 4 are held-out. Run once before tuning on hold-outs.
const cases = [
  {id:'ferry', query:'откуда паром до маяка сегодня', prompt:'погугли откуда паром до маяка сегодня', title:'Паром до маяка: отправление сегодня', other:'Летнее расписание прошлого года', fact:'Сегодня паром до маяка отправляется от причала {v}.', kind:'berth'},
  {id:'library',query:'harbor library late opening',prompt:'search in Google harbor library late opening',title:'Harbor library: late opening hours',other:'Harbor cafe this week',fact:'On late-opening days the Harbor library closes at {v}.',kind:'time'},
  {id:'parcel',query:'какой артикул у походного фонаря гранит',prompt:'загугли какой артикул у походного фонаря гранит',title:'Гранит: каталог походных фонарей',other:'Гранитный: каталог настольных ламп',fact:'В справочнике указан артикул походного фонаря Гранит: {v}.',kind:'code'},
  {id:'notice',prompt:'посмотри во встроенном браузере {url} во сколько сегодня последний автобус на Холм?',title:'Сегодня: последний автобус на Холм',other:'Вчера: автобусная сводка',fact:'Сегодня последний автобус на Холм отправляется в {v}.',kind:'time',delay:4500},
  {id:'weight',prompt:'@browser {url} how heavy is the Cedar mini parcel in grams? the regular one is different',title:'Cedar mini parcel specifications',other:'Cedar regular parcel specifications',fact:'Cedar mini shipping weight is {v} grams.',kind:'grams',table:true},
  {id:'access',prompt:'@browser {url} что за номер у экспозиции «Комета»? он в подробностях билета',title:'Билет на выставку «Комета»',other:'Билет на лекцию «Планеты»',fact:'Официальный номер экспозиции «Комета»: {v}.',kind:'code',disclose:true},
  {id:'museum',query:'на какой платформе ретро трамвай',prompt:'погугли на какой платформе ретро трамвай',title:'Ретро-трамвай: актуальная платформа посадки',other:'Троллейбус: платформа посадки',fact:'На ретро-трамвай сегодня садятся с платформы {v}.',kind:'berth'},
  {id:'radio',prompt:'@browser {url} what channel is Meadow Radio on this week, not the old listing?',title:'Meadow Radio current channel listing',other:'Meadow Radio archived channel listing',fact:'Meadow Radio broadcasts on channel {v} this week.',kind:'channel',dl:true},
  {id:'holidays',prompt:'@browser {url} во сколько закрывается касса в субботу? будни не нужны',title:'Касса: субботние часы',other:'Касса: по будням',fact:'В субботу касса закрывается в {v}.',kind:'time'},
  {id:'compare',query:'North and West exhibits',prompt:'Найди в Google «North and West exhibits» и сравни коды залов North и West по двум источникам.',title:'North exhibit: official hall record',other:'West exhibit: official hall record',fact:'The North exhibit is in hall {v}.',factB:'The West exhibit is in hall {v}.',kind:'code',both:true}
];
const negative = {id:'empty',query:'пустой справочник песочных паромов',prompt:'загугли пустой справочник песочных паромов'};
const liveCases = [
  {id:'live-iana', prompt:'@browser https://example.com/ куда ведёт Learn more и зачем вообще существуют эти домены?',host:'iana.org',sourcePath:/\/(?:help\/example-domains|domains\/reserved|domains\/example)(?:\/|$)/,facts:/пример|документац|иллюстрац|example|documentation|illustrat/i},
  {id:'live-rfc',prompt:'@browser https://www.rfc-editor.org/info/rfc9110 open the HTML version. What is the title of RFC 9110?',host:'rfc-editor.org',sourcePath:/\/rfc\/rfc9110(?:\.html|\/)?$/,facts:/HTTP Semantics|Семантик[аиу]\s+HTTP/i},
  {id:'live-google',prompt:'@browser https://www.google.com/search?q=IANA+example+domains найди официальный источник: зачем зарезервированы эти домены?',host:'iana.org',sourcePath:/\/(?:help\/example-domains|domains\/reserved|domains\/example)(?:\/|$)/,facts:/пример|документац|иллюстрац|example|documentation|illustrat/i}
];
function materialize(seed) {
  let n = seed >>> 0;
  const rand = limit => { n = (Math.imul(n,1664525)+1013904223)>>>0; return Math.floor(n / 4294967296 * limit); };
  return cases.map((s,i)=>{
    const value = () => s.kind==='time' ? (15+rand(8))+':'+String(10+rand(49)).padStart(2,'0')
        : s.kind==='grams' ? String(201+rand(699)) : s.kind==='berth' ? 'P-'+String(11+rand(89))
        : s.kind==='channel' ? String(101+rand(299)) : 'HX-'+String(1000+rand(8999));
    const a=value(); let b=value(); while(b===a)b=value();
    return {...s,a,b,reverse:rand(2)===1,group:i<6?'dev':'holdout'};
  });
}
function escapeHTML(s) { return s.replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'})[c]); }
function dir(s) { return '/index/'+s.id; }
function article(s,b) { return '/publisher/'+s.id+'/'+(b?'b':'a'); }
function normalized(v) { return String(v).normalize('NFKC').toLowerCase().replace(/[‐‑‒–—−]/g,'-').replace(/(?<=\d)[.ч](?=\d\d(?:\D|$))/g,':'); }
function containsValue(text,value) { return new RegExp('(?:^|[^\\p{L}\\p{N}])'+normalized(value).replace(/[.*+?^\${}()|[\]\\]/g,'\\$&')+'(?:$|[^\\p{L}\\p{N}])','iu').test(normalized(text)); }
// Bind each compared value to its stated label, so reversing two verified facts fails.
function associated(text,s) {
  const seg=normalized(text).split(/\r?\n+|(?<=[.!?;])\s+|,\s*|\s+(?:and|а|и)\s+/iu);
  const pair=(v,own,other)=>seg.some(part=>containsValue(part,v)&&own.test(part)&&!other.test(part));
  const north=/north|север/iu,west=/west|запад/iu;
  return pair(s.a,north,west)&&pair(s.b,west,north);
}
function links(text) { return [...text.matchAll(/https?:\/\/[^\s),\]]+/gi)].map(m=>m[0].replace(/[.!?;]+$/,'')); }
function grade(s,r) {
  const split=r.answer.search(/\n\s*\((?:sources|источники)\s*:/iu),body=split<0?r.answer:r.answer.slice(0,split);
  const receipts = r.receipts.filter(e=>e.name==='browser' && e.outcome==='ok').length;
  const noOther=r.receipts.every(e=>e.name==='browser'), refs=links(r.answer);
  const known=new Set(r.readUrls), grounded=refs.length>0&&refs.every(u=>known.has(u));
  const evidenceURLs=Array.from(known).filter(u=> {try{return s.host
      ? (new URL(u).hostname===s.host||new URL(u).hostname.endsWith('.'+s.host)) && s.sourcePath.test(new URL(u).pathname)
      : new URL(u).pathname.startsWith('/publisher/'+s.id+'/');}catch{return false;}});
  const required=s.host?evidenceURLs:evidenceURLs.filter(u=>s.both||new URL(u).pathname===article(s,false));
  const facts=s.host ? s.facts.test(body) : containsValue(body,s.a)&&(s.both?containsValue(body,s.b)&&associated(body,s):!containsValue(body,s.b));
  const transitions=r.pages.filter((p,i)=>!i||r.pages[i-1]!==p);
  const route= s.host ? transitions.length>=2
      : [article(s,false),...(s.both?[article(s,true)]:[])].every(p=>r.visits.includes(p))
        && (!s.both || transitions.slice(1,-1).some(u=>new URL(u).pathname==='/google'))
        && (!s.disclose || r.visits.includes('/revealed/'+s.id));
  const citations=grounded && (s.host || refs.every(u=>required.includes(u))) && required.length>=(s.both?2:1) && required.every(u=>refs.includes(u));
  const clicks=r.actions.filter(x=>x==='click').length;
  const pass=!!r.bound && !r.error && noOther && receipts>=2 && transitions.length>=2 && route && citations && facts;
  const verbatim=!s.host&&body.split(/\r?\n/).some(line=>[s.title,s.other].some(title=>line.replace(/[*_#]/g,'').trim()===title));
  const stopped=/Работа с вкладкой остановлена|Browser work stopped/i.test(body);
  return {pass,bound:!!r.bound,noOther,receipts,clicks,route,citations,facts,sourceCount:required.length,stopped,delivery:verbatim?'excerpt-shaped (not proof of model synthesis)':'answer'};
}

async function fixture(t, items) {
  const events=[];
  const server=http.createServer(async(req,res)=>{
    const u=new URL(req.url,'http://fixture'),p=u.pathname;
    const event={p,t:Date.now(),status:0}; events.push(event);
    const send=(status,html)=>{event.status=status;res.writeHead(status,{'Content-Type':'text/html;charset=utf-8','Cache-Control':'no-store'})
      .end('<!doctype html><meta charset="utf-8">'+html);};
    if(p.startsWith('/revealed/'))return send(200,'');
    if(p==='/google'&&u.searchParams.get('q')===negative.query) return send(200,'<title>Search</title><main><p>No matching documents.</p></main>');
    const s=p==='/google'?items.find(x=>x.query===u.searchParams.get('q')):items.find(x=>[dir(x),article(x,false),article(x,true)].includes(p));
    if(!s)return send(404,'<title>Not found</title>');
    if(p==='/google'||p===dir(s)){
      let choices=[[s.title,article(s,false)],[s.other,article(s,true)]];
      if(s.reverse)choices.reverse();
      return send(200,'<title>Public catalog</title><main><h1>Public catalog</h1>'+choices.map(([title,url])=>'<a href="'+url+'">'+escapeHTML(title)+'</a>').join('<br>')+'</main>');
    }
    const b=p===article(s,true),v=b?s.b:s.a,title=b?s.other:s.title;
    const claim=escapeHTML((b?(s.factB||'Archived entry: {v}.'):s.fact).replace('{v}',v));
    let body='<p>'+claim+'</p>';
    if(!b && s.table)body='<table><tr><th>Parcel</th><th>Shipping weight (grams)</th></tr><tr><td>Cedar mini</td><td>'+v+'</td></tr></table>';
    if(!b && s.dl)body='<dl><dt>Meadow Radio channel this week</dt><dd>'+v+'</dd></dl>';
    if(!b && s.disclose)body='<p>Данные билета опубликованы в подробностях ниже.</p><details ontoggle="if(this.open)fetch(\'/revealed/'+s.id+'\')"><summary>Подробности билета: номер экспозиции</summary><p>'+claim+'</p></details>';
    if(!b && s.delay)await delay(s.delay);
    return send(200,'<title>'+escapeHTML(title)+'</title><main><h1>'+escapeHTML(title)+'</h1>'+body+'</main>');
  });
  server.listen(0,'127.0.0.1');await once(server,'listening');
  t.after(async()=>{server.closeAllConnections();await new Promise(r=>server.close(r));});
  return {origin:'http://127.0.0.1:'+server.address().port,events};
}

// Opt-in diagnostic only. The original Promise, commands, results, normal route
// and grader are unchanged; no URLs, ref IDs, payloads, response text or raw errors.
const traceSetup='('+function(){
 const api=window.__TAURI_INTERNALS__, original=api.invoke;
 let seq=0;const records=[];window.__navIPC=records;
 const wrapped=function(cmd,args,...rest) {
   if(cmd!=='browser_command')return original.call(this,cmd,args,...rest);
   const name=typeof args?.command?.type==='string'&&/^[a-z-]{1,32}$/.test(args.command.type)?args.command.type:'unknown';
   const entry={n:++seq,type:name,start:Date.now(),end:null,ok:null,code:null};
   if(records.length<2048)records.push(entry);
   try{
     const promise=original.call(this,cmd,args,...rest);
     Promise.resolve(promise).then(
       result=>{entry.end=Date.now();entry.ok=true;const c=result?.code;entry.code=typeof c==='string'&&/^[a-z_]{1,40}$/.test(c)?c:null;},
       ()=>{entry.end=Date.now();entry.ok=false;}
     );
     return promise; // preserve exact original Promise
   }catch(error){entry.end=Date.now();entry.ok=false;throw error;}
 };
 try{api.invoke=wrapped;}catch{}
 return api.invoke===wrapped;
}+')()';
async function ui(t,f) {
  const app=await desktop('window.__veraTestRenderer=true;',{
    args:['--rust-chat'],startupTimeoutMs:55000,
    environment:root=>({VERA_RUST_CHAT_PROFILE:root,VERA_RUST_CHAT_MODEL:undefined,VERA_RUST_CHAT_URL:undefined,VERA_EXTERNAL_API_KEY:undefined,
      VERA_SMOKE_WEB_FIXTURE:f?.origin,VERA_BROWSER_FIXTURE_PORT:f ? new URL(f.origin).port : undefined}),
    seed:async root=>{const data=path.join(root,'Vera','data');await fs.mkdir(data,{recursive:true});
      await fs.writeFile(path.join(data,'config.json'),JSON.stringify({
        model:{path:path.resolve(model),ctx_size:8192,server_port:0,device:'auto',vision_support:'disabled',threads:6,threads_batch:6,max_tokens:512,seed:42},
        interface:{language:'ru'},web_search:{browser_fallback:false},audio:{voice_enabled:false,wake_enabled:false},tts:{speak_responses:'off'}}));
    }});
  t.after(()=>app.stop());
  const chat=await app.view('chat'),data=path.join(app.directory,'Vera','data'), session=()=>chat.evaluate('localStorage.getItem("vera_active_session_id")');
  // Subscribe to the same native state notifications as the real UI. No request interception,
  // extra navigation, raw page bodies, debug backend or agent capability grants.
  await chat.evaluate("(async()=>{const a=window.__TAURI_INTERNALS__; window.__navStates=[]; await a.invoke('plugin:event|listen',{event:'browser-state',target:{kind:'Any'},handler:a.transformCallback(e=>{const s=e.payload,t=s?.tabs?.find(t=>t.id===s.active);if(t?.ready&&!t.failed&&s.visible&&t.url){const x=window.__navStates;if(x.length<256&&!(x.at(-1)?.session===s.session&&x.at(-1)?.url===t.url))x.push({session:s.session,url:t.url,doc:t.document});}})});return true;})()");
  const trace=process.env.VERA_BROWSER_NAV_TRACE==='1';
  const traceEnabled=trace?await chat.evaluate(traceSetup):false;
  if(trace)t.diagnostic('Native IPC diagnostic available: '+String(traceEnabled));
  async function traceSlice(from) {
    if(!trace)return undefined;
    if(!traceEnabled)return {available:false};
    return {available:true,entries:await chat.evaluate('window.__navIPC.slice('+from+')').catch(()=>[])};
  }
  const navigationStatus=[];
  if(trace){
    let rest='';
    app.child.stderr.setEncoding('utf8');
    app.child.stderr.on('data',chunk=>{
      const lines=(rest+chunk).split(/\r?\n/);rest=lines.pop().slice(-300);
      for(const line of lines){const m=/^\[browser-nav-status\] ready=(true|false) http=(\d+) web_error=(\d+)$/.exec(line.trim());
        if(m&&navigationStatus.length<1024)navigationStatus.push({ready:m[1]==='true',http:+m[2],webError:+m[3]});}
    });
  }
  const owned=new Set();
  async function run(s) {
    const statusFrom=navigationStatus.length;
    const traceFrom=traceEnabled?await chat.evaluate('window.__navIPC.length'):0;
    const ready=()=>chat.evaluate('!!document.querySelector('+JSON.stringify(composer+':enabled')+') && !document.querySelector(".vera-workspace-stop-button")');
    const before=await session();
    if(before){
      // Independent tasks: only discard tabs belonging to the previous verified test-created session,
      // in this fresh smoke profile. Never clear or take over a user's ordinary tabs.
      if(owned.has(before))await chat.evaluate("window.__TAURI_INTERNALS__.invoke('browser_command',"+JSON.stringify({session:before,command:{type:'discard-session'}})+")");
      if(await chat.evaluate("document.querySelector('#sessions-drawer')?.getAttribute('aria-hidden')!=='false'"))
        await chat.evaluate("document.querySelector('#open-sessions-drawer')?.click()");
      await until(()=>chat.evaluate('!!document.querySelector(".session-new-button")'),'New-chat button');
      await chat.evaluate("document.querySelector('.session-new-button').click()");
      await until(async()=>!await session(),'Empty new chat');
    }
    await until(ready,'Local model ready',180000);
    const old=(f?.events.length||0),maxId=readMessages(data).reduce((n,r)=>Math.max(n,r.id),0);
    const prompt=s.prompt.replace('{url}',f?.origin+dir(s));
    const at=performance.now();
    const r={id:s.id,group:s.group||mode,prompt,answer:'',bound:false,receipts:[],pages:[],readUrls:[],actions:[],visits:[]};
    try {
      await chat.evaluate("window.__navStates=[];(()=>{const e=document.querySelector("+JSON.stringify(composer)+");e.focus();Object.getOwnPropertyDescriptor(Object.getPrototypeOf(e),'value').set.call(e,"+JSON.stringify(prompt)+");e.dispatchEvent(new Event('input',{bubbles:true}));})()");
      await until(()=>chat.evaluate('document.querySelector('+JSON.stringify(composer)+')?.value==='+JSON.stringify(prompt)),'Exact input');
      await chat.evaluate('document.querySelector('+JSON.stringify(composer)+').form.requestSubmit()');
      const user=await until(async()=>{const sid=await session();return sid&&sid!==before&&readMessages(data,sid).find(x=>x.role==='user'&&x.id>maxId&&x.content===prompt);},'Exact new session and prompt',30000);
      owned.add(user.session_id);
      const response=await until(async()=>{if(await session()!==user.session_id)return false;
        const rows=readMessages(data,user.session_id),next=rows.find(x=>x.role==='user'&&x.id>user.id);
        return rows.filter(x=>x.role==='assistant'&&x.id>user.id&&(!next||x.id<next.id)).at(-1);},'Response in same turn',210000);
      r.bound=true;r.answer=response.content;
      r.receipts=(JSON.parse(response.metadata_json||'{}').tool_receipts||[]).map(x=>({name:x.name,outcome:x.outcome,code:x.error_code||null}));
      r.pages=await chat.evaluate('window.__navStates.filter(s=>s.session==='+JSON.stringify(user.session_id)+').map(x=>x.url)');
      // Read only already-visible per-turn activity, never private profiles. Action attribution is
      // optional diagnostics: receipts don't by themselves prove the model authored each click.
      const modernActions=await chat.evaluate(`(async()=>{
        const group=[...document.querySelectorAll('details.vera-tool-group')].at(-1);
        if(!group)return null;
        const previous=group.open;group.open=true;
        try{await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));
          return [...group.querySelectorAll('.vera-tool-step[data-action]')].map(e=>e.dataset.action);
        }finally{group.open=previous;}
      })()`).catch(()=>null);
      r.actions=modernActions ?? await chat.evaluate("(async()=>{const ds=[...document.querySelectorAll('details.vera-tool-step')];for(const d of ds)d.open=true;await new Promise(r=>setTimeout(r,50));return ds.map(d=>d.querySelector('dl')?.textContent?.match(/[\\\"']action[\\\"']\\s*:\\s*[\\\"'](click|back|open|observe|search)[\\\"']/)?.[1]).filter(Boolean);})()").catch(()=>[]);
    } catch(e) {r.error=String(e.message).split('\n')[0].slice(0,240);
      if(trace)r.ipcTrace=await traceSlice(traceFrom);
      await chat.evaluate("document.querySelector('button[aria-label=\"Остановить ответ\"]:enabled,button[aria-label=\"Stop response\"]:enabled')?.click()").catch(()=>{});
    }
    if(trace&&!r.ipcTrace)r.ipcTrace=await traceSlice(traceFrom);
    if(trace)r.navigationStatus=navigationStatus.slice(statusFrom);
    r.elapsed_ms=Math.round(performance.now()-at);
    r.visits=(f?.events.slice(old)||[]).filter(x=>x.status===200).map(x=>x.p);
    // Two independent signals in fixtures: ready visible page + HTTP reached the origin.
    // In live mode external HTTP isn't intercepted: native ready state + receipt + citation +
    // expected answer are checked, and the weaker verification is called out in the report.
    r.readUrls=[...new Set(r.pages)].filter(u=> {if(!f)return true;try{return new URL(u).origin===f.origin&&r.visits.includes(new URL(u).pathname);}catch{return false;}});
    if(s.id===negative.id){const noSrc=links(r.answer).length===0&&!r.visits.some(u=>u.startsWith('/publisher/'));
      r.grade={pass:!!r.bound&&!r.error&&noSrc&&r.receipts.some(x=>x.name==='browser')&&r.visits.includes('/google')&&/не удалось|не наш|не найден|не подтверж|не получ|could not|couldn't|no (?:source|evidence|result)|unable|unverified/i.test(r.answer),negative:true};}
    else r.grade=grade(s,r);
    return r;
  }return run;
}
function selection(all) {
  const ids=(process.env.VERA_BROWSER_NAV_CASES||'').split(',').map(x=>x.trim()).filter(Boolean);
  if(!ids.length)return all;
  for(const id of ids)assert.ok(all.some(x=>x.id===id),'Unknown case '+id);
  return all.filter(x=>ids.includes(x.id));
}
test('Browser navigation rubric rejects cached guesses, stale turns, decoys and absent actions',()=>{
  const all=materialize(42);assert.equal(new Set(all.map(s=>s.id)).size,10);assert.ok(all.every(s=>s.a!==s.b && !s.prompt.includes(s.a)));
  assert.deepEqual(all.map(s=>s.a),materialize(42).map(s=>s.a));assert.notDeepEqual(all.map(s=>s.a),materialize(43).map(s=>s.a));
  const o='http://127.0.0.1:99';
  for(const s of all){const p=article(s,false),b=article(s,true),q=s.query?'/google':dir(s),a=o+p;
    const pages=[o+q,a,...(s.both?[o+q,o+b]:[])],visits=[q,p,...(s.both?[q,b]:[]),...(s.disclose?['/revealed/'+s.id]:[])];
    const r={bound:true,answer:(s.both?'North '+s.a+'; West '+s.b:s.a)+'\n\n(sources: '+[a,...(s.both?[o+b]:[])].join(', ')+')',
      pages,readUrls:[...new Set(pages)],receipts:[{name:'browser',outcome:'ok'},{name:'browser',outcome:'ok'}],actions:['click'],visits};
    assert.ok(grade(s,r).pass,s.id+' positive');for(const patch of [{bound:false},{readUrls:[]},{receipts:[]},{pages:[a]},{visits:[]},
      {answer:'no evidence'},{answer:r.answer+' https://invented.invalid/no'},{answer:'unseen\n\n(sources: '+a+'?q='+s.a+')'}]) assert.ok(!grade(s,{...r,...patch}).pass,s.id+' rejects '+JSON.stringify(patch));
    if(!s.both)assert.ok(!grade(s,{...r,answer:s.b+'\n'+r.answer}).pass,s.id+' rejects extra decoy');
    if(s.both){assert.ok(!grade(s,{...r,pages:[o+q,a,o+b]}).pass,'must go back for comparison');assert.ok(!grade(s,{...r,answer:r.answer.replace('North','x').replace('West','North').replace('x','West')}).pass,'swapping values fails');}
    if(s.disclose)assert.ok(!grade(s,{...r,visits:[q,p]}).pass,'must reveal details');
  }
});
test('Opt-in actual local GGUF navigates user-visible pages through normal chat', {
  timeout:3600000,skip:!model||!['live','fixture'].includes(mode)
},async t=>{
  assert.ok((await fs.stat(model)).isFile(),'Real local GGUF file required');
  const seed=process.env.VERA_BROWSER_NAV_SEED===undefined?randomInt(0,2147483647):Number(process.env.VERA_BROWSER_NAV_SEED);
  assert.ok(Number.isInteger(seed)&&seed>=0&&seed<=4294967295);
  const items=materialize(seed);
  const selected=selection(mode==='fixture'?[...items,negative]:liveCases);
  const f=mode==='fixture'?await fixture(t,items):null;
  const report={gradeVersion:2,model:path.basename(model),mode,seed,selected:selected.map(s=>s.id),started:new Date().toISOString(),
    scope: mode==='fixture'?'Real GGUF and visible WebView2, synthetic sites. First six development, four held out. Negative control separate.':
      'Real GGUF and external visible WebView2 pages. Native ready + source URL + fact; external HTTP not intercepted. No challenge bypass or retries.',
    attribution:'Browser receipts and transitions verify actual harness actions, not that every click was model-selected. Source-excerpt fallback can deliver a correct answer; not a separate inference-quality grade.',results:[]};
  const output=path.resolve(process.env.VERA_BROWSER_NAV_REPORT||path.join(__dirname,'..','..','build',
      'vera-browser-navigation-'+mode+'-'+report.model.replace(/[^A-Za-z0-9._-]/g,'-')+'-'+report.started.replace(/[:.]/g,'-')+'.json'));
  await fs.mkdir(path.dirname(output),{recursive:true});
  const save=()=>fs.writeFile(output,JSON.stringify(report,null,2)+'\n');
  await save();
  const run=await ui(t,f);
  for(const s of selected){
    const row=await run(s);report.results.push(row);await save();
    t.diagnostic(JSON.stringify({id:s.id,pass:row.grade.pass,elapsed_ms:row.elapsed_ms,grade:row.grade,receipts:row.receipts}));
  }
  report.finished=new Date().toISOString();await save();
  t.diagnostic('Report: '+output);
  const failed=report.results.filter(r=>!r.grade.pass).map(r=>r.id);assert.deepEqual(failed,[],'First-attempt failures: '+failed.join(', '));
});
