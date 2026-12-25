// Two synthetic publishers, a scripted model, and a real isolated native scheduler.
// This checks the source/attachment contract; it is NOT live web or GGUF evidence.
const test=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs/promises');
const http=require('node:http');
const {once}=require('node:events');
const {setTimeout:delay}=require('node:timers/promises');
const {execFileSync}=require('node:child_process');
const path=require('node:path');
const {desktop,until,createSmokeDirectory}=require('./webview2.cjs');
const {readMessages}=require('./profile-fixture.cjs');

test('offline scheduled comparison enforces two publishers, six subject-specific facts and bounded correction',{timeout:150000},async t=>{
    const directory=await createSmokeDirectory('vera-schedule-compare-matrix-'),data=path.join(directory,'Vera','data');
    const subjects=['Blue Harbor Observatory','Red Mesa Observatory'];
    const hosts=['harbor-archive.test','mesa-register.test'];
    const facts=[['1981','Kestrel Prism','measure ocean salinity gradients'],['2007','Ivory Rotor','measure surface soil moisture']];
    const published=hosts.map((h,i)=>'https://'+h+'/instruments');
    let app,mode='good',calls=0;const search=[],reads=[],prompts=[];
    const server=http.createServer(async(req,res)=>{
        if(req.url==='/v1/models')return res.writeHead(200,{'Content-Type':'application/json'}).end(JSON.stringify({data:[{id:'comparison-fixture'}]}));
        if(req.url==='/v1/chat/completions'){
            let raw='';for await(const c of req)raw+=c;const messages=JSON.parse(raw).messages;prompts.push(messages);calls++;
            const patch=messages.at(-1)?.content?.includes('Output ONLY these field IDs');
            // Return only the missing cell on day three: a regenerated whole sheet must not be required.
            const answer=mode==='repair'&&patch?'B3: measure surface soil moisture [2]':['A1: 1981 [1]','A2: Kestrel Prism [1]','A3: measure ocean salinity gradients [1]','B1: 2007 [2]','B2: Ivory Rotor [2]',mode!=='good'?'B3: Fictitious study number QZ-9987 [2]':'B3: measure surface soil moisture [2]'].join('\n');
            return res.writeHead(200,{'Content-Type':'text/event-stream'}).end('data: '+JSON.stringify({choices:[{delta:{content:answer},finish_reason:'stop'}]})+'\n\ndata: [DONE]\n\n');
        }
        const u=new URL(req.url,'http://fixture');
        if(u.pathname==='/search.brave.com/search'||u.pathname==='/lite.duckduckgo.com/lite/'){
            const q=u.searchParams.get('q')||'';search.push(q);
            const n=q.toLowerCase().includes('red mesa')?1:0;
            const a='<a class="result-link" href="'+published[n]+'">'+subjects[n]+' archive</a>';
            return res.writeHead(200,{'Content-Type':'text/html'}).end('<div class="snippet">'+a+'</div>');
        }
        const n=hosts.findIndex(h=>u.pathname==='/'+h+'/instruments');
        if(n>=0){
            reads.push(n);await delay(400);const [year,instrument,goal]=facts[n];
            return res.writeHead(200,{'Content-Type':'text/html'}).end('<html><title>'+subjects[n]+'</title><main><p>'+subjects[n]+' archive. Its opening year is '+year+'. The main instrument is '+instrument+'. Its fieldwork aims to '+goal+'. Researchers maintain an annual calibration log.</p></main></html>');
        }
        return res.writeHead(404).end();
    });
    try {
        server.listen(0,'127.0.0.1');await once(server,'listening');const origin='http://127.0.0.1:'+server.address().port,ep=origin+'/v1';
        await fs.mkdir(data,{recursive:true});await fs.writeFile(path.join(data,'config.json'),JSON.stringify({model:{use_external_server:true,external_api_url:ep,external_model:'comparison-fixture'},interface:{language:'en'},web_search:{max_sources:2,allowed_domains:hosts},audio:{voice_enabled:false,wake_enabled:false},tts:{speak_responses:'off'}}));
        const setTime=(d,h,m)=>fs.writeFile(path.join(data,'fixture-automation-clock.txt'),new Date(2026,11,d,h,m,0).toISOString());
        await setTime(24,8,59);
        app=await desktop('window.__veraTestRenderer=true;', {directory,args:['--rust-chat'],environment:root=>({VERA_RUST_CHAT_PROFILE:root,VERA_RUST_CHAT_MODEL:'comparison-fixture',VERA_RUST_CHAT_URL:ep,VERA_SMOKE_SYSTEM_FIXTURE:'1',VERA_SMOKE_WEB_FIXTURE:origin})});
        const chat=await app.view('chat'),pcall=action=>chat.evaluate("window.__TAURI_INTERNALS__.invoke('agent_profile',{action:"+JSON.stringify(action)+"})");
        await until(()=>chat.evaluate("!!document.querySelector('.vera-workspace-composer input[role=combobox]:enabled, .vera-workspace-composer textarea:enabled')"),'composer ready');
        const job={id:'fixture-comparison',name:'Two synthetic observatories',task_text:'Research Blue Harbor Observatory and Red Mesa Observatory on the web. Create a Word document named "comparison.docx". Compare their opening years, main instruments and fieldwork goals. Use at least two independent sources and attach the file in chat.',recurring:'daily',time:'09:00',created_at:'2026-12-24-08-59',enabled:true,agent_task:true,notify_only:false};
        await pcall({type:'save_heartbeat',tasks:[job]});
        for(const [d,which] of [[24,'good'],[25,'bad'],[26,'repair']]){
            mode=which;const beforeReads=reads.length;await setTime(d,9,0);await pcall({type:'save_heartbeat',tasks:[job]});
            // Opening an automation's conversation during its next scheduled
            // run polls the meter with the currently displayed workspace.
            // That must not reassign the separate pinned delivery folder.
            await until(()=>reads.length>beforeReads,'web reading for this scheduled run');
            await chat.evaluate("window.__TAURI_INTERNALS__.invoke('agent_session',{action:{type:'context_state',session_id:"+JSON.stringify('schedule-'+job.id)+",workspace:null}})");
            const st=await until(async()=>{const [r]=await pcall({type:'heartbeat'});return r.run_count===d-23?r:false;},'one scheduled execution',30000);
            const rows=readMessages(data,'schedule-'+job.id),answer=rows.at(-1),file=JSON.parse(answer.metadata_json||'{}').generated_file;
            t.diagnostic(JSON.stringify({mode,status:st.last_status,calls,reads,search,answer:answer.content}));
            if(which!=='bad'){
                assert.equal(st.last_status,'success',answer.content);assert.equal(calls,which==='repair'?5:1);
                if(which==='repair'){
                    const targets=prompts.at(-1).at(-1).content.split('No other lines.').at(-1).split('Correction required:')[0];
                    assert.match(targets,/B3:/);assert.doesNotMatch(targets,/A[1-3]:|B[12]:/);
                }
                assert.ok(file?.path&&file.name==='comparison.docx');
                const paragraphs=execFileSync('tar.exe',['-xOf',file.path,'word/document.xml'],{encoding:'utf8'}).split('</w:p>').map(p=>p.replace(/<[^>]+>/g,'')).join('\n');
                const relationships=execFileSync('tar.exe',['-xOf',file.path,'word/_rels/document.xml.rels'],{encoding:'utf8'});
                const a=paragraphs.indexOf(subjects[0]),b=paragraphs.indexOf(subjects[1],a+subjects[0].length);
                // The cover/title may contain both subjects. Match actual subject section boundaries.
                const sections=paragraphs.split(/\r?\n/);const i=sections.findIndex(s=>s.trim()===subjects[0]),j=sections.findIndex(s=>s.trim()===subjects[1]);
                assert.ok(a>=0&&b>a&&i>=0&&j>i,paragraphs);
                const body=[sections.slice(i+1,j).join('\n'),sections.slice(j+1).join('\n').split(/\bSources\b/i)[0]];
                for(let n=0;n<2;n++){for(const fact of facts[n])assert.ok(body[n].includes(fact),body[n]);assert.ok(!body[n].includes(facts[1-n][1]),body[n]);assert.ok(relationships.includes(published[n]));assert.ok(reads.includes(n));}
                if(which==='repair')continue; // Already validated the repaired DOCX and its sources above.
                await chat.evaluate("document.querySelector('.sidebar-schedule').click()");await until(()=>chat.evaluate("!!document.querySelector('.schedule-entry button:nth-child(2)')"),'result entry');await chat.evaluate("document.querySelector('.schedule-entry button:nth-child(2)').click()");await until(()=>chat.evaluate("!!document.querySelector('.message-generated-file')"),'attachment card');
                const bytes=await chat.evaluate("(async()=>{const p=document.querySelector('.message-generated-file').title;return Array.from(new Uint8Array(await window.__TAURI_INTERNALS__.invoke('read_workspace_file',{path:p})));})()");
                assert.ok(Buffer.from(bytes).equals(await fs.readFile(file.path)),'all DOCX bytes from chat match');
                if(process.env.VERA_QA_COMPARE_FIXTURE_OUTPUT==='1'){const out=path.resolve(__dirname,'../../build/scheduled-research-qa/fixture-comparison');await fs.mkdir(out,{recursive:true});await fs.copyFile(file.path,path.join(out,'synthetic-comparison.docx'));}
            } else {
                assert.equal(st.last_status,'failed',answer.content);assert.ok(!file);assert.equal(calls,3,'one normal draft on day one, two attempts for unsupported claims on day two');
                assert.match(answer.content,/not delivered|not created/i);
            }
        }
        for(const payload of prompts){assert.deepEqual(payload.map(m=>m.role),['system','user']);assert.ok(JSON.stringify(payload).includes('Kestrel Prism'));assert.ok(JSON.stringify(payload).includes('Ivory Rotor'));}
    } finally {await app?.stop();if(server.listening){server.closeAllConnections();server.close();}}
});