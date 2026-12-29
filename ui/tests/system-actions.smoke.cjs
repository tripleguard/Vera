// Real renderer + native Rust IPC; isolated profile and inert Windows shortcuts.
// The system fixture MUST be enabled. No OS application, volume, or brightness is altered.
const test=require('node:test'),assert=require('node:assert/strict'),http=require('node:http'),path=require('node:path');
const fs=require('node:fs/promises'),{once}=require('node:events'),{execFileSync}=require('node:child_process');
const {desktop,until,createSmokeDirectory}=require('./webview2.cjs');
const {seedHistory,readMessages}=require('./profile-fixture.cjs');
const session='native-system-fixture',box='.vera-workspace-composer input[role="combobox"]';
function link(shortcut,target,args){
    const script="$ErrorActionPreference='Stop'; $s=New-Object -ComObject WScript.Shell; $l=$s.CreateShortcut($env:QA_LINK); $l.TargetPath=$env:QA_TARGET; $l.Arguments=$env:QA_ARGS; $l.WorkingDirectory=[IO.Path]::GetDirectoryName($env:QA_TARGET); $l.Save()";
    execFileSync('powershell.exe',['-NoProfile','-EncodedCommand',Buffer.from(script,'utf16le').toString('base64')],
        {windowsHide:true,timeout:10000,env:{...process.env,QA_LINK:shortcut,QA_TARGET:target,QA_ARGS:args}});
}
async function provider(){
    let calls=0;
    const server=http.createServer((req,res)=>{
        if(req.url==='/v1/models')return res.end(JSON.stringify({data:[{id:'fixture'}]}));
        if(req.url==='/v1/chat/completions'){calls++;return res.writeHead(500).end('deterministic system action must not call a model');}
        res.writeHead(404).end();
    });
    server.listen(0,'127.0.0.1');await once(server,'listening');
    return {endpoint:'http://127.0.0.1:'+server.address().port+'/v1',calls:()=>calls,close:()=>{server.closeAllConnections();server.close();}};
}
async function boot(locale,fixture,seedVoice){
    const server=await provider(),directory=await createSmokeDirectory('vera-system-actions-'),data=path.join(directory,'Vera','data');
    const apps=path.join(directory,'apps'),work=path.join(directory,'project'),first=path.join(apps,'first'),second=path.join(apps,'second'),exe=path.join(directory,'inert.exe');
    await fs.mkdir(data,{recursive:true});await fs.mkdir(first,{recursive:true});await fs.mkdir(second,{recursive:true});await fs.mkdir(work);
    await fs.writeFile(exe,'Fixture bytes; not an executable.');
    const p1=path.join(first,'QA Editor.lnk'),p2=path.join(second,'QA Editor.lnk');link(p1,exe,'--profile=A');
    await fs.writeFile(path.join(first,'Dota 2.url'),'[InternetShortcut]\r\nURL=steam://rungameid/570\r\n');
    await fs.writeFile(path.join(first,'Unsafe Example.url'),'[InternetShortcut]\r\nURL=https://example.test/\r\n');
    await fs.writeFile(path.join(data,'config.json'),JSON.stringify({
        interface:{language:locale},model:{use_external_server:true,external_api_url:server.endpoint,external_model:'fixture',ctx_size:8192,max_tokens:64},
        discovery:{app_roots:[apps]},commands:{'QA Alias':{open:[exe]},'Arg Alias':{open:[exe,'--unexpected']}},
        audio:{voice_enabled:!!seedVoice,wake_enabled:false},tts:{speak_responses:'off'}
    }));
    seedHistory(data,{id:session,title:'Synthetic system test',messages:[['user','Fixture session.',{task_id:'seed'}],['assistant','Ready.',{task_id:'seed'}]]});
    if(seedVoice){
        const voice=path.join(directory,'rust-chat');await fs.mkdir(voice,{recursive:true});
        await fs.copyFile(seedVoice,path.join(voice,'voice-fixture.wav'));
    }
    const environment=d=>({VERA_RUST_CHAT_PROFILE:d,VERA_RUST_CHAT_URL:server.endpoint,VERA_RUST_CHAT_MODEL:'fixture',VERA_SMOKE_SYSTEM_FIXTURE:'1',
        ...(seedVoice?{VERA_SMOKE_VOICE_SOURCE:'wav',VERA_EXPERIMENTAL_ASR:'tinyasr',VERA_SMOKE_ASR_REALTIME:'1'}:{})});
    let app;
    try{
        app=await desktop('localStorage.setItem("vera_active_session_id",'+JSON.stringify(session)+');',
            {directory,args:['--rust-chat'],environment});
        const chat=await app.view('chat');
        await until(()=>chat.evaluate("!!document.querySelector("+JSON.stringify(box+':enabled')+")"),'Native composer ready',30000);
        await chat.evaluate('localStorage.setItem("vera_workspace_directory",'+JSON.stringify(work)+')');
        return {app,chat,data,server,exe,p1,p2,fixture};
    }catch(error){if(app)await app.stop();server.close();throw error}
}
async function reply(f,invoke,tool,outcome,match){
    const last=readMessages(f.data).at(-1)?.id??0;
    await invoke();
    const row=await until(()=>readMessages(f.data).find(r=>r.role==='assistant'&&r.id>last),'Native persisted '+tool+' receipt',25000)
        .catch(async error=>{const state=await f.chat.evaluate('({input:document.querySelector(".vera-workspace-composer-input")?.value,send:document.querySelector(".composer-send")?.outerHTML,session:localStorage.getItem("vera_active_session_id"),body:document.body.innerText.slice(-1200)})');throw new Error(error.message+'\n'+JSON.stringify(readMessages(f.data).slice(-3))+'\n'+JSON.stringify(state)+'\n'+f.app.log())});
    const receipts=JSON.parse(row.metadata_json||'{}').tool_receipts;
    assert.equal(receipts?.length,1,row.content);
    assert.equal(receipts[0].name,tool,row.content);
    assert.equal(receipts[0].outcome,outcome,row.content);
    if(match)assert.match(row.content,match);
    return row;
}
const send=(f,text,tool,outcome,match)=>reply(f,async()=>{
    await until(()=>f.chat.evaluate('!!document.querySelector('+JSON.stringify(box+':enabled')+')'),'Composer ready');
    await f.chat.evaluate('(()=>{const e=document.querySelector('+JSON.stringify(box)+');e.focus();Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value").set.call(e,'+JSON.stringify(text)+');e.dispatchEvent(new Event("input",{bubbles:true}));})()');
    await until(()=>f.chat.evaluate('document.querySelector('+JSON.stringify(box)+').value==='+JSON.stringify(text)),'User input ready');
    await until(()=>f.chat.evaluate('!!document.querySelector(".composer-send:enabled")'),'Send button ready');
    await f.chat.evaluate('document.querySelector(".composer-send").click()');
},tool,outcome,match);

