const test=require('node:test');
const assert=require('node:assert/strict');
const path=require('node:path');
const fs=require('node:fs/promises');
const http=require('node:http');
const {once}=require('node:events');
const {renderer,desktop,until, createSmokeDirectory}=require('./webview2.cjs');
const {seedHistory}=require('./profile-fixture.cjs');
const q=JSON.stringify, composer='.vera-workspace-composer-input', undo='.rewind-cancel-button';
const wait=async(tab,expr,why)=>{try{return await until(()=>tab.evaluate('Boolean('+expr+')').catch(()=>false),why,18000);}catch(error){const state=await tab.evaluate('({draft:document.querySelector(".vera-workspace-composer-input")?.value,error:document.querySelector(".rewind-inline-error")?.innerText,chat:document.querySelector(".vera-workspace-messages")?.innerText?.slice(-500),undo:document.querySelector(".rewind-cancel-button")?.outerHTML})').catch(()=>({}));throw new Error(why+': '+JSON.stringify(state),{cause:error});}};
async function click(tab,sel){await wait(tab,'!!document.querySelector('+q(sel+':enabled')+')','Control '+sel);await tab.evaluate('document.querySelector('+q(sel)+').click()');}
async function setValue(tab,sel,value){
    await wait(tab,'!!document.querySelector('+q(sel+':enabled')+')','Composer ready');
    await tab.evaluate('(()=>{const e=document.querySelector('+q(sel)+');e.focus();Object.getOwnPropertyDescriptor(e instanceof HTMLTextAreaElement?HTMLTextAreaElement.prototype:HTMLInputElement.prototype,"value").set.call(e,'+q(value)+');e.setSelectionRange(e.value.length,e.value.length);e.dispatchEvent(new Event("input",{bubbles:true}));})()');
    await wait(tab,'document.querySelector('+q(sel)+')?.value==='+q(value),'Edited text entered');
}
const value=(tab,sel)=>tab.evaluate('document.querySelector('+q(sel)+')?.value');
const text=(tab,sel)=>tab.evaluate('document.querySelector('+q(sel)+')?.textContent || ""');
async function key(tab,k,code){for(const type of ['keyDown','keyUp'])await tab.command('Input.dispatchKeyEvent',{type,key:k,code:k,windowsVirtualKeyCode:code,...(type==='keyDown'&&k==='Enter'?{text:'\r',unmodifiedText:'\r'}:{})});}
async function screenshot(tab,name){if(!process.env.VERA_REWIND_SCREENSHOTS)return;await fs.mkdir(process.env.VERA_REWIND_SCREENSHOTS,{recursive:true});const {data}=await tab.command('Page.captureScreenshot',{format:'png',captureBeyondViewport:false});await fs.writeFile(path.join(process.env.VERA_REWIND_SCREENSHOTS,name+'.png'),Buffer.from(data,'base64'));}
const row=id=>'[data-message-id="'+id+'"] .message-edit-button';
const stages=async(chat,old)=>wait(chat,'!!document.querySelector('+q(undo)+') && document.querySelector('+q(composer+':enabled')+')?.value==='+q(old),'One click restored prompt and exposes Cancel');
const absent=(tab,sel,why)=>wait(tab,'!document.querySelector('+q(sel)+')',why);
const noModal=tab=>tab.evaluate('!document.querySelector("dialog.rewind-dialog,.rewind-dialog[open]")');

