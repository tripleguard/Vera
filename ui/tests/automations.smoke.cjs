// Real renderer + native Rust IPC, HTTP only to loopback fixtures, disposable profile.
const test=require('node:test'), assert=require('node:assert/strict'),http=require('node:http'),path=require('node:path');
const fs=require('node:fs/promises'),{once}=require('node:events');
const {desktop,until,createSmokeDirectory}=require('./webview2.cjs');
const box='.vera-workspace-composer input[role="combobox"]';
const when=(d,h,m,s=0)=>new Date(2026,2,d,h,m,s);
async function send(chat,text,needle){
    await until(()=>chat.evaluate("!!document.querySelector("+JSON.stringify(box+':enabled')+")"),'composer ready');
    await chat.evaluate("(function(){const i=document.querySelector("+JSON.stringify(box)+");Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(i,"+JSON.stringify(text)+");i.dispatchEvent(new Event('input',{bubbles:true}));})()");
    await until(()=>chat.evaluate("document.querySelector("+JSON.stringify(box)+").value==="+JSON.stringify(text)),'input set');
    await chat.evaluate('document.querySelector('+JSON.stringify(box)+').form.requestSubmit()');
    await until(()=>chat.evaluate("document.querySelector('.vera-workspace-messages')?.textContent.includes("+JSON.stringify(needle)+")"),'chat reply: '+needle);
}
const pcall=(chat,action)=>chat.evaluate("window.__TAURI_INTERNALS__.invoke('agent_profile',{action:"+JSON.stringify(action)+"})");
test('Daily chat automations: clarification, sourced digests and missed launch consent survive a full restart',{timeout:150000},async t=>{
    const dir=await createSmokeDirectory('vera-automation-'), profile=path.join(dir,'Vera','data');
    await fs.mkdir(path.join(profile,'fixture-apps'),{recursive:true});
    await fs.writeFile(path.join(profile,'fixture-apps','Dota 2.url'),'[InternetShortcut]\r\nURL=steam://rungameid/570\r\n');
    let now=when(10,8,29,30), phase=1, attempts=0, httpReads=0;
    async function setTime(d){now=d;await fs.writeFile(path.join(profile,'fixture-automation-clock.txt'),d.toISOString())}
    await setTime(now);
    const date=(hours)=>new Date(when(10,8,30).getTime()-3600000*hours).toUTCString();
    const item=(t,host,slug,h,summary,cat='')=>'<item><title>'+t+'</title><link>https://'+host+'/'+slug+'</link>'+(h===null?'':'<pubDate>'+date(h)+'</pubDate>')+'<category>'+cat+'</category><description>'+summary+'</description></item>';
    const same='Разработчики выпустили новую версию открытой платформы для серверов';
    const server=http.createServer((req,res)=>{
        if(req.url==='/v1/models') return res.end(JSON.stringify({data:[{id:'fixture'}]}));
        if(req.url==='/v1/chat/completions'){attempts++;return res.writeHead(500).end('deterministic routes should not invoke inference')}
        let entries='';{
            if(req.url.startsWith('/lenta.ru/')){entries=item('В городе открылся исторический музей','lenta.ru','news/museum',1,'Экспозиция открыта для посетителей.')+item(same,'lenta.ru','news/software?utm_source=old',2,'Доступен выпуск платформы.')+item('Статья старше 72 часов','lenta.ru','news/old',73,'старая')+item('Пока не опубликовано','lenta.ru','news/future',-100,'из будущего')+item('Дата не указана','lenta.ru','news/unknown',null,'без даты');if(phase>1)entries+=item('В городе заработала новая трамвайная линия','lenta.ru','news/tram',-20,'Движение открыто.');}
            else if(req.url.startsWith('/3dnews.ru/')){entries=item('Новый процессор для ноутбуков вышел в продажу','3dnews.ru','mobile/chips?utm_source=X',1,'Продажи начались.')+item(same,'3dnews.ru','software/release',2,'Повтор с другим URL.')+item('Команда выиграла футбольный матч','3dnews.ru','sports/match',1,'Совсем другая тема.')+item('Старое обновление Linux','3dnews.ru','soft/old',82,'давно');}
            else if(!req.url.startsWith('/www.interfax.ru/')&&!req.url.startsWith('/www.cnews.ru/')) return res.writeHead(404).end();
        }httpReads++;res.writeHead(200,{'Content-Type':'application/rss+xml; charset=utf-8'}).end('<?xml version="1.0"?><rss version="2.0"><channel>'+entries+'</channel></rss>');
    });
    server.listen(0,'127.0.0.1');await once(server,'listening');const origin='http://127.0.0.1:'+server.address().port;
    await fs.writeFile(path.join(profile,'config.json'),JSON.stringify({model:{use_external_server:true,external_api_url:origin+'/v1',external_model:'fixture'},audio:{voice_enabled:false},tts:{speak_responses:'off'}}));
    let app,chat;
    const run=async()=>{app=await desktop('window.__veraTestRenderer=true;', {directory:dir,args:['--rust-chat'],environment:root=>({VERA_RUST_CHAT_PROFILE:root,VERA_RUST_CHAT_URL:origin+'/v1',VERA_RUST_CHAT_MODEL:'fixture',VERA_SMOKE_WEB_FIXTURE:origin,VERA_SMOKE_SYSTEM_FIXTURE:'1'})});chat=await app.view('chat');await until(()=>chat.evaluate('!!document.querySelector('+JSON.stringify(box+':enabled')+')'),'native chat ready')};
    const tasks=()=>pcall(chat,{type:'heartbeat'}),refresh=async()=>pcall(chat,{type:'save_heartbeat',tasks:await tasks()});
    const by=(tasks,topic)=>tasks.find(t=>t.routine?.topic===topic||t.routine?.app===topic);
    const click=async name=>chat.evaluate("document.querySelector('[data-testid=\"automation-"+name+"\"]').click()");
    const read=async match=>until(()=>chat.evaluate("document.querySelector('[data-testid=\"automation-inbox\"]')?.innerText.includes("+JSON.stringify(match)+")"),'inbox: '+match);
    try {
        await run();await send(chat,'Каждое утро выдавай сводку новостей','В какое время каждый день');
        assert.equal((await tasks()).length,0);
        await send(chat,'08:30','2026-03-10 08:30');assert.equal(by(await tasks(),'general').time,'08:30');
        await send(chat,'каждый день в 08:30 присылай мне новости по теме ИТ','ИТ-новости');
        await send(chat,'запускай доту каждый день','В какое время каждый день');
        // Wait for this assistant reply, not the identical clarification from the first request.
        await until(()=>chat.evaluate("(document.querySelector('.vera-workspace-messages')?.innerText.match(/В какое время каждый день/g)||[]).length>=2"),'second clarification in the chat');
        await send(chat,'в 5 вечера','2026-03-10 17:00');assert.equal(by(await tasks(),'Dota 2').time,'17:00');
        assert.equal(attempts,0);assert.equal((await tasks()).length,3);
        await setTime(when(10,8,30));await refresh();
        await until(async()=>by(await tasks(),'tech')?.run_count===1,'first native digests');
        const first=await tasks(),general=by(first,'general'),tech=by(first,'tech');
        assert.match(general.last_result,/исторический музей/);assert.match(general.last_result,/https:\/\/lenta\.ru\/news\/museum/);assert.match(general.last_result,/UTC/);
        assert.doesNotMatch(general.last_result,/старше|Пока не опубликовано|Дата не указана|utm_/);
        assert.match(tech.last_result,/процессор/);assert.doesNotMatch(tech.last_result,/футбольный|открытой платформы|Старое|utm_/);
        await read('Источник');assert.ok(await chat.evaluate("!!document.querySelector('[data-testid=\"automation-result\"] a[href^=\"https://\"]')"));
        assert.deepEqual([general.run_count,tech.run_count,by(first,'Dota 2').run_count],[1,1,0]);
        await app.stop();await setTime(when(10,18,4));await run();await read('Пропущен запуск: Запуск Dota 2');
        assert.equal(by(await tasks(),'Dota 2').run_count,0);await click('skip');
        await until(async()=>by(await tasks(),'Dota 2').last_status==='skipped','skip recorded');
        await app.stop();phase=2;await setTime(when(11,17,5));await run();await read('Пропущен запуск: Запуск Dota 2');
        const missed=by(await tasks(),'Dota 2');assert.equal(missed.run_count,0);await click('run');
        await until(async()=>by(await tasks(),'Dota 2').run_count===1,'approved fixture launch');
        assert.match(by(await tasks(),'Dota 2').last_result,/Fixture: Steam launch request for Dota 2/);
        await assert.rejects(pcall(chat,{type:'resolve_automation',id:missed.id,slot:missed.pending_slot,run:true}));
        for(let i=0;i<2;i++){
            await until(()=>chat.evaluate("!!document.querySelector('[data-testid=\"automation-run\"]:enabled')"),'next missed digest');
            await click('run');
            await until(async()=> (await tasks()).filter(t=>t.routine?.kind==='news'&&t.run_count===2).length===i+1,'resolved digest '+i);
        }
        let next=await tasks();assert.match(by(next,'general').last_result,/трамвайная линия/);assert.doesNotMatch(by(next,'general').last_result,/исторический музей|открытой платформы/);
        assert.match(by(next,'tech').last_result,/Новых материалов по теме/);assert.doesNotMatch(by(next,'tech').last_result,/процессор/);
        await app.stop();await setTime(when(12,16,59,45));await run();assert.equal(by(await tasks(),'Dota 2').run_count,1);
        await setTime(when(12,17,0,3));await refresh();await until(async()=>by(await tasks(),'Dota 2').run_count===2,'next regular launch runs once');
        await refresh();assert.equal(by(await tasks(),'Dota 2').run_count,2);assert.equal(attempts,0);assert.ok(httpReads>=8);
        await pcall(chat,{type:'set_language',language:'en'});
        await send(chat,'Every morning give me an IT news roundup','What time every day?');
        await send(chat,'7:45 AM','07:45');const enJob=(await tasks()).find(task=>task.routine?.english && task.routine?.topic==='tech');
        assert.equal(enJob.time,'07:45');assert.equal(attempts,0);
        t.diagnostic('Native RU+EN chat, daily 08:30 news and 17:00 launch: 0 model calls. RSS fresh/topic/links/cross-feed and next-day dedup, skip/approve, next on-time run checked across 3 restarts. No real Dota or user profile.');
    } finally {if(app)await app.stop();server.closeAllConnections();server.close();}
});
