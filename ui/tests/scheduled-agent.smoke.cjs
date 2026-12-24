const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const http = require('node:http');
const { once } = require('node:events');
const path = require('node:path');
const { desktop, until, createSmokeDirectory } = require('./webview2.cjs');
const { readMessages } = require('./profile-fixture.cjs');

test('Scheduled instruction runs once through the chat queue and persists in its own session', {timeout: 360000}, async t => {
    const directory = await createSmokeDirectory('vera-scheduled-');
    const data = path.join(directory,'Vera','data');
    await fs.mkdir(data,{recursive:true});
    const weights = process.env.VERA_HARNESS_GGUF;
    let calls = 0;
    const server = http.createServer((req,res)=>{
        if(req.url==='/v1/models') return res.end(JSON.stringify({data:[{id:'fixture'}]}));
        if(req.url!=='/v1/chat/completions') return res.writeHead(404).end();
        calls++;
        req.resume();
        res.writeHead(200,{'Content-Type':'text/event-stream'});
        res.end('data: '+JSON.stringify({choices:[{delta:{content:'Лунный маяк сияет.'},finish_reason:'stop'}]})+'\n\ndata: [DONE]\n\n');
    });
    if(!weights) {server.listen(0,'127.0.0.1');await once(server,'listening');}
    const endpoint = weights ? undefined : 'http://127.0.0.1:'+server.address().port+'/v1';
    const model = weights ? {path:path.resolve(weights),ctx_size:8192,server_port:0,vision_support:'disabled',threads:6,threads_batch:6,max_tokens:380}
        : {use_external_server:true,external_api_url:endpoint,external_model:'fixture'};
    await fs.writeFile(path.join(data,'config.json'),JSON.stringify({model,audio:{voice_enabled:false,wake_enabled:false},tts:{speak_responses:'off'}}));
    const clock = date=>fs.writeFile(path.join(data,'fixture-automation-clock.txt'),date.toISOString());
    await clock(new Date(2026,2,10,8,59,45));
    let app;
    try {
        app=await desktop('window.__veraTestRenderer=true;', {directory,args:['--rust-chat'],environment:root=>({
            VERA_RUST_CHAT_PROFILE:root,VERA_RUST_CHAT_URL:endpoint,VERA_RUST_CHAT_MODEL:weights?undefined:'fixture',VERA_SMOKE_SYSTEM_FIXTURE:'1'
        })});
        const chat=await app.view('chat');
        const profile=action=>chat.evaluate("window.__TAURI_INTERNALS__.invoke('agent_profile',{action:"+JSON.stringify(action)+"})");
        await until(()=>chat.evaluate('!!document.querySelector(\'[aria-label="Включить голосовой ввод"]:enabled\')'),'agent ready',150000);
        const job={id:'scheduled-test',name:'Утреннее творчество',task_text:'Придумай одно короткое предложение со словом «маяк». Ответь только этим предложением.',
            recurring:'daily',time:'09:00',created_at:'2026-03-10-08-59',enabled:true,agent_task:true,notify_only:false};
        await clock(new Date(2026,2,10,9,0,0));
        const save=()=>profile({type:'save_heartbeat',tasks:[job]});
        await save();
        const state=async()=> (await profile({type:'heartbeat'}))[0];
        await until(async()=> (await state()).run_count===1,'schedule completed',165000);
        const result=await state();
        assert.equal(result.last_status,'success',result.last_error);
        await save();
        const rows=readMessages(data,'schedule-'+job.id);
        assert.deepEqual(rows.map(row=>row.role),['user','assistant']);
        assert.equal(rows[0].content,job.task_text);
        assert.match(rows[1].content,/маяк/i);
        if(!weights) assert.equal(calls,1);
        await until(()=>chat.evaluate('[...document.querySelectorAll(".session-row-title")].some(n=>n.textContent.includes("Утреннее творчество"))'),'schedule session visible',15000);
        await chat.evaluate('document.querySelector(".sidebar-schedule").click()');
        await until(()=>chat.evaluate('!!document.querySelector(".schedule-entry button:nth-child(2)")'),'result available in schedule');
        await chat.evaluate('document.querySelector(".schedule-entry button:nth-child(2)").click()');
        await until(()=>chat.evaluate('document.querySelector(".vera-workspace-messages")?.innerText.includes('+JSON.stringify(rows[1].content)+')'),'scheduled answer opens in chat');
        assert.equal((await state()).run_count,1);
        t.diagnostic((weights?path.basename(weights):'fixture')+' · '+rows[1].content.slice(0,120));
    } finally {if(app)await app.stop();if(server.listening){server.closeAllConnections();server.close();}}
});