for(const locale of ['ru','en'])test('Staged rewind UI '+locale+': direct pencil, compact Cancel, old draft restored, conflict and explicit submit', {timeout:80000},()=>renderer(`
    localStorage.setItem('vera_active_session_id','rewind-fixture');
    agent.profile.language=()=>${q(locale)};
    const a={id:'rewind-fixture',title:'Branch demo',source:'chat',created_at:1,updated_at:1};
    const b={id:'other-fixture',title:'Other chat',source:'chat',created_at:2,updated_at:2};
    const msg=(id,role,content,metadata)=>({id,session_id:a.id,role,content,metadata,created_at:id,kind:'text'});
    agent.rows=[
        msg(1,'user','First fact'),msg(2,'assistant','Kept reply'),
        msg(3,'user','Old text',{file_name:'original.txt',file_size:8,attachment_id:'e'.repeat(32)}),
        msg(4,'assistant','Lost reply'),msg(5,'user','Lost followup')];
    agent.starts=0;agent.cancels=0;agent.conflict=true;agent.epoch='old';agent.pending=null;agent.previous=null;
    agent.session=action=>{
        const session=action.session_id===b.id?b:a;
        if(action.type==='rewind_state'){
            if(agent.pending&&agent.actions.some(x=>x.type==='submit'))agent.pending=null;
            return {pending:session.id===a.id?agent.pending:null};
        }
        if(action.type==='rewind_start'){
            agent.starts++;
            if(agent.conflict)throw ${q(locale==='ru'?'Файл изменился. Откат не выполнен.':'File changed. Rewind was not applied.')};
            const target=agent.rows.find(r=>r.id===action.message_id);agent.previous=[...agent.rows];
            agent.rows=agent.rows.filter(r=>r.id<action.message_id);agent.epoch='new'+agent.starts;
            return agent.pending={undo_token:'token-'+agent.starts,undo_available:true,workspace:action.workspace??null,scope_mismatch:false,recovering:false,epoch:agent.epoch,message_id:target.id,text:target.content,attachment_id:'e'.repeat(32),attachment_name:'original.txt',attachment_size:8,removed_messages:3,removed_through_id:5,restored_files:1,untracked:[]};
        }
        if(action.type==='rewind_cancel'){
            if(action.undo_token!==agent.pending?.undo_token)throw 'Invalid token';
            agent.cancels++;const result=agent.pending;agent.rows=agent.previous;agent.pending=null;agent.epoch='old';
            return {epoch:'old',message_id:result.message_id,removed_through_id:5,restored_files:1};
        }
        if(action.type==='context_state')return {epoch:agent.epoch,report:null,checkpoint:null};
        return {session,sessions:[a,b],messages:session.id===a.id?agent.rows:[],has_more:false,next_before_id:null};
    };
`,async(chat,app,widget)=>{
    await wait(chat,'document.documentElement.lang==='+q(locale)+' && !!document.querySelector('+q(row(3))+')','History hydrated');
    assert.equal(await chat.evaluate('document.querySelector("[data-message-id=\\\"3\\\"] .rewind-actions").childElementCount'),1,'One pencil only');
    const before=await text(chat,'.vera-workspace-messages');
    await setValue(chat,composer,'Current unsent draft');
    await chat.evaluate('(()=>{const el=document.querySelector("input[type=file]");const dt=new DataTransfer();dt.items.add(new File(["x"],"prior.txt",{type:"text/plain"}));el.files=dt.files;el.dispatchEvent(new Event("change",{bubbles:true}));return true;})()');
    await wait(chat,'document.querySelector(".attachment-preview-wrap")?.textContent.includes("prior.txt")','Prior attachment selected');
    await chat.command('Emulation.setDeviceMetricsOverride',{width:1180,height:770,deviceScaleFactor:1,mobile:false});
    await click(chat,row(3));
    await wait(chat,'!!document.querySelector(".rewind-inline-error")','Conflict appears as inline error');
    assert.equal(await text(chat,'.vera-workspace-messages'),before);assert.equal(await value(chat,composer),'Current unsent draft');
    assert.equal(await chat.evaluate('!document.querySelector('+q(undo)+')'),true);assert.ok(await noModal(chat));
    await screenshot(chat,'rewind-conflict-'+locale);
    await chat.evaluate('window.testAgent.conflict=false;true');
    await wait(chat,'!!document.querySelector('+q(row(3))+')','Retry available');
    await chat.evaluate('document.querySelector('+q(row(3))+').focus();true');
    await screenshot(chat,'rewind-before-'+locale);
    await key(chat,'Enter',13);await stages(chat,'Old text');
    await wait(chat,'document.querySelector(".vera-workspace-messages")?.textContent.includes("First fact") && !document.querySelector(".vera-workspace-messages")?.textContent.includes("Lost reply")','Suffix disappears without modal');
    assert.ok(await noModal(chat));
    assert.equal(await text(chat,undo),locale==='ru'?'Отменить':'Cancel');
    assert.match(await text(chat,'.attachment-preview-wrap'),/original\.txt/);
    await chat.evaluate('window.testAgent.emit({type:"chat",session_id:"rewind-fixture",role:"assistant",message_id:4,task_id:"stale",text:"Late old answer"});true');
    assert.doesNotMatch(await text(chat,'.vera-workspace-messages'),/Late old answer/);
    assert.equal(await chat.evaluate('window.testAgent.actions.filter(a=>a.type==="submit").length'),0);
    const edited='Updated text\nSecond line';
    await setValue(chat,composer,edited);
    await chat.command('Emulation.setDeviceMetricsOverride',{width:390,height:700,deviceScaleFactor:1,mobile:false});
    const hideSessions='.session-sidebar-top button[aria-label='+q(locale==='ru'?'Скрыть сессии':'Hide sessions')+']';
    if(await chat.evaluate('!!document.querySelector('+q(hideSessions)+')'))await click(chat,hideSessions);
    // The drawer remains mounted to preserve search and scroll. Wait for hidden, inert and offscreen, not teardown.
    await wait(chat,'(()=>{const d=document.querySelector("#sessions-drawer");return d?.inert && d.getAttribute("aria-hidden")==="true" && d.getBoundingClientRect().right<=1})()','Narrow drawer closed so the whole composer is accessible');
    for(const theme of ['sakura','obsidian','daylight','graphite','terminal','aurora']){
        await widget.evaluate('window.veraDesktop.send("theme-updated",'+q(theme)+');true');
        await wait(chat,'document.documentElement.dataset.veraTheme==='+q(theme),'Theme changed');
        const box=await chat.evaluate('(()=>{const b=document.querySelector(".rewind-cancel-button").getBoundingClientRect(),r=document.querySelector(".vera-workspace-composer").getBoundingClientRect();return {w:b.width,h:b.height,left:b.left,right:b.right,top:b.top,bottom:b.bottom,composerLeft:r.left,composerRight:r.right,composerBottom:r.bottom,view:innerWidth,visible:document.elementFromPoint(b.x+b.width/2,b.y+b.height/2)?.closest(".rewind-cancel-button")!==null};})()');
        assert.ok(box.w<=120&&box.h<=31&&box.left>=box.composerLeft&&box.right<=box.composerRight+1&&box.bottom<=box.composerBottom+1&&box.right<=box.view&&box.visible,JSON.stringify(box));
        if(theme==='sakura')await screenshot(chat,'rewind-staged-narrow-'+locale);
    }
    await chat.command('Emulation.setDeviceMetricsOverride',{width:1180,height:770,deviceScaleFactor:1,mobile:false});
    await screenshot(chat,'rewind-staged-'+locale);
    // Session switch leaves pending reversible in its own session and preserves its staged draft.
    await chat.evaluate('localStorage.setItem("vera_active_session_id","other-fixture");window.dispatchEvent(new CustomEvent("vera-active-session-change",{detail:"other-fixture"}));true');
    await absent(chat,undo,'Another chat has no Cancel');
    await chat.evaluate('localStorage.setItem("vera_active_session_id","rewind-fixture");window.dispatchEvent(new CustomEvent("vera-active-session-change",{detail:"rewind-fixture"}));true');
    await stages(chat,edited);
    await click(chat,undo);
    await absent(chat,undo,'Cancel restores the conversation');
    await wait(chat,'document.querySelector(".vera-workspace-messages")?.textContent.includes("Lost followup") && document.querySelector('+q(composer+':enabled')+')?.value==="Current unsent draft"','Restores original suffix and previous unsent draft');
    assert.match(await text(chat,'.attachment-preview-wrap'),/prior\.txt/);
    await screenshot(chat,'rewind-cancelled-'+locale);
    assert.equal(await chat.evaluate('window.testAgent.cancels'),1);
    // Explicit user submission settles the staged edit, including the archived original attachment.
    await click(chat,row(3));await stages(chat,'Old text');await setValue(chat,composer,edited);
    await click(chat,'.composer-send');
    await wait(chat,'window.testAgent.actions.some(a=>a.type==="submit"&&a.text==='+q(edited)+'&&a.attachment_id==="e".repeat(32))','Explicit Send reuses original attachment');
    await absent(chat,undo,'Successful admission settles the staged rewind');
    await chat.evaluate('(()=>{const a=window.testAgent.actions.findLast(a=>a.type==="submit");window.testAgent.emit({type:"chat",session_id:"rewind-fixture",role:"user",message_id:12,task_id:a.task_id,text:a.text});window.testAgent.emit({type:"task_status",session_id:"rewind-fixture",task_id:a.task_id,state:"completed"});return true;})()');
    await wait(chat,'!!document.querySelector('+q(row(12))+')','New optimistic message reconciled to native ID');
}));

