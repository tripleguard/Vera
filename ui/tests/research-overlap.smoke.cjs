// Two synthetic publishers, a scripted model, and a real isolated native scheduler.
// This checks the source/attachment contract; it is NOT live web or GGUF evidence.
const test=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs/promises');
const http=require('node:http');
const {once}=require('node:events');
const {setTimeout:delay}=require('node:timers/promises');
const before=process.env.VERA_WEB_BEFORE==='1';
const {execFileSync}=require('node:child_process');
const path=require('node:path');
const {desktop,until,createSmokeDirectory}=require('./webview2.cjs');
const {readMessages}=require('./profile-fixture.cjs');

for(const scenario of ['good','rate','retry-after','shared','timeout','cancel']) test('native research '+scenario,{timeout:60000},async t=>{
    const directory=await createSmokeDirectory('vera-schedule-compare-matrix-'),data=path.join(directory,'Vera','data');
    const subjects=['Blue Harbor Observatory','Red Mesa Observatory'];
    const hosts=['harbor-archive.test','mesa-register.test'];
    const facts=[['1981','Kestrel Prism','measure ocean salinity gradients'],['2007','Ivory Rotor','measure surface soil moisture']];
    const published=hosts.map((h,i)=>'https://'+h+'/instruments');
    let app,mode=scenario,calls=0;const search=[],reads=[],prompts=[],measure=[]; let active=0,peak=0,groupPeak=0;const groups=new Map();
    const record=(u,res)=>{active++;peak=Math.max(peak,active);const group=u.pathname.split('/')[1].split('.').slice(-2).join('.');groups.set(group,(groups.get(group)||0)+1);groupPeak=Math.max(groupPeak,groups.get(group));res.once('close',()=>{active--;groups.set(group,groups.get(group)-1);});};
    const server=http.createServer(async(req,res)=>{
        if(req.url==='/v1/models')return res.writeHead(200,{'Content-Type':'application/json'}).end(JSON.stringify({data:[{id:'comparison-fixture'}]}));
        if(req.url==='/v1/chat/completions'){
            let raw='';for await(const c of req)raw+=c;const messages=JSON.parse(raw).messages;prompts.push(messages);calls++;
            const cite=mode==='shared'?3:2; const answer=['A1: 1981 [1]','A2: Kestrel Prism [1]','A3: measure ocean salinity gradients [1]',`B1: 2007 [${cite}]`,`B2: Ivory Rotor [${cite}]`,`B3: measure surface soil moisture [${cite}]`].join('\n');
            return res.writeHead(200,{'Content-Type':'text/event-stream'}).end('data: '+JSON.stringify({choices:[{delta:{content:answer},finish_reason:'stop'}]})+'\n\ndata: [DONE]\n\n');
        }
        const u=new URL(req.url,'http://fixture'); record(u,res);
        if(u.pathname==='/search.brave.com/search'||u.pathname==='/lite.duckduckgo.com/lite/'){
            const q=u.searchParams.get('q')||'';search.push(q);
            if(mode==='rate'||mode==='retry-after'){return res.writeHead(mode==='rate'?429:503,{'Retry-After':'60'}).end();}
            await delay(240);
            const n=q.toLowerCase().includes('red mesa')?1:0;
            const a='<a class="result-link" href="'+published[n]+'">'+subjects[n]+' archive</a>';
            const duplicate=mode==='shared'?'<a class="result-link" href="https://docs.harbor-archive.test/common">Archive catalog</a>':'';
            return res.writeHead(200,{'Content-Type':'text/html'}).end('<div class="snippet">'+a+duplicate+'</div>');
        }
        if(u.pathname==='/docs.harbor-archive.test/common'){reads.push(2);await delay(400);return res.writeHead(200,{'Content-Type':'text/html'}).end('<html><title>Common archival catalog</title><main><p>Observatories maintain a written catalog of records in the library. It is revised each year and stores public educational material for scholars.</p></main></html>');}
        const n=hosts.findIndex(h=>u.pathname==='/'+h+'/instruments');
        if(n>=0){
            reads.push(n); await delay((mode==='cancel'||mode==='timeout')?3500:n===0?1250:700);if(res.destroyed)return;const [year,instrument,goal]=facts[n];
            return res.writeHead(200,{'Content-Type':'text/html'}).end('<html><title>'+subjects[n]+'</title><main><p>'+subjects[n]+' archive. Its opening year is '+year+'. The main instrument is '+instrument+'. Its fieldwork aims to '+goal+'. Researchers maintain an annual calibration log.</p></main></html>');
        }
        return res.writeHead(404).end();
    });
    try {
        server.listen(0,'127.0.0.1');await once(server,'listening');const origin='http://127.0.0.1:'+server.address().port,ep=origin+'/v1';
        await fs.mkdir(data,{recursive:true});await fs.writeFile(path.join(data,'config.json'),JSON.stringify({model:{use_external_server:true,external_api_url:ep,external_model:'comparison-fixture'},interface:{language:'en'},web_search:{max_sources:2,allowed_domains:hosts,page_timeout_sec:scenario==='timeout'?1:3},audio:{voice_enabled:false,wake_enabled:false},tts:{speak_responses:'off'}}));
        const setTime=(d,h,m)=>fs.writeFile(path.join(data,'fixture-automation-clock.txt'),new Date(2026,11,d,h,m,0).toISOString());
        await setTime(24,8,59);
        app=await desktop('window.__veraTestRenderer=true;', {directory,args:['--rust-chat'],environment:root=>({VERA_RUST_CHAT_PROFILE:root,VERA_RUST_CHAT_MODEL:'comparison-fixture',VERA_RUST_CHAT_URL:ep,VERA_SMOKE_SYSTEM_FIXTURE:'1',VERA_SMOKE_WEB_FIXTURE:origin})});
        const chat=await app.view('chat'),pcall=action=>chat.evaluate("window.__TAURI_INTERNALS__.invoke('agent_profile',{action:"+JSON.stringify(action)+"})");
        await until(()=>chat.evaluate("!!document.querySelector('.vera-workspace-composer input[role=combobox]:enabled, .vera-workspace-composer textarea:enabled')"),'composer ready');
        const job={id:'fixture-comparison',name:'Two synthetic observatories',task_text:'Research Blue Harbor Observatory and Red Mesa Observatory on the web. Create a Word document named "comparison.docx". Compare their opening years, main instruments and fieldwork goals. Use at least two independent sources and attach the file in chat.',recurring:'daily',time:'09:00',created_at:'2026-12-24-08-59',enabled:true,agent_task:true,notify_only:false};
        if(scenario==='cancel'){
            const taskId='fixture-abort-research';
            // Same native submit/cancel IPC that the composer and its stop button use.
            const invoke=(action)=>chat.evaluate("window.__TAURI_INTERNALS__.invoke('agent_task',{action:"+JSON.stringify(action)+"})");
            const sid=await chat.evaluate("window.__TAURI_INTERNALS__.invoke('agent_session',{action:{type:'create'}}).then(x=>x.session.id)");
            await invoke({type:'submit',task_id:taskId,session_id:sid,text:job.task_text,workspace:directory});
            await until(()=>reads.length>0&&active>0,'source read started');

            const started=performance.now();
            await invoke({type:'cancel',task_id:taskId});
            const attempts=search.length+reads.length;
            await until(()=>active===0,'abort in-flight web I/O',6500);
            const ms=Math.round(performance.now()-started);
            await delay(400);
            const row={mode:scenario,ms,peak,groupPeak,attempts,extraRequests:search.length+reads.length-attempts,llm:calls};t.diagnostic(JSON.stringify(row));
            if(!before){assert.ok(ms<1200);assert.equal(row.extraRequests,0);assert.equal(row.llm,0);}
            assert.ok(readMessages(data).every(x=>!JSON.parse(x.metadata_json||'{}').generated_file));
            if(process.env.VERA_WEB_MEASURE)await fs.writeFile(process.env.VERA_WEB_MEASURE+'-'+scenario+'.json',JSON.stringify(row,null,2));
            return;
        }
        await pcall({type:'save_heartbeat',tasks:[job]});
        for(const [d,which] of [[24,scenario]]){
            mode=which;peak=active;groupPeak=0;const start=performance.now(),sr=search.length,rd=reads.length,oldCalls=calls;await setTime(d,9,0);await pcall({type:'save_heartbeat',tasks:[job]});
            const st=await until(async()=>{const [r]=await pcall({type:'heartbeat'});return r.run_count===d-23?r:false;},'one scheduled execution',30000);
            const rows=readMessages(data,'schedule-'+job.id),answer=rows.at(-1),file=JSON.parse(answer.metadata_json||'{}').generated_file;
            const row={mode,status:st.last_status,ms:Math.round(performance.now()-start),peak,groupPeak,search:search.length-sr,reads:reads.length-rd,duplicates:reads.slice(rd).filter(n=>n===2).length,llm:calls-oldCalls,answer:answer.content};measure.push(row);t.diagnostic(JSON.stringify(row));
            if(which==='timeout'){assert.equal(st.last_status,'failed');assert.ok(!file);assert.equal(calls,oldCalls);if(!before){assert.ok(row.reads<=2);assert.ok(row.ms<6000);assert.ok(row.peak<=3);}continue;}
            if(which==='rate'||which==='retry-after'){assert.equal(st.last_status,'failed');assert.ok(!file);assert.equal(calls,oldCalls);if(!before){assert.equal(row.search,1);assert.equal(row.reads,0);assert.match(answer.content,which==='rate'?/429/:/503/);}continue;}
            {
                assert.equal(st.last_status,'success',answer.content);assert.equal(calls-oldCalls,1);
                assert.ok(file?.path&&file.name==='comparison.docx');
                const paragraphs=execFileSync('tar.exe',['-xOf',file.path,'word/document.xml'],{encoding:'utf8'}).split('</w:p>').map(p=>p.replace(/<[^>]+>/g,'')).join('\n');
                const relationships=execFileSync('tar.exe',['-xOf',file.path,'word/_rels/document.xml.rels'],{encoding:'utf8'});
                const a=paragraphs.indexOf(subjects[0]),b=paragraphs.indexOf(subjects[1],a+subjects[0].length);
                // The cover/title may contain both subjects. Match actual subject section boundaries.
                const sections=paragraphs.split(/\r?\n/);const i=sections.findIndex(s=>s.trim()===subjects[0]),j=sections.findIndex(s=>s.trim()===subjects[1]);
                assert.ok(a>=0&&b>a&&i>=0&&j>i,paragraphs);
                const body=[sections.slice(i+1,j).join('\n'),sections.slice(j+1).join('\n').split(/\bSources\b/i)[0]];
                for(let n=0;n<2;n++){for(const fact of facts[n])assert.ok(body[n].includes(fact),body[n]);assert.ok(!body[n].includes(facts[1-n][1]),body[n]);assert.ok(relationships.includes(published[n]));assert.ok(reads.includes(n));}
                if(which==='shared'){if(!before){assert.equal(row.duplicates,1);assert.ok(row.peak<=3&&row.groupPeak===1);}assert.ok(relationships.includes('https://docs.harbor-archive.test/common'));continue;} // Already validated the repaired DOCX and its sources above.
                await chat.evaluate("document.querySelector('.sidebar-schedule').click()");await until(()=>chat.evaluate("!!document.querySelector('.schedule-entry button:nth-child(2)')"),'result entry');await chat.evaluate("document.querySelector('.schedule-entry button:nth-child(2)').click()");await until(()=>chat.evaluate("!!document.querySelector('.message-generated-file')"),'attachment card');
                const bytes=await chat.evaluate("(async()=>{const p=document.querySelector('.message-generated-file').title;return Array.from(new Uint8Array(await window.__TAURI_INTERNALS__.invoke('read_workspace_file',{path:p})));})()");
                assert.ok(Buffer.from(bytes).equals(await fs.readFile(file.path)),'all DOCX bytes from chat match');
                if(process.env.VERA_QA_COMPARE_FIXTURE_OUTPUT==='1'){const out=path.resolve(__dirname,'../../build/scheduled-research-qa/fixture-comparison');await fs.mkdir(out,{recursive:true});await fs.copyFile(file.path,path.join(out,'synthetic-comparison.docx'));}
            }
        }
        for(const payload of prompts){assert.deepEqual(payload.map(m=>m.role),['system','user']);assert.ok(JSON.stringify(payload).includes('Kestrel Prism'));assert.ok(JSON.stringify(payload).includes('Ivory Rotor'));}
        if(!before&&scenario==='good'){assert.ok(measure[0].peak>=2&&measure[0].peak<=3);}
        if(process.env.VERA_WEB_MEASURE)await fs.writeFile(process.env.VERA_WEB_MEASURE+'-'+scenario+'.json',JSON.stringify(measure[0],null,2));
    } finally {await app?.stop();if(server.listening){server.closeAllConnections();server.close();}}
});