test('Native system commands use the exact auto-refreshing application index, RU and EN',{timeout:100000},async t=>{
    const f=await boot('ru',true);
    try{
        for(const [text,tool,match] of [
            ['звук 5','system_sound',/"percent":50/],
            ['яркость пятьдесят процентов','system_brightness',/"percent":50/],
            ['открой QA Alias','open_app',/Стенд Windows.*QA Alias/s],
            ['открой приложение «QA Editor»','open_app',/Стенд Windows.*QA Editor/s],
            ['запусти QA Editor','open_app',/Стенд Windows.*QA Editor/s],
            ['закрой приложение «QA Editor»','close_app',/Стенд Windows.*close/s],
            ['открой Dota 2','open_app',/Fixture: Steam launch request for Dota 2/],
        ])await send(f,text,tool,'ok',match);
        await send(f,'открой Arg Alias','open_app','needs_input');
        await send(f,'открой Missing App','open_app','error');
        await send(f,'открой Unsafe Example','open_app','error');
        link(f.p2,f.exe,'--profile=B');
        await new Promise(r=>setTimeout(r,150));
        await send(f,'открой QA Editor','open_app','needs_input',/несколько/);
        await fs.unlink(f.p2);await new Promise(r=>setTimeout(r,150));
        await send(f,'открой QA Editor','open_app','ok',/Стенд Windows/);
        await f.chat.evaluate('window.__TAURI_INTERNALS__.invoke("agent_profile",{action:{type:"set_language",language:"en"}})');
        await send(f,'set volume to twenty-five percent','system_sound','ok',/"percent":25/);
        await send(f,'brightness five','system_brightness','ok',/"percent":50/);
        await send(f,'open QA Editor','open_app','ok',/Windows fixture confirmed/);
        await send(f,'open app "QA Editor"','open_app','ok',/Windows fixture confirmed/);
        await fs.unlink(f.p1);await new Promise(r=>setTimeout(r,150));
        await send(f,'open QA Editor','open_app','error',/was not found/);
        assert.equal(f.server.calls(),0);
        t.diagnostic('Native actual resolver, 17 direct RU/EN requests, 0 LLM calls, simulated Windows actions; added/replaced/removed shortcut, ambiguous/missing, aliases, Steam validated.');
    }finally{await f.app.stop();f.server.close();}
});

for(const lang of ['ru','en']){
    const wav=process.env['VERA_SYSTEM_VOICE_FIXTURE_'+lang.toUpperCase()];
    test('Native '+lang+' synthetic voice routes a system command without a model',{timeout:95000,skip:!wav},async t=>{
        const f=await boot(lang,true,wav);
        try{
            const mic=lang==='ru'?'[aria-label="Включить голосовой ввод"]':'[aria-label="Start voice input"]';
            await reply(f,async()=>{
                await until(()=>f.chat.evaluate('!!document.querySelector('+JSON.stringify(mic+':enabled')+')'),'Synthetic waveform microphone ready',30000);
                await f.chat.evaluate('document.querySelector('+JSON.stringify(mic)+').click()');
            },'system_sound','ok',/"percent":50/);
            assert.equal(f.server.calls(),0);
            t.diagnostic('ASR waveform → same deterministic system tool, no physical mic, no audio output; Windows mock only.');
        }finally{await f.app.stop();f.server.close();}
    });
}