// Actual Rust IPC/SQLite/command submit; no real user profile or model.
test('Native staged edit: restore original branch on Cancel, explicit resubmit discards archived descendants', {timeout:100000},async()=>{
    const session='rewind-native',calls=[];
    const prior='Keep the first fact: 73.',target='Original request to replace.',suffix='Obsolete follow-up: 9999.';
    const server=http.createServer(async(req,res)=>{
        if(req.method==='GET'&&req.url==='/v1/models')return res.end(JSON.stringify({data:[{id:'rewind-mock'}]}));
        if(req.method!=='POST'||req.url!=='/v1/chat/completions')return res.writeHead(404).end();
        const body=[];for await(const chunk of req)body.push(chunk);
        const request=JSON.parse(Buffer.concat(body).toString());calls.push(request);
        res.writeHead(200,{'Content-Type':'text/event-stream; charset=utf-8'});
        res.end('data: '+JSON.stringify({choices:[{delta:{content:'New answer after rewind.'}}]})+'\n\ndata: [DONE]\n\n');
    });
    server.listen(0,'127.0.0.1');await once(server,'listening');
    const endpoint='http://127.0.0.1:'+server.address().port+'/v1';
    let app;
    try{
        app=await desktop('if(!localStorage.getItem("test.rewind.boot")){localStorage.setItem("test.rewind.boot","1");localStorage.setItem("vera_active_session_id",'+q(session)+');}',{
            args:['--rust-chat'],environment:d=>({VERA_RUST_CHAT_PROFILE:d,VERA_RUST_CHAT_URL:endpoint,VERA_RUST_CHAT_MODEL:'rewind-mock'}),
            seed:async d=>{
                const data=path.join(d,'Vera','data');await fs.mkdir(data,{recursive:true});
                await fs.writeFile(path.join(data,'config.json'),JSON.stringify({interface:{language:'en'},model:{use_external_server:true,external_api_url:endpoint,external_model:'rewind-mock',ctx_size:8192,max_tokens:128},audio:{voice_enabled:false},tts:{speak_responses:'off'}}));
                seedHistory(data,{id:session,title:'Native branch lab',messages:[
                    ['user',prior,{task_id:'seed-1'}],['assistant','Kept early reply.',{task_id:'seed-1'}],
                    ['user',target,{task_id:'seed-2'}],['assistant','Obsolete reply.',{task_id:'seed-2'}],
                    ['user',suffix,{task_id:'seed-3'}],['assistant','Obsolete later answer.',{task_id:'seed-3'}],
                ]});
            },
        });
        const chat=await app.view('chat');
        await wait(chat,'document.documentElement.lang==="en" && !!document.querySelector('+q(row(3))+')','Native messages ready');
        await setValue(chat,composer,'Before edit draft');
        await click(chat,row(3));await stages(chat,target);
        assert.equal(calls.length,0);
        await wait(chat,'document.querySelector(".vera-workspace-messages")?.textContent.includes("Keep the first fact: 73")','Earlier active branch hydrated');
        assert.doesNotMatch(await text(chat,'.vera-workspace-messages'),/Obsolete|Original request/);
        assert.ok(await noModal(chat));
        await click(chat,undo);await absent(chat,undo,'Native cancellation succeeded');
        await wait(chat,'document.querySelector(".vera-workspace-messages")?.textContent.includes("Obsolete follow-up") && document.querySelector('+q(composer+':enabled')+')?.value==="Before edit draft"','Native suffix plus original draft restored');
        await click(chat,row(3));await stages(chat,target);
        const replacement='Please use the corrected description for our chat.';
        await setValue(chat,composer,replacement);await click(chat,'.composer-send');
        await wait(chat,'document.querySelector(".vera-workspace-messages")?.textContent.includes("New answer after rewind.")','Explicit new turn answered');
        await absent(chat,undo,'Committed stage cannot be cancelled');
        assert.equal(calls.length,1);
        const sent=JSON.stringify(calls[0].messages);
        assert.ok(sent.includes(prior));assert.ok(sent.includes(replacement));assert.ok(!sent.includes(suffix)&&!sent.includes(target)&&!sent.includes('Obsolete reply.'));
        await wait(chat,'[...document.querySelectorAll(".has-rewind-actions")].some(row=>row.textContent.includes('+q(replacement)+'))','New native user message available immediately');
    }finally{if(app)await app.stop();server.closeAllConnections();await new Promise(r=>server.close(r));}
});

