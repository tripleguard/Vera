// Opt in with an installed GGUF. No external model or mocked search is used.
// Example: VERA_HARNESS_GGUF=... VERA_SCHEDULE_QA_LANG=en node scripts/run_native_tests.cjs ui/tests/scheduled-research.smoke.cjs
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const path = require('node:path');
const { execFileSync } = require('node:child_process');
const { setTimeout: delay } = require('node:timers/promises');
const { desktop, until, createSmokeDirectory } = require('./webview2.cjs');
const { readMessages } = require('./profile-fixture.cjs');

const weights = process.env.VERA_HARNESS_GGUF;
const language = process.env.VERA_SCHEDULE_QA_LANG === 'en' ? 'en' : 'ru';
const compare=process.env.VERA_SCHEDULE_QA_CASE==='compare';
const filename=compare?'compare.docx':'hubble.docx';
const taskText = compare?(language==='en'
    ? 'Research the Hubble Space Telescope and the James Webb Space Telescope on the web. Create a Word document named "compare.docx". Compare their launch years, launch vehicles, primary mirror diameters, observed wavelength ranges and scientific goals in several sections. Use at least two independent sources, give citations for each telescope and attach the file in this chat.'
    : 'Найди в интернете информацию о телескопах Хаббл и Джеймс Уэбб. Создай документ «compare.docx»: сравни в нескольких разделах годы запуска, ракеты или шаттлы, диаметры главных зеркал, диапазоны наблюдения и научные задачи. Используй хотя бы два независимых источника, укажи ссылки для каждого телескопа и пришли файл в чат.')
    : language === 'en'
    ? 'Research the Hubble Space Telescope on the web. Create a Word document named "hubble.docx" giving its launch year and the name of the space shuttle. Include links to the sources and attach the file in this chat.'
    : 'Найди в интернете информацию о космическом телескопе Хаббл. Создай документ «hubble.docx»: укажи год запуска и название шаттла, добавь ссылки на источники и пришли файл в этот чат.';
const query = '.message-generated-file';
const inDir = (root, child) => {
    const rel = path.relative(root, child);
    return !!rel && !path.isAbsolute(rel) && rel !== '..' && !rel.startsWith('..' + path.sep);
};
const since = t => Math.round(performance.now()-t);
const cmd = (name,args) => execFileSync(name,args,{encoding:'utf8',windowsHide:true,timeout:15000});
const gpu = () => {
    try {return Number(cmd('nvidia-smi',['--query-gpu=memory.used','--format=csv,noheader,nounits']).trim().split(/\r?\n/)[0]);} catch {return null;}
};
const diagnostics = async (data,summary) => {
    const log = await fs.readFile(path.join(data,'logs','llama-server.rust.log'),'utf8').catch(()=> '');
    const lines = log.split(/\r?\n/);
    const timings = lines.filter(x=>/prompt eval time|eval time\s*=|total time\s*=|offloaded \d+\/\d+ layers|Vulkan\d+.*buffer size/.test(x)).slice(-45);
    summary.llamaTiming = timings;
    const groups=re=>[...log.matchAll(re)].map(m=>({ms:Number(m[1]),tokens:Number(m[2])}));
    summary.inference={prompt:groups(/prompt eval time\s*=\s*([\d.]+) ms\s*\/\s*(\d+) tokens/g),completion:groups(/(?<!prompt )\beval time\s*=\s*([\d.]+) ms\s*\/\s*(\d+) tokens/g)};
    summary.modelIdentityLines=lines.filter(x=>/general\.name|general\.basename|model alias|loaded model/i.test(x)).slice(0,8).map(x=>x.slice(-220));
    // At some llama.cpp verbosity levels there are no HTTP access log lines.
    summary.chatCompletionsHTTP = lines.filter(x=>/POST.*(?:\/v1)?\/chat\/completions.*\b200\b/.test(x)).length || null;
    summary.completedInferenceTimings=summary.inference.completion.length;
    return log;
};

