// Regression for zero-inference, repeated deliveries: the second scheduled file must not overwrite the first.
const test=require('node:test'), assert=require('node:assert/strict'),http=require('node:http'),path=require('node:path');
const fs=require('node:fs/promises'),{once}=require('node:events');
const {desktop,until,createSmokeDirectory}=require('./webview2.cjs'),{readMessages}=require('./profile-fixture.cjs');
test('A chat-created daily text file has independent verified attachments on successive slots', {timeout:90000},async()=>{
    const directory=await createSmokeDirectory('vera-schedule-file-'), data=path.join(directory,'Vera','data');
    let app,calls=0;
    const server=http.createServer((req,res)=>{if(req.url==='/v1/models') return res.end(JSON.stringify({data:[{id:'no-inference'}]}));if(req.url==='/v1/chat/completions')calls++;res.writeHead(404).end();});
    try{
        server.listen(0,'127.0.0.1');await once(server,'listening');const ep='http://127.0.0.1:'+server.address().port+'/v1';
        await fs.mkdir(data,{recursive:true});await fs.writeFile(path.join(data,'config.json'),JSON.stringify({model:{use_external_server:true,external_api_url:ep,external_model:'no-inference'},audio:{voice_enabled:false},tts:{speak_responses:'off'}}));
        const day=new Date();day.setDate(day.getDate()+1);const clock=(offset,h,m)=>fs.writeFile(path.join(data,'fixture-automation-clock.txt'),new Date(day.getFullYear(),day.getMonth(),day.getDate()+offset,h,m).toISOString());
        await clock(0,8,59);
        app=await desktop('window.__veraTestRenderer=true;',{directory,args:['--rust-chat'],environment:root=>({VERA_RUST_CHAT_PROFILE:root,VERA_RUST_CHAT_URL:ep,VERA_RUST_CHAT_MODEL:'no-inference',VERA_SMOKE_SYSTEM_FIXTURE:'1'})});
        const chat=await app.view('chat'),pcall=action=>chat.evaluate("window.__TAURI_INTERNALS__.invoke('agent_profile',{action:"+JSON.stringify(action)+"})");
        const box='.vera-workspace-composer input[role="combobox"]';
        await until(()=>chat.evaluate("!!document.querySelector("+JSON.stringify(box+':enabled')+")"),'composer ready');
        const text='Запланируй создай файл «brief.txt» с текстом «Сводка готова» каждый день в 09:00';
        await chat.evaluate("(function(){const i=document.querySelector("+JSON.stringify(box)+");Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(i,"+JSON.stringify(text)+");i.dispatchEvent(new Event('input',{bubbles:true}));})()");
        await until(()=>chat.evaluate("document.querySelector("+JSON.stringify(box)+").value==="+JSON.stringify(text)),'input set');
        await chat.evaluate('document.querySelector('+JSON.stringify(box)+').form.requestSubmit()');
        const state=()=>pcall({type:'heartbeat'}), first=await until(async()=>(await state())[0]||false,'chat did not schedule file');
        assert.equal(first.agent_task,true);const session='schedule-'+first.id;
        const wake=async()=>pcall({type:'save_heartbeat',tasks:await state()});
        async function deliver(offset){
            if(offset){await clock(offset,8,59);await wake();}
            await clock(offset,9,0);await wake();
            await until(async()=>{let [j]=await state();return j.run_count===offset+1;},'scheduled slot '+offset);
            assert.equal((await state())[0].last_status,'success');
            const row=readMessages(data,session).filter(r=>r.role==='assistant').at(-1),file=JSON.parse(row.metadata_json).generated_file;
            assert.equal(file.name,'brief.txt');assert.equal(await fs.readFile(file.path,'utf8'),'Сводка готова');
            return file.path;
        }
        const a=await deliver(0),b=await deliver(1);assert.notEqual(a,b);assert.equal(await fs.readFile(a,'utf8'),'Сводка готова');
        assert.equal(calls,0,'A literal file does not use a model');assert.equal(readMessages(data,session).filter(r=>r.role==='assistant').length,2);
    }finally{await app?.stop();if(server.listening){server.closeAllConnections();server.close();}}
});