test('Native staged code rewind: one-click restore, cancel restores changed bytes, restart and conflicts are safe', {timeout:140000},async()=>{
    const initial='export const VERSION = 1;\n',changed='export const VERSION = 2;\n',manual='export const VERSION = 999;\n';
    const calls=[];
    const server=http.createServer(async(req,res)=>{
        if(req.method==='GET'&&req.url==='/v1/models') return res.end(JSON.stringify({data:[{id:'rewind-code'}]}));
        if(req.method!=='POST'||req.url!=='/v1/chat/completions')return res.writeHead(404).end();
        const body=[];for await(const chunk of req)body.push(chunk);
        const request=JSON.parse(Buffer.concat(body).toString());calls.push(request);
        const performed=request.messages.some(m=>m.tool_calls?.some(call=>call.function?.name==='project_write'));
        res.writeHead(200,{'Content-Type':'text/event-stream; charset=utf-8'});
        if(!performed&&request.tools?.some(t=>t.function?.name==='project_write')){
            const args=JSON.stringify({path:'version.js',old:'VERSION = 1',content:'VERSION = 2'});
            res.write('data: '+JSON.stringify({choices:[{delta:{tool_calls:[{index:0,id:'snapshot-test-'+calls.length,type:'function',function:{name:'project_write',arguments:args}}]}}]})+'\n\n');
            res.end('data: '+JSON.stringify({choices:[{delta:{},finish_reason:'tool_calls'}]})+'\n\ndata: [DONE]\n\n');
        }else res.end('data: '+JSON.stringify({choices:[{delta:{content:'Tracked version update complete.'}}]})+'\n\ndata: [DONE]\n\n');
    });
    server.listen(0,'127.0.0.1');await once(server,'listening');
    const endpoint='http://127.0.0.1:'+server.address().port+'/v1';
    const directory=await createSmokeDirectory('vera-stage-');
    const root=path.join(directory,'code'),file=path.join(root,'version.js');
    const options={directory,args:['--rust-chat'],environment:d=>({VERA_RUST_CHAT_PROFILE:d,VERA_RUST_CHAT_URL:endpoint,VERA_RUST_CHAT_MODEL:'rewind-code'})};
    const prompt='Edit version.js in the workspace: replace VERSION = 1 with VERSION = 2.';
    let app;
    try{
        app=await desktop('',{...options,seed:async d=>{
            const data=path.join(d,'Vera','data');
            await fs.mkdir(root);await fs.writeFile(file,initial);await fs.mkdir(data,{recursive:true});
            await fs.writeFile(path.join(data,'config.json'),JSON.stringify({interface:{language:'en'},model:{use_external_server:true,external_api_url:endpoint,external_model:'rewind-code',ctx_size:8192,max_tokens:128},audio:{voice_enabled:false},tts:{speak_responses:'off'}}));
        }});
        let chat=await app.view('chat');
        await wait(chat,'document.documentElement.lang==="en" && !!document.querySelector('+q(composer+':enabled')+')','Native composer ready');
        await chat.evaluate('(async()=>{const p=await window.veraDesktop.invoke("workspace-confirm-folder",'+q(root)+');localStorage.setItem("vera_workspace_directory",p);window.dispatchEvent(new Event("vera-workspace-directory-changed"));return true;})()');
        await setValue(chat,composer,prompt);await click(chat,'.composer-send');
        const action='.has-rewind-actions .message-edit-button';
        await until(async()=>await fs.readFile(file,'utf8')===changed&&await chat.evaluate('!!document.querySelector('+q(action)+')'),'Tracked code change and completed turn',25000);
        const sessionId=await chat.evaluate('localStorage.getItem("vera_active_session_id")');
        // One click reverts the real file without a dialog; no extra inference occurs.
        await chat.evaluate('document.querySelector('+q(action)+').focus();true');await screenshot(chat,'rewind-code-before');
        const count=calls.length;
        await click(chat,action);await stages(chat,prompt);
        assert.equal(await fs.readFile(file,'utf8'),initial);assert.ok(await noModal(chat));assert.equal(calls.length,count);
        const firstStage=await chat.evaluate('(()=>{const main=document.querySelector(".vera-workspace-main"),r=document.querySelector(".vera-workspace-composer").getBoundingClientRect();return {welcome:main.classList.contains("is-welcome"),title:main.querySelector(".conversation-title strong")?.textContent,bottom:innerHeight-r.bottom};})()');
        assert.equal(firstStage.welcome,false,'Rewinding first turn stays in the same conversation, not welcome layout');
        assert.notEqual(firstStage.title,'New session');
        assert.ok(firstStage.bottom<125,JSON.stringify(firstStage));
        await screenshot(chat,'rewind-code-staged');
        await click(chat,undo);await absent(chat,undo,'Cancel restored files');
        await wait(chat,'document.querySelector(".vera-workspace-messages")?.textContent.includes("Tracked version update complete")','Exact original dialogue restored');
        assert.equal(await fs.readFile(file,'utf8'),changed);await screenshot(chat,'rewind-code-cancelled');
        // Conflict before stage is an atomic refusal: never discard chat or change a manual edit.
        await fs.writeFile(file,manual);await click(chat,action);
        await wait(chat,'!!document.querySelector(".rewind-inline-error")','Manual pre-stage conflict');
        assert.equal(await fs.readFile(file,'utf8'),manual);assert.match(await text(chat,'.vera-workspace-messages'),/Tracked version update complete/);assert.ok(await chat.evaluate('!document.querySelector('+q(undo)+')'));
        await screenshot(chat,'rewind-code-conflict');
        await fs.writeFile(file,changed);await click(chat,action);await stages(chat,prompt);
        // A restart reloads the durable pending token and original text.
        const active=await chat.evaluate('localStorage.getItem("vera_active_session_id")||'+q(sessionId));assert.ok(active);
        await app.stop();app=null;
        app=await desktop('localStorage.setItem("vera_active_session_id",'+q(active)+');',options);
        chat=await app.view('chat');await stages(chat,prompt);
        assert.equal(await fs.readFile(file,'utf8'),initial);
        // Changing the selected workspace must not silently commit a pending rewind.
        const other=path.join(directory,'other');await fs.mkdir(other);
        await chat.evaluate('(async()=>{const p=await window.veraDesktop.invoke("workspace-confirm-folder",'+q(other)+');localStorage.setItem("vera_workspace_directory",p);window.dispatchEvent(new Event("vera-workspace-directory-changed"));return true;})()');
        await wait(chat,'document.querySelector(".rewind-inline-error")?.textContent.includes("another workspace") && document.querySelector('+q(composer)+')?.disabled && !!document.querySelector('+q(undo)+')','Cancel stays available for original workspace; sending is blocked');
        // A new manual edit after stage blocks cancellation, preserving the new edit and pending branch.
        await fs.writeFile(file,manual);await click(chat,undo);
        await wait(chat,'document.querySelector(".rewind-inline-error")?.textContent.includes("Cannot undo: files changed after rewind") && !!document.querySelector('+q(undo+':enabled')+')','Post-stage conflict completed; original pending rewind remains reversible');
        assert.equal(await fs.readFile(file,'utf8'),manual);assert.doesNotMatch(await text(chat,'.vera-workspace-messages'),/Tracked version update complete/);
        await fs.writeFile(file,initial);await click(chat,undo);await absent(chat,undo,'Cancel retry restores exact files');
        await wait(chat,'document.querySelector(".vera-workspace-messages")?.textContent.includes("Tracked version update complete")','Chat restored after restart and conflict');
        assert.equal(await fs.readFile(file,'utf8'),changed);assert.equal(calls.length,count);
    }finally{if(app)await app.stop();server.closeAllConnections();await new Promise(r=>server.close(r));}
});