test('Live scheduled research creates a sourced DOCX attached to the right conversation and survives restart', {
    timeout: 1_320_000, skip: !weights
}, async t => {
    assert.equal(process.env.VERA_SMOKE_WEB_FIXTURE, undefined,'Live run must not use a web fixture');
    assert.equal(process.env.VERA_RUST_CHAT_URL, undefined,'Use a managed local GGUF, never an external model');
    const directory = await createSmokeDirectory('vera-scheduled-research-');
    const data = path.join(directory,'Vera','data');
    let out = path.resolve(process.env.VERA_SCHEDULE_QA_OUTPUT || path.join(directory,'evidence'));
    assert.ok(inDir(path.resolve(__dirname,'../../build'),out),'write evidence only inside this checkout build/');
    await fs.mkdir(out,{recursive:true});
    await fs.mkdir(data,{recursive:true});
    const model = {path:path.resolve(weights),ctx_size:8192,server_port:0,vision_support:'disabled',threads:6,threads_batch:6,max_tokens:650};
    await fs.writeFile(path.join(data,'config.json'),JSON.stringify({model,interface:{language},audio:{voice_enabled:false,wake_enabled:false},tts:{speak_responses:'off'}}));
    const day = new Date();
    if(day.getHours() >= 9)day.setDate(day.getDate()+1);
    const setTime = (hour,minute) => fs.writeFile(path.join(data,'fixture-automation-clock.txt'),new Date(day.getFullYear(),day.getMonth(),day.getDate(),hour,minute,0).toISOString());
    await setTime(8,59);
    let job,session;
    let app,chat,metadata,generated,result;
    const summary = {model:path.basename(weights),weightBytes:(await fs.stat(weights)).size,language,localManagedModel:true,realWeb:true,syntheticClock:true,scenario:compare?'multi-source comparison':'single object',ctx:model.ctx_size,threads:model.threads,maxTokens:model.max_tokens,checks:{},gpuBaselineMiB:gpu(),gpuPeakSampleMiB:null};
    const start = performance.now();
    const pcall = action => chat.evaluate("window.__TAURI_INTERNALS__.invoke('agent_profile',{action:"+JSON.stringify(action)+"})");
    const launch = async()=>{
        app = await desktop('window.__veraTestRenderer=true;', {directory,args:['--rust-chat'],startupTimeoutMs:55000,environment:root=>({VERA_RUST_CHAT_PROFILE:root,VERA_SMOKE_SYSTEM_FIXTURE:'1'})});
        chat=await app.view('chat');
        await until(()=>chat.evaluate("!!document.querySelector('.vera-workspace-composer input[role=combobox]:enabled, .vera-workspace-composer textarea:enabled')"),'Composer did not start in the isolated native app',180000);
        await pcall({type:'set_language',language});
    };
    const openResult = async()=>{
        await until(()=>chat.evaluate("!!document.querySelector('.sidebar-schedule')"),'No scheduling sidebar');
        await chat.evaluate("document.querySelector('.sidebar-schedule').click()");
        await until(()=>chat.evaluate("!!document.querySelector('.schedule-entry button:nth-child(2)')"),'No open-result button');
        await chat.evaluate("document.querySelector('.schedule-entry button:nth-child(2)').click()");
        await until(()=>chat.evaluate("!!document.querySelector('.message-generated-file')"),'Persisted assistant message has no clickable generated-file attachment');
        const el = await chat.evaluate('(() => {const e=document.querySelector('+JSON.stringify(query)+');return {name:e.innerText,title:e.title,disabled:e.disabled}})()');
        assert.equal(el.disabled,false); assert.ok(el.name.toLowerCase().includes(filename)); assert.equal(path.resolve(el.title),path.resolve(generated.path));
        // Read via the same trusted WebView2/native file bridge as the file UI; avoid launching
        // the person's desktop Office application in a test. Compare the entire package.
        const returned=await chat.evaluate("(async()=>{const p=document.querySelector('.message-generated-file').title;const bytes=await window.__TAURI_INTERNALS__.invoke('read_workspace_file',{path:p});return Array.from(new Uint8Array(bytes));})()");
        const physical=await fs.readFile(generated.path);
        assert.ok(Buffer.from(returned).equals(physical),'Chat-linked DOCX bytes differ from the verified package');
        summary.checks.nativeAttachmentBytes=true;
    };
    let sampling=false,timer,ramReading=null;
    const sampleRam=()=>{
        if(ramReading||!app?.child?.pid)return;
        // Limit OS inspection to this known QA process and its own server. Do not query command lines.
        const parent=Number(app.child.pid);
        const ps="$s=Get-CimInstance Win32_Process -Filter \"ParentProcessId="+parent+" AND Name='llama-server.exe'\" -ErrorAction SilentlyContinue; $s | ForEach-Object { (Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue).PeakWorkingSet64 }";
        ramReading=new Promise(resolve=>{
            require('node:child_process').execFile('powershell.exe',['-NoProfile','-NonInteractive','-Command',ps],{windowsHide:true,timeout:6000},(_e,stdout)=>{
                const sizes=String(stdout).trim().split(/\s+/).map(Number).filter(x=>Number.isSafeInteger(x)&&x>0);
                if(sizes.length)summary.llamaPeakWorkingSetMiB=Math.round(Math.max((summary.llamaPeakWorkingSetMiB||0)*1048576,...sizes)/1048576);
                resolve();
            });
        }).finally(()=>{ramReading=null;});
    };
    try {
        await launch();
        summary.readyMs=since(start);
        // Author the job using the same dialog as a person, not a pre-seeded database row.
        await chat.evaluate("document.querySelector('.sidebar-schedule').click()");
        await until(()=>chat.evaluate("!!document.querySelector('#schedule-page .settings-add-button:enabled')"),'Schedule create button');
        await chat.evaluate("document.querySelector('#schedule-page .settings-add-button').click()");
        await until(()=>chat.evaluate("!!document.querySelector('.schedule-drawer textarea')"),'Schedule editor');
        await chat.evaluate("((text)=>{ const set=(el,val)=>{Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el),'value').set.call(el,val);el.dispatchEvent(new Event('input',{bubbles:true}));};set(document.querySelector('.schedule-drawer input[type=text]'),'Hubble QA');set(document.querySelector('.schedule-drawer textarea'),text);})("+JSON.stringify(taskText)+")");
        await until(()=>chat.evaluate("!!document.querySelector('[data-task-create]:enabled')"),'Schedule draft valid');
        await chat.evaluate("document.querySelector('[data-task-create]').click()");
        job=await until(async()=>{const list=await pcall({type:'heartbeat'});return list.find(j=>j.task_text===taskText);},'Task missing from scheduler after Create');
        session='schedule-'+job.id;
        assert.ok(job.enabled&&job.agent_task&&!job.notify_only,'Dialog must create an action, not a reminder');
        assert.equal(job.time,'09:00');summary.checks.createdViaScheduleDialog=true;
        await until(()=>chat.evaluate("!document.querySelector('.schedule-drawer')"),'Schedule draft did not save');
        await chat.evaluate("document.querySelector('#schedule-page .settings-close-button').click()");
        assert.equal(readMessages(data,session).length,0,'Should not run before due time');
        await setTime(9,0);
        const fire=performance.now();
        timer=setInterval(()=>{if(sampling)return;sampling=true;try{sampleRam();const sample=gpu();if(sample!==null)summary.gpuPeakSampleMiB=Math.max(summary.gpuPeakSampleMiB||0,sample);}finally{sampling=false;}},4000).unref();
        await pcall({type:'save_heartbeat',tasks:[job]});
        let previousStatus;
        for(let i=0;i<500;i++){
            const st=(await pcall({type:'heartbeat'})).find(x=>x.id===job.id);
            if(st?.last_status!==previousStatus){previousStatus=st?.last_status;console.log('research state',previousStatus,'after',since(fire),'ms');}
            if(st?.run_count>=1||['error','failed','skipped'].includes(st?.last_status)){result=st;break;}
            await delay(2000);
        }
        summary.runMs=since(fire);
        summary.job=result && {status:result.last_status,count:result.run_count,error:result.last_error};
        const rows=readMessages(data,session);
        const answer=rows.filter(x=>x.role==='assistant').at(-1);
        summary.lastAnswer=answer?.content?.slice(-650);
        metadata=answer?JSON.parse(answer.metadata_json||'{}'):{};
        summary.receipts=(metadata.tool_receipts||[]).map(({name,outcome,error_code})=>({name,outcome,error_code}));
        assert.ok(result,'Scheduled job did not finish in time'); assert.equal(result.last_status,'success',JSON.stringify(summary));
        assert.deepEqual(rows.map(x=>x.role),['user','assistant'],'no duplicate chat turns');
        assert.equal(rows[0].content,job.task_text);
        assert.ok(summary.receipts.some(r=>r.name==='web_search'&&r.outcome==='ok'),'No successful native web search: '+JSON.stringify(summary.receipts));
        assert.ok(summary.receipts.some(r=>r.name==='create_document'&&r.outcome==='ok'),'No successful document creation');
        generated=metadata.generated_file;assert.ok(generated?.path,'Missing persistent generated_file metadata');
        assert.equal(generated.name,filename);
        const p=await fs.realpath(generated.path),root=await fs.realpath(data);
        assert.ok(inDir(path.join(root,'scheduled-deliveries'),p),'Only QA-owned run directory is allowed');
        assert.equal((await fs.stat(p)).size,generated.size);
        const xml=cmd('tar.exe',['-xOf',p,'word/document.xml']);
        const body=xml.replace(/<[^>]+>/g,' ').replace(/&amp;/g,'&');
        const urls=[...new Set(body.match(/https?:\/\/[^\s<>"\]]+/gi)||[])];
        summary.docx={bytes:generated.size,urls,bodyText:body.replace(/\s+/g,' ').slice(0,8000)};
        await fs.copyFile(p,path.join(out,filename.replace('.docx','-'+language+'.docx')));
        assert.ok(urls.length>0,'No HTTP(S) source links in DOCX');
        assert.ok(urls.every(u=>!/(localhost|127\.0\.0\.1|\.test\/|example\.com)/i.test(u)),'Web sources must not be mock domains');
        assert.match(body,/1990/,'The answer must contain the independently verified launch year');
        assert.match(body,/Discovery|Дискавери|Диска́вери/i,'The answer must name the actual launch shuttle');
        if(language==='en'){
            assert.doesNotMatch(body,/[А-Яа-яЁё]{4,}/,'English document should not contain Russian prose');
            assert.match(body,/sources|references/i,'localized English sources heading');
        }
        if(compare){
            const host=u=>{let h=new URL(u).hostname.toLowerCase().replace(/^www\./,'');return h.match(/[a-z0-9-]+\.(?:co\.uk|gov\.uk|com\.au|org\.uk)$/)?.[0]||h.split('.').slice(-2).join('.');};
            assert.ok(new Set(urls.map(host)).size>=2,'At least two independent publishers, not two URLs of one site');
            const paras=[...xml.matchAll(/<w:p(?:\s[^>]*)?>([\s\S]*?)<\/w:p>/g)].map(m=>m[1].replace(/<[^>]+>/g,'').trim());
            assert.ok(paras.filter(x=>x.length>=50&&!x.includes('http')).length>=2,'At least two substantive paragraphs');
            assert.match(body,/2021/,'Webb launch year');
            assert.match(body,/Arian[eа][\s-]*5|Ариан[\s-]*5/i,'Webb launch vehicle');
            assert.match(body,/2[.,]4(?:0)?\b/,'Hubble primary mirror, metres');
            assert.match(body,/6[.,]5(?:0)?\b/,'Webb primary mirror, metres');
            // Check the requested observation ranges and science goals independently.
            const scienceText=paras.slice(0,paras.findIndex(x=>/^(источники|sources|references)$/i.test(x.trim()))).join(' ');
            assert.match(scienceText,/ultraviolet|optical|visible|ультрафиолет|оптическ|видим/i,'Hubble observation range');
            assert.match(scienceText,/infrared|инфракрасн/i,'Webb observation range');
            assert.match(scienceText,/galax|exoplanet|cosmolog|universe|star formation|dark (?:energy|matter)|галактик|экзопланет|космолог|вселенн|звездообразован|т[её]мн.{0,12}матери/i,'At least one concrete scientific goal; check association with each instrument in the report');
            assert.doesNotMatch(scienceText,/Falcon Heavy|Космос[-‑–]2/i,'The previously observed specific launch misinformation must stay absent');
            const bibliography=paras.findIndex(x=>/^(источники|sources|references)$/i.test(x.trim()));
            assert.ok(bibliography>0,'Expected a separate sources section');
            const references=[...paras.slice(0,bibliography).join('\n').matchAll(/\[(\d+)\]/g)].map(m=>Number(m[1]));
            const cited=[...new Set(references.map(n=>urls[n-1]).filter(Boolean).map(host))];
            assert.ok(cited.length>=2,'Two publishers must actually be cited in the prose, not only listed: '+JSON.stringify(cited));
            summary.docx.publishersCitedInBody=cited;
            summary.checks.multiplePublishers=true;summary.checks.multipleSections=true;
        }
        summary.checks.document=true;
        await openResult();summary.checks.openedInChat=true;
        const png=await chat.command('Page.captureScreenshot',{format:'png'});await fs.writeFile(path.join(out,'schedule-'+language+'.png'),Buffer.from(png.data,'base64'));
        await pcall({type:'save_heartbeat',tasks:[job]});
        assert.equal((await pcall({type:'heartbeat'}))[0].run_count,1);
        assert.equal(readMessages(data,session).length,2);summary.checks.sameSlotOnce=true;
        await diagnostics(data,summary);summary.llamaTimingBeforeRestart=summary.llamaTiming;summary.chatCompletionsBeforeRestart=summary.chatCompletionsHTTP;summary.inferenceBeforeRestart=summary.inference;summary.completedInferenceTimingsBeforeRestart=summary.completedInferenceTimings;summary.identityBeforeRestart=summary.modelIdentityLines;
        if(timer){clearInterval(timer);timer=null;}
        await app.stop();app=null;
        await launch();
        const restored=(await pcall({type:'heartbeat'})).find(x=>x.id===job.id);
        assert.equal(restored.run_count,1);assert.equal(readMessages(data,session).length,2);
        await openResult();summary.checks.restartAttachment=true;
        summary.passed=true;
    } catch(e){summary.error=e.message;throw e;}finally{
        if(timer)clearInterval(timer);
        await diagnostics(data,summary);await ramReading;
        await app?.stop();
        summary.totalMs=since(start);
        await fs.writeFile(path.join(out,'report.json'),JSON.stringify(summary,null,2));
        console.log('scheduled QA:',out,'runMs',summary.runMs,'passed',!!summary.passed);
    }
});

test('Scheduled research never delivers a fabricated file when every source fails', {timeout:90000}, async t=>{
    const http=require('node:http'), {once}=require('node:events');
    const directory=await createSmokeDirectory('vera-schedule-nosources-'),data=path.join(directory,'Vera','data');
    let app,searchReads=0,modelCalls=0;
    const server=http.createServer((req,res)=>{
        if(req.url==='/v1/models') return res.writeHead(200,{'Content-Type':'application/json'}).end(JSON.stringify({data:[{id:'negative-only'}]}));
        if(req.url==='/v1/chat/completions'){
            modelCalls++;req.resume();
            return res.writeHead(200,{'Content-Type':'text/event-stream'}).end('data: '+JSON.stringify({choices:[{delta:{content:'This fixture must not generate a document without fetched sources.'},finish_reason:'stop'}]})+'\n\ndata: [DONE]\n\n');
        }
        searchReads++;res.writeHead(503,{'Content-Type':'text/plain'}).end('Test source unavailable');
    });
    try {
        server.listen(0,'127.0.0.1');await once(server,'listening');
        const origin='http://127.0.0.1:'+server.address().port,ep=origin+'/v1';
        await fs.mkdir(data,{recursive:true});
        await fs.writeFile(path.join(data,'config.json'),JSON.stringify({model:{use_external_server:true,external_api_url:ep,external_model:'negative-only'},audio:{voice_enabled:false,wake_enabled:false},tts:{speak_responses:'off'}}));
        const setTime=(h,m)=>fs.writeFile(path.join(data,'fixture-automation-clock.txt'),new Date(2026,11,24,h,m,0).toISOString());
        await setTime(8,59);
        app=await desktop('window.__veraTestRenderer=true;', {directory,args:['--rust-chat'],environment:root=>({VERA_RUST_CHAT_PROFILE:root,VERA_RUST_CHAT_MODEL:'negative-only',VERA_RUST_CHAT_URL:ep,VERA_SMOKE_SYSTEM_FIXTURE:'1',VERA_SMOKE_WEB_FIXTURE:origin})});
        const chat=await app.view('chat'),pcall=action=>chat.evaluate("window.__TAURI_INTERNALS__.invoke('agent_profile',{action:"+JSON.stringify(action)+"})");
        await until(()=>chat.evaluate("!!document.querySelector('.vera-workspace-composer input[role=combobox]:enabled, .vera-workspace-composer textarea:enabled')"),'composer ready');
        const job={id:'scheduled-negative',name:'QA no sources',task_text:taskText,recurring:'daily',time:'09:00',created_at:'2026-12-24-08-59',enabled:true,agent_task:true,notify_only:false};
        await pcall({type:'save_heartbeat',tasks:[job]});await setTime(9,0);
        await pcall({type:'save_heartbeat',tasks:[job]});
        const state=()=>pcall({type:'heartbeat'});
        const result=await until(async()=>{const [r]=await state();return r?.run_count>=1?r:false;},'failed schedule should terminate',65000);
        const rows=readMessages(data,'schedule-'+job.id);
        t.diagnostic(JSON.stringify({status:result.last_status,searchReads,modelCalls,answer:rows.at(-1)?.content?.slice(-180)}));
        assert.equal(result.last_status,'failed','No retrieved sources must not be reported as a successful research delivery');
        assert.ok(searchReads>0&&searchReads<=12,'Bounded search fallbacks, not a spin/retry loop');
        assert.equal(modelCalls,0,'No model drafting if nothing was fetched');
        assert.ok(rows.every(r=>!JSON.parse(r.metadata_json||'{}').generated_file),'No downloadable attachment without evidence');
        const held=searchReads;
        await pcall({type:'save_heartbeat',tasks:[job]});
        assert.equal((await state())[0].run_count,1);assert.equal(searchReads,held,'Same slot is not retried automatically');
    } finally {await app?.stop();if(server.listening){server.closeAllConnections();server.close();}}
});

test('An interrupted scheduled agent turn is not replayed, and a later scheduled slot can still run', {timeout:110000},async t=>{
    const http=require('node:http'),{once}=require('node:events');
    const directory=await createSmokeDirectory('vera-schedule-interrupt-'),data=path.join(directory,'Vera','data');
    let app,chat,blocked,mode='hold',calls=0;
    const server=http.createServer((req,res)=>{
        if(req.url==='/v1/models') return res.writeHead(200,{'Content-Type':'application/json'}).end(JSON.stringify({data:[{id:'schedule-restart-fixture'}]}));
        if(req.url!=='/v1/chat/completions')return res.writeHead(404).end();
        req.resume();calls++;if(mode==='hold'){blocked=res;return;}
        res.writeHead(200,{'Content-Type':'text/event-stream'}).end('data: '+JSON.stringify({choices:[{delta:{content:'Кот свернулся клубком.'},finish_reason:'stop'}]})+'\n\ndata: [DONE]\n\n');
    });
    try {
        server.listen(0,'127.0.0.1');await once(server,'listening');
        const ep='http://127.0.0.1:'+server.address().port+'/v1';
        await fs.mkdir(data,{recursive:true});
        await fs.writeFile(path.join(data,'config.json'),JSON.stringify({model:{use_external_server:true,external_api_url:ep,external_model:'schedule-restart-fixture'},audio:{voice_enabled:false,wake_enabled:false},tts:{speak_responses:'off'}}));
        const setTime=(d,h,m)=>fs.writeFile(path.join(data,'fixture-automation-clock.txt'),new Date(2026,11,d,h,m,0).toISOString());
        const launch=async()=>{
            app=await desktop('window.__veraTestRenderer=true;', {directory,args:['--rust-chat'],environment:root=>({VERA_RUST_CHAT_PROFILE:root,VERA_RUST_CHAT_MODEL:'schedule-restart-fixture',VERA_RUST_CHAT_URL:ep,VERA_SMOKE_SYSTEM_FIXTURE:'1',VERA_SMOKE_WEB_FIXTURE:ep.replace(/\/v1$/,'')})});
            chat=await app.view('chat');
            await until(()=>chat.evaluate("!!document.querySelector('.vera-workspace-composer input[role=combobox]:enabled, .vera-workspace-composer textarea:enabled')"),'composer ready');
        };
        const pcall=action=>chat.evaluate("window.__TAURI_INTERNALS__.invoke('agent_profile',{action:"+JSON.stringify(action)+"})");
        const state=async()=>(await pcall({type:'heartbeat'}))[0];
        await setTime(24,8,59);await launch();
        const job={id:'scheduled-interrupt',name:'Interrupted test',task_text:'Придумай одно короткое предложение о коте. Ответь только этим предложением.',recurring:'daily',time:'09:00',created_at:'2026-12-24-08-59',enabled:true,agent_task:true,notify_only:false};
        await pcall({type:'save_heartbeat',tasks:[job]});await setTime(24,9,0);await pcall({type:'save_heartbeat',tasks:[job]});
        await until(()=>blocked,'scheduled turn reached the hanging local model',10000);
        assert.equal((await state()).last_status,'running');
        await app.stop();app=null;blocked.destroy();mode='complete';
        await launch();
        const recovered=await state();
        assert.equal(recovered.last_status,'interrupted','A crashed task must not be left running forever');
        assert.equal(calls,1,'Unknown original outcome is never automatically replayed');
        await setTime(25,9,0);await pcall({type:'save_heartbeat',tasks:[recovered]});
        await until(async()=>(await state()).last_status==='success','New day should still run once after interruption',18000);
        assert.equal(calls,2);const rows=readMessages(data,'schedule-'+job.id);
        assert.equal(rows.at(-1)?.content,'Кот свернулся клубком.');
        t.diagnostic('A real native process was terminated mid-turn in a disposable profile only; no replay, next day completed.');
    } finally {await app?.stop();if(server.listening){server.closeAllConnections();server.close();}}
});

test('Two different daily slots deliver same-name text files without overwriting the first one', {timeout:75000}, async t=>{
    const http=require('node:http'),{once}=require('node:events');
    const directory=await createSmokeDirectory('vera-schedule-versions-'),data=path.join(directory,'Vera','data');
    let app,modelCalls=0;
    const server=http.createServer((req,res)=>{
        if(req.url==='/v1/models')return res.writeHead(200,{'Content-Type':'application/json'}).end(JSON.stringify({data:[{id:'slot-files'}]}));
        if(req.url==='/v1/chat/completions')modelCalls++;
        res.writeHead(503).end('No model required');
    });
    try {
        server.listen(0,'127.0.0.1');await once(server,'listening');const origin='http://127.0.0.1:'+server.address().port,ep=origin+'/v1';
        await fs.mkdir(data,{recursive:true});await fs.writeFile(path.join(data,'config.json'),JSON.stringify({model:{use_external_server:true,external_api_url:ep,external_model:'slot-files'},interface:{language:'en'},audio:{voice_enabled:false,wake_enabled:false},tts:{speak_responses:'off'}}));
        const setTime=(d,h,m)=>fs.writeFile(path.join(data,'fixture-automation-clock.txt'),new Date(2026,11,d,h,m,0).toISOString());
        await setTime(24,8,59);
        app=await desktop('window.__veraTestRenderer=true;', {directory,args:['--rust-chat'],environment:root=>({VERA_RUST_CHAT_PROFILE:root,VERA_RUST_CHAT_MODEL:'slot-files',VERA_RUST_CHAT_URL:ep,VERA_SMOKE_SYSTEM_FIXTURE:'1',VERA_SMOKE_WEB_FIXTURE:origin})});
        const chat=await app.view('chat'),pcall=action=>chat.evaluate("window.__TAURI_INTERNALS__.invoke('agent_profile',{action:"+JSON.stringify(action)+"})");
        await until(()=>chat.evaluate("!!document.querySelector('.vera-workspace-composer input[role=combobox]:enabled, .vera-workspace-composer textarea:enabled')"),'composer ready');
        const job={id:'scheduled-same-name',name:'Daily text',task_text:'Create file "daily.txt" with text "slot-isolated".',recurring:'daily',time:'09:00',created_at:'2026-12-24-08-59',enabled:true,agent_task:true,notify_only:false};
        await pcall({type:'save_heartbeat',tasks:[job]});
        for (const [d,n] of [[24,1],[25,2]]){
            await setTime(d,9,0);await pcall({type:'save_heartbeat',tasks:[job]});
            const st=await until(async()=>{const [r]=await pcall({type:'heartbeat'});return r.run_count===n?r:false},'slot '+d,12000);
            assert.equal(st.last_status,'success',st.last_error);
        }
        const fileRows=readMessages(data,'schedule-'+job.id).filter(r=>r.role==='assistant').map(r=>JSON.parse(r.metadata_json||'{}').generated_file);
        assert.equal(fileRows.length,2);assert.ok(fileRows.every(f=>f?.name==='daily.txt'&&inDir(path.join(data,'scheduled-deliveries'),f.path)));
        assert.notEqual(fileRows[0].path,fileRows[1].path);
        for(const f of fileRows)assert.equal((await fs.readFile(f.path,'utf8')).trim(),'slot-isolated');
        assert.equal(modelCalls,0,'Verbatim text should bypass the model on both days');
        t.diagnostic('Two scheduled days, two distinct persistent files of the same name, both originals readable; zero model calls.');
    } finally {await app?.stop();if(server.listening){server.closeAllConnections();server.close();}}
});

test('Repeated public research re-fetches changed evidence without resending the prior delivery', {timeout:80000}, async t=>{
    const http=require('node:http'),{once}=require('node:events');
    const directory=await createSmokeDirectory('vera-schedule-fresh-'),data=path.join(directory,'Vera','data');
    let app,revision=1,reads=0;const payloads=[];
    const server=http.createServer(async(req,res)=>{
        if(req.url==='/v1/models')return res.writeHead(200,{'Content-Type':'application/json'}).end(JSON.stringify({data:[{id:'fresh-scope'}]}));
        if(req.url==='/v1/chat/completions'){
            let raw='';for await(const chunk of req)raw+=chunk;
            const p=JSON.parse(raw);payloads.push(p.messages);
            const content='## Registry\nThe active revision is KEPLER-'+revision+' [1].\n| Record | Current marker |\n| --- | --- |\n| North Lighthouse | KEPLER-'+revision+' [1] |';
            return res.writeHead(200,{'Content-Type':'text/event-stream'}).end('data: '+JSON.stringify({choices:[{delta:{content},finish_reason:'stop'}]})+'\n\ndata: [DONE]\n\n');
        }
        const u=new URL(req.url,'http://fixture');
        if(u.pathname==='/search.brave.com/search')return res.writeHead(200,{'Content-Type':'text/html'}).end('<div class="snippet"><a href="https://registry.example.test/kepler">North Lighthouse</a></div>');
        if(u.pathname==='/lite.duckduckgo.com/lite/')return res.writeHead(200,{'Content-Type':'text/html'}).end('<a class="result-link" href="https://registry.example.test/kepler">North Lighthouse</a>');
        if(u.pathname==='/registry.example.test/kepler'){reads++;return res.writeHead(200,{'Content-Type':'text/html'}).end('<main><p>The North Lighthouse reference registry marks the active revision as KEPLER-'+revision+'.</p></main>');}
        res.writeHead(404).end();
    });
    try {
        server.listen(0,'127.0.0.1');await once(server,'listening');const origin='http://127.0.0.1:'+server.address().port,ep=origin+'/v1';
        await fs.mkdir(data,{recursive:true});await fs.writeFile(path.join(data,'config.json'),JSON.stringify({model:{use_external_server:true,external_api_url:ep,external_model:'fresh-scope'},interface:{language:'en'},web_search:{max_sources:1,allowed_domains:['registry.example.test']},audio:{voice_enabled:false,wake_enabled:false},tts:{speak_responses:'off'}}));
        const setTime=(d,h,m)=>fs.writeFile(path.join(data,'fixture-automation-clock.txt'),new Date(2026,11,d,h,m,0).toISOString());
        await setTime(24,8,59);
        app=await desktop('window.__veraTestRenderer=true;', {directory,args:['--rust-chat'],environment:root=>({VERA_RUST_CHAT_PROFILE:root,VERA_RUST_CHAT_MODEL:'fresh-scope',VERA_RUST_CHAT_URL:ep,VERA_SMOKE_SYSTEM_FIXTURE:'1',VERA_SMOKE_WEB_FIXTURE:origin})});
        const chat=await app.view('chat'),pcall=action=>chat.evaluate("window.__TAURI_INTERNALS__.invoke('agent_profile',{action:"+JSON.stringify(action)+"})");
        await until(()=>chat.evaluate("!!document.querySelector('.vera-workspace-composer input[role=combobox]:enabled, .vera-workspace-composer textarea:enabled')"),'composer ready');
        const job={id:'scheduled-fresh-sources',name:'Daily paper',task_text:'Research the North Lighthouse on the web. Create a Word document named "daily.docx", give its registry revision with a source and attach the file in chat.',recurring:'daily',time:'09:00',created_at:'2026-12-24-08-59',enabled:true,agent_task:true,notify_only:false};
        await pcall({type:'save_heartbeat',tasks:[job]});
        for (const [d,n] of [[24,1],[25,2]]){
            revision=n;await setTime(d,9,0);await pcall({type:'save_heartbeat',tasks:[job]});
            const st=await until(async()=>{const [r]=await pcall({type:'heartbeat'});return r.run_count===n?r:false},'slot '+d,18000);
            assert.equal(st.last_status,'success',st.last_error);
        }
        const rows=readMessages(data,'schedule-'+job.id),files=rows.filter(r=>r.role==='assistant').map(r=>JSON.parse(r.metadata_json||'{}').generated_file);
        assert.equal(files.length,2);assert.notEqual(files[0].path,files[1].path);
        for(let i=0;i<2;i++){
            const document=cmd('tar.exe',['-xOf',files[i].path,'word/document.xml']);
            const relationships=cmd('tar.exe',['-xOf',files[i].path,'word/_rels/document.xml.rels']);
            assert.match(document,new RegExp('KEPLER-'+(i+1)));assert.match(document,/<w:tbl>/);assert.match(document,/<w:hyperlink /);
            assert.match(relationships,/https:\/\/registry\.example\.test\/kepler/);assert.match(relationships,/TargetMode="External"/);
        }
        if(process.env.VERA_SCHEDULE_QA_RENDER_TABLE==='1'){
            const out=path.resolve(__dirname,'../../build/scheduled-research-qa/word-layout');await fs.mkdir(out,{recursive:true});
            await fs.copyFile(files[1].path,path.join(out,'comparison-layout.docx'));
        }
        assert.equal(payloads.length,2);assert.ok(reads>=2);
        assert.deepEqual(payloads[1].map(m=>m.role),['system','user'],'A recurring independent report should not resend previous replies');
        assert.match(JSON.stringify(payloads[1]),/KEPLER-2/);assert.doesNotMatch(JSON.stringify(payloads[1]),/KEPLER-1/);
        assert.deepEqual(rows.map(r=>r.role),['user','assistant','user','assistant'],'Chat history is preserved, not deleted to save tokens');
        t.diagnostic('Changing public evidence fetched on both fixture days; one inference each, no stale evidence or prior messages in the next prompt, full chat retained.');
    } finally {await app?.stop();if(server.listening){server.closeAllConnections();server.close();}}
});
