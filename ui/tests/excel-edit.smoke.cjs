const test = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');
const fs = require('node:fs/promises');
const http = require('node:http');
const os = require('node:os');
const { once } = require('node:events');
const { execFileSync } = require('node:child_process');
const { desktop, until, createSmokeDirectory } = require('./webview2.cjs');
const { readMessages } = require('./profile-fixture.cjs');
const { book: fixtureBook, editFixture } = require('./office-preview-fixtures.cjs');
const q=JSON.stringify, dataPath=d=>path.join(d,'Vera','data');
const file=path.basename('QA.xlsx'), tab='Weather', tab2='Сводка', tab3='Results';
const values=[[7,'North'],[9,'South']];
const operations=[
  {prompt:'Создай Excel-книгу QA.xlsx с листами Weather и Сводка. На Weather в A1:B2 запиши 7, North; 9, South. На Сводка в A1 запиши слово Base, а в B1 строку =1+2 как обычный текст. Пришли файл.',args:{mode:'create',path:file,changes:[{sheet:tab,start:'A1',values},{sheet:tab2,start:'A1',values:[['Base','=1+2']]}]}},
  {prompt:'В QA.xlsx замени B2 листа Weather на East. В том же листе добавь строку 12, West. Создай лист Results, в A1:A3 числа 7, 9, 12, в B1 формула SUM(A1:A3). Сохрани и пришли обновлённый файл.',args:{mode:'edit',path:file,changes:[{sheet:tab,start:'B2',values:[['East']]},{sheet:tab,start:'append',values:[[12,'West']]},{sheet:tab3,add_sheet:true,start:'A1',values:[[7],[9],[12]]},{sheet:tab3,start:'B1',values:[[{formula:'SUM(A1:A3)'}]]}]}},
  {prompt:'Покажи содержимое книги QA.xlsx и названия её листов.',args:{mode:'inspect',path:file}},
  {prompt:'В QA.xlsx запиши Now в Сводка A1, затем записывай диапазон на несуществующий лист Missing.',args:{mode:'edit',path:file,changes:[{sheet:tab2,start:'A1',values:[['Now']]},{sheet:'Missing',start:'A1',values:[[9]]}]}},
  {prompt:'Исправь ячейку A1 книги Outside.xlsx.',args:{mode:'edit',path:'../Outside.xlsx',changes:[{sheet:tab,start:'A1',values:[['Wrong']]}]}},
  {prompt:'В Broken.xlsx на листе Weather замени A1 на Test.',args:{mode:'edit',path:'Broken.xlsx',changes:[{sheet:tab,start:'A1',values:[['Wrong']]}]}},
];
function tool(response, args, index) {
    response.writeHead(200,{'Content-Type':'text/event-stream; charset=utf-8'});
    const send=choice=>response.write('data: '+JSON.stringify({choices:[choice]})+'\n\n');
    send({delta:{tool_calls:[{index:0,id:'office-'+index,type:'function',function:{name:'excel_workbook',arguments:JSON.stringify(args)}}]}});
    send({delta:{},finish_reason:'tool_calls'});
    response.end('data: [DONE]\n\n');
}
async function provider() {
    const calls=[];
    let next=[];
    const server=http.createServer(async(req,res)=>{
        if(req.method==='GET' && req.url==='/v1/models') return res.end(JSON.stringify({data:[{id:'fixture'}]}));
        if(req.method!=='POST' || req.url!=='/v1/chat/completions')return res.writeHead(404).end();
        const chunks=[];for await(const chunk of req)chunks.push(chunk);
        const payload=JSON.parse(Buffer.concat(chunks).toString('utf8'));
        calls.push(payload);
        if(next.length){const item=next.shift();item.check?.(payload);return tool(res,item.args,calls.length);}
        res.writeHead(200,{'Content-Type':'text/event-stream; charset=utf-8'});
        res.end('data: {"choices":[{"delta":{"content":"The requested tool call was rejected."},"finish_reason":"stop"}]}\n\ndata: [DONE]\n\n');
    });
    server.listen(0,'127.0.0.1');await once(server,'listening');
    return {calls,endpoint:'http://127.0.0.1:'+server.address().port+'/v1',prepare(args){next=[{args}]},prepareSequence(items){next=items.slice()},async close(){server.closeAllConnections();await new Promise(r=>server.close(r));}};
}
async function start(directory,root,model,fileEndpoint) {
    await fs.mkdir(root,{recursive:true});
    const data=dataPath(directory);await fs.mkdir(data,{recursive:true});
    if(model && process.env.VERA_EXCEL_QA_RUNTIME){
        // Reuse a known installed runtime in the isolated QA profile; never modify its source.
        await fs.cp(path.resolve(process.env.VERA_EXCEL_QA_RUNTIME),path.join(data,'llama-runtime'),{recursive:true,filter:s=>path.basename(s)!=='selection.lock'});
    }
    await fs.writeFile(path.join(data,'config.json'),JSON.stringify({
        model:model?{path:model,ctx_size:8192,server_port:0,vision_support:'disabled',threads:6,threads_batch:6,max_tokens:Number(process.env.VERA_EXCEL_QA_MAX_TOKENS||0),temperature:0.1,seed:42}:{use_external_server:true,external_api_url:fileEndpoint,external_model:'fixture'},
        audio:{voice_enabled:false,wake_enabled:false},tts:{speak_responses:'off'}}));
    const app=await desktop('window.__veraTestRenderer=true;',{directory,args:['--rust-chat'],environment:d=>({VERA_RUST_CHAT_PROFILE:d,...(fileEndpoint?{VERA_RUST_CHAT_URL:fileEndpoint,VERA_RUST_CHAT_MODEL:'fixture'}:{})})});
    try {
    const chat=await app.view('chat');
    await until(()=>chat.evaluate("!!document.querySelector('.vera-workspace-composer-input:enabled')"),'Composer loaded',150000);
    await chat.evaluate('localStorage.setItem("vera_workspace_directory",'+q(root)+');window.dispatchEvent(new Event("vera-workspace-directory-changed"));true');
    return {app,chat};} catch(error){await app.stop();throw error;}
}
async function ask(chat,d,prompt,timeout=90000) {
    const input='.vera-workspace-composer-input';
    const rows=()=>readMessages(dataPath(d));
    const last=rows().at(-1)?.id||0;
    const failState=()=>chat.evaluate(String.raw`document.querySelector(".vera-workspace-messages")?.textContent?.match(/Задача завершилась с ошибкой[^\n]*|Task failed[^\n]*/g)||[]`);
    const previousErrorCount=(await failState()).length;
    await chat.evaluate('(()=>{const e=document.querySelector('+q(input)+');e.focus();Object.getOwnPropertyDescriptor(Object.getPrototypeOf(e),"value").set.call(e,'+q(prompt)+');e.dispatchEvent(new Event("input",{bubbles:true}));})()');
    await until(()=>chat.evaluate('document.querySelector('+q(input)+')?.value==='+q(prompt)),'Input settled');
    await chat.evaluate('document.querySelector('+q(input)+').form.requestSubmit()');
    try {
                const response=await until(async()=>{const r=rows().filter(r=>r.role==='assistant'&&r.id>last).at(-1);if(r)return r;const errors=await failState();return errors.length>previousErrorCount?{content:errors.at(-1),metadata_json:'{}'}:false;},'Assistant saved its answer or reported a terminal error',timeout);
        return {answer:response.content,meta:JSON.parse(response.metadata_json||'{}'),id:response.id};
    } catch (e) {throw Error(e.message+' '+await chat.evaluate('document.querySelector(".vera-workspace-messages")?.textContent'));}
}
async function preview(chat, file, sheet, texts) {
    await until(()=>chat.evaluate('[...document.querySelectorAll(".message-generated-file")].some(e=>e.title==='+q(file)+')'),'File card');
    await chat.evaluate('[...document.querySelectorAll(".message-generated-file")].findLast(e=>e.title==='+q(file)+').click()');
    await until(()=>chat.evaluate('!!document.querySelector(".office-sheet table")'),'Workbook preview');
    await chat.evaluate('[...document.querySelectorAll(".office-workbook [role=tab]")].find(t=>t.textContent==='+q(sheet)+').click()');
    for(const text of texts)await until(()=>chat.evaluate('document.querySelector(".office-sheet table")?.textContent.includes('+q(text)+')'),'Preview text: '+text);
    await chat.evaluate('document.querySelector(".office-preview-back").click()');
}
function part(book,entry){return execFileSync('tar.exe',['-xOf',book,entry],{encoding:'utf8',windowsHide:true,timeout:5000});}
async function sheets(chat,book) {
    const list=execFileSync('tar.exe',['-tf',book],{encoding:'utf8',windowsHide:true,timeout:5000});
    const get=entry=>part(book,entry);
    const files=[...list.split(/\r?\n/).filter(s=>/^xl\/worksheets\/[^/]+\.xml$/.test(s)), 'xl/workbook.xml','xl/_rels/workbook.xml.rels'];
    if(list.includes('xl/sharedStrings.xml'))files.push('xl/sharedStrings.xml');
    const parts=Object.fromEntries(files.map(x=>[x,get(x)]));
    return chat.evaluate(`(()=>{
      const docs=Object.fromEntries(Object.entries(${q(parts)}).map(([k,v])=>[k,new DOMParser().parseFromString(v,'application/xml')]));
      const find=(doc,tag)=>[...doc.getElementsByTagNameNS('*',tag)];
      const root=docs['xl/workbook.xml'], rels=docs['xl/_rels/workbook.xml.rels'];
      const targets=new Map(find(rels,'Relationship').map(e=>[e.getAttribute('Id'),e.getAttribute('Target')]));
      const strings=(docs['xl/sharedStrings.xml']?find(docs['xl/sharedStrings.xml'],'si'):[]).map(si=>find(si,'t').map(t=>t.textContent).join(''));
      return Object.fromEntries(find(root,'sheet').map(s=>{
        let target=targets.get([...s.attributes].find(a=>a.localName==='id').value); if(target.startsWith('/'))target=target.slice(1); else target='xl/'+target;
        const cells=find(docs[target],'c').map(c=>{const type=c.getAttribute('t'),v=find(c,'v')[0]?.textContent;const f=find(c,'f')[0]?.textContent;
           const result=f?{formula:f,cached:v??null}:type==='inlineStr'?find(c,'t').map(t=>t.textContent).join(''):type==='s'?strings[Number(v)]:type==='b'?v==='1':v===undefined?null:Number(v);
           return [c.getAttribute('r'),result];});
        return [s.getAttribute('name'),Object.fromEntries(cells)];
      }));
    })()`);
}
const ok=r=>r.meta.tool_receipts?.some(x=>x.name==='excel_workbook'&&x.outcome==='ok');
function attachment(r,book) {assert.equal(path.resolve(r.meta.generated_file?.path||''),book,'created/edited file attached to chat');}
async function verify(c,b,stage) {
    const data=await sheets(c,b);assert.equal(data[tab].A1,7);assert.equal(data[tab].A2,9);assert.equal(data[tab].B1,'North');assert.equal(data[tab2].A1,'Base');assert.equal(data[tab2].B1,'=1+2');
    if(stage==='create'){assert.equal(data[tab].B2,'South');assert.deepEqual(Object.keys(data),[tab,tab2]);}
    else {assert.equal(data[tab].B2,'East');assert.equal(data[tab].A3,12);assert.equal(data[tab].B3,'West');assert.equal(data[tab3].B1.formula,'SUM(A1:A3)');assert.ok(data[tab3].B1.cached===null || data[tab3].B1.cached==='','No evaluation during Vera transaction');}
    return data;
}
const pause=ms=>new Promise(r=>setTimeout(r,ms));
test('Excel create, edit, inspect, scoped atomic writes and actual preview through native chat',{timeout:140000},async(t)=>{
    const dir=await createSmokeDirectory('excel-edit-'), root=path.join(dir,'project'), b=path.join(root,file);
    const endpoint=await provider(); let app,chat;
    try {
      ({app,chat}=await start(dir,root,undefined,endpoint.endpoint));
      await fs.writeFile(path.join(dir,'Outside.xlsx'),fixtureBook());
      await fs.writeFile(path.join(root,'Broken.xlsx'),'broken document');
      const outside=await fs.readFile(path.join(dir,'Outside.xlsx'));
      const inside=editFixture();await fs.writeFile(path.join(root,'Outside.xlsx'),inside);
      const run=async(i)=>{
        const {prompt,args}=operations[i];endpoint.prepare(args);const before=endpoint.calls.length,time=performance.now();
        const r=await ask(chat,dir,prompt);t.diagnostic(JSON.stringify({stage:i,ms:Math.round(performance.now()-time),calls:endpoint.calls.length-before,answer:r.answer,receipts:r.meta.tool_receipts}));
        if(i===0||i===1){
          const defs=endpoint.calls[before].tools;assert.deepEqual(defs.map(x=>x.function.name),['excel_workbook']);
          const p=defs[0].function.parameters;assert.deepEqual(p.properties.mode.enum,[args.mode]);assert.deepEqual(p.properties.path.enum,[args.path]);assert.ok(p.required.includes('changes'));
        }
        return {r,calls:endpoint.calls.length-before};
      };
      const a=await run(0);assert.ok(ok(a.r));assert.equal(a.calls,1);attachment(a.r,b);await verify(chat,b,'create');await preview(chat,b,tab,['North','South']);
      const e=await run(1);assert.ok(ok(e.r));assert.equal(e.calls,1);attachment(e.r,b);await verify(chat,b,'edit');await preview(chat,b,tab,['East','West']);await preview(chat,b,tab3,['SUM','12']);
      // A file produced by a different application: update one cell, preserve styles and the second worksheet literally.
      const existing=path.join(root,'Existing.xlsx');await fs.writeFile(existing,editFixture());
      const untouched=part(existing,'xl/worksheets/sheet2.xml'),styles=part(existing,'xl/styles.xml'),ext=part(existing,'customXml/item1.xml');
      endpoint.prepare({mode:'edit',path:'Existing.xlsx',changes:[{sheet:'Weather',start:'B1',values:[['Revised'],['007']]}]});
      const change=await ask(chat,dir,'В Existing.xlsx на листе Weather исправь B1 на Revised и запиши в B2 текстовый код 007.');
      assert.ok(ok(change),change.answer);attachment(change,existing);
      assert.equal(part(existing,'xl/worksheets/sheet2.xml'),untouched,'Unrelated sheet bytes preserved');assert.equal(part(existing,'xl/styles.xml'),styles,'Styles part bytes preserved');
      assert.equal(part(existing,'customXml/item1.xml'),ext,'Application-specific XML part preserved');
      const modified=await sheets(chat,existing);assert.equal(modified.Weather.A1,123.45);assert.equal(modified.Weather.B1,'Revised');assert.equal(modified.Weather.B2,'007');assert.equal(modified.Weather.C1.formula,'A1*2');
      const xml=part(existing,'xl/worksheets/sheet1.xml');assert.match(xml,/<c[^>]+r="A1"[^>]+s="1"|<c[^>]+s="1"[^>]+r="A1"/);
      const stable=await fs.readFile(b);
      const i=await run(2);assert.ok(ok(i.r));assert.equal(i.calls,0);assert.equal(i.r.meta.generated_file,undefined);assert.deepEqual(await fs.readFile(b),stable);
      for(const x of [3,4,5]){const e=await run(x);assert.ok(!ok(e.r));assert.ok(!e.r.meta.generated_file);if(x===5){assert.equal(e.calls,0);assert.match(e.r.answer,/некорректная|invalid/i);}if(x===4){assert.equal(e.calls,1,'Traversal is a terminal scope rejection, not a basis for a repair request');assert.equal(e.r.meta.tool_receipts?.length||0,0,'Preflight refusal did not execute a workbook tool');assert.match(e.r.answer,/Путь не разрешён|path is not permitted/i);assert.doesNotMatch(e.r.answer,/\.\.\//);}assert.deepEqual(await fs.readFile(b),stable);}
      assert.deepEqual(await fs.readFile(path.join(root,'Outside.xlsx')),inside);assert.deepEqual(await fs.readFile(path.join(dir,'Outside.xlsx')),outside);assert.equal(await fs.readFile(path.join(root,'Broken.xlsx'),'utf8'),'broken document');
      // Restarting the chat session must only reload metadata, not repeat the successful edit.
      const linked=path.join(root,'Linked.xlsx');await fs.writeFile(linked,fixtureBook());const linkBytes=await fs.readFile(linked);
      endpoint.prepare({mode:'edit',path:'Linked.xlsx',changes:[{sheet:'Weather',start:'B1',values:[['Revised']]}]});
      const rejected=await ask(chat,dir,'В Linked.xlsx измени B1 листа Weather.');assert.ok(!ok(rejected));assert.deepEqual(await fs.readFile(linked),linkBytes);
      const count=endpoint.calls.length;await chat.command('Page.reload',{ignoreCache:true});await pause(1000);
      assert.equal(endpoint.calls.length,count);assert.deepEqual(await fs.readFile(b),stable);
      if(process.env.VERA_EXCEL_QA_OUTPUT){await fs.mkdir(process.env.VERA_EXCEL_QA_OUTPUT,{recursive:true});await fs.copyFile(b,path.join(process.env.VERA_EXCEL_QA_OUTPUT,file));}
    } finally {await app?.stop();await endpoint.close();}
});
test('Excel retries one atomic validation failure without changing the workbook before repair',{timeout:100000},async t=>{
    const dir=await createSmokeDirectory('excel-retry-'),root=path.join(dir,'project'), b=path.join(root,'Retry.xlsx');
    const endpoint=await provider();let app,chat;
    try {
      ({app,chat}=await start(dir,root,undefined,endpoint.endpoint));
      const original=editFixture();await fs.writeFile(b,original);
      // Same transaction, including append. The failed first attempt must
      // commit nothing and the corrected attempt must append exactly once.
      const bad={mode:'edit',path:'Retry.xlsx',changes:[
        {sheet:'Weather',start:'append',values:[[88,'Retry sentinel']]},
        {sheet:'NewData',start:'A1',values:[[71]]}
      ]};
      const good=structuredClone(bad);good.changes[1].add_sheet=true;
      let retryObservation;
      endpoint.prepareSequence([{args:bad},{args:good,check(payload){
        retryObservation={before:require('node:fs').readFileSync(b),payload};
      }}]);
      const initial=endpoint.calls.length;
      const result=await ask(chat,dir,'В Retry.xlsx добавь строку 88, Retry sentinel на лист Weather и создай лист NewData со значением 71 в A1.');
      assert.ok(ok(result),result.answer);
      assert.equal(endpoint.calls.length-initial,2);
      assert.deepEqual(retryObservation.before,original);
      assert.equal(retryObservation.payload.tool_choice,'required');
      assert.match(JSON.stringify(retryObservation.payload.messages.filter(m=>m.role==='tool')),/missing_sheet/);
      assert.deepEqual(retryObservation.payload.tools[0].function.parameters.properties.path.enum,['Retry.xlsx']);
      assert.deepEqual(result.meta.tool_receipts.map(x=>[x.outcome,x.error_code??null]),[['error','missing_sheet'],['ok',null]]);
      attachment(result,b);
      const cells=await sheets(chat,b);assert.equal(cells.NewData.A1,71);
      assert.equal(Object.values(cells.Weather).filter(v=>v==='Retry sentinel').length,1);
      const saved=await fs.readFile(b);
      // Correctable invalid shape twice is terminal: no third attempt or commit.
      const badShape={mode:'edit',path:'Retry.xlsx',changes:[{sheet:'Weather',start:'A1:A3',values:[[1,2]]}]};
      const badAgain={mode:'edit',path:'Retry.xlsx',changes:[{sheet:'Weather',start:'A1:A3',values:[[1,2,3]]}]};
      endpoint.prepareSequence([{args:badShape},{args:badAgain},{args:good}]);
      const calls=endpoint.calls.length;
      const fail=await ask(chat,dir,'В Retry.xlsx исправь диапазон A1:A3 листа Weather.');
      assert.ok(!ok(fail));assert.equal(endpoint.calls.length-calls,2);assert.deepEqual(await fs.readFile(b),saved);
      t.diagnostic('Validation repair: 2 calls, 1 commit, exact single append; repeat failure: 2 calls, unchanged workbook.');
    } finally {await app?.stop();await endpoint.close();}
});
test('Real Qwen3.5 9B creates and edits Excel workbook',{timeout:600000,skip:!process.env.VERA_EXCEL_QA_GGUF},async t=>{
    const dir=await createSmokeDirectory('excel-real-'),root=path.join(dir,'project'),b=path.join(root,file);
    let app,chat,timer;const stats={freeGiB:os.freemem()/2**30,gpu:[]};
    function gpu(){try{return Number(execFileSync('nvidia-smi',['--query-gpu=memory.used','--format=csv,noheader,nounits'],{encoding:'utf8',windowsHide:true,timeout:3000}).trim().split(/\s/)[0]);}catch{return null;}}
    const before=gpu();stats.gpu.push(before);
    try {
      ({app,chat}=await start(dir,root,path.resolve(process.env.VERA_EXCEL_QA_GGUF),undefined));
      timer=setInterval(()=>{const used=gpu();if(used!==null)stats.gpu.push(used);stats.freeMinGiB=Math.min(stats.freeMinGiB??Infinity,os.freemem()/2**30);},4000).unref();
      for(const idx of [0,1,2]) {
        const old=idx===1?await fs.readFile(b):null;const time=performance.now(),r=await ask(chat,dir,operations[idx].prompt,210000);
        t.diagnostic(JSON.stringify({idx,ms:Math.round(performance.now()-time),answer:r.answer,receipts:r.meta.tool_receipts,file:r.meta.generated_file?.name}));
        if(idx===1&&!ok(r)){
          assert.deepEqual(await fs.readFile(b),old,'Rejected multi-range request left the original unchanged');
          // Measure independent usability when the real model proposes a bad compound edit. Never count that edit as a pass.
          const single=await ask(chat,dir,'В QA.xlsx замени B2 листа Weather на East.',140000);
          t.diagnostic(JSON.stringify({singleEdit:single.answer,receipt:single.meta.tool_receipts}));
          if(ok(single)){
            attachment(single,b);const d=await sheets(chat,b);assert.equal(d.Weather.B2,'East');assert.equal(d.Weather.A1,7);assert.equal(d[tab2].B1,'=1+2');
            await preview(chat,b,tab,['East','North']);
            if(process.env.VERA_EXCEL_QA_OUTPUT){await fs.mkdir(process.env.VERA_EXCEL_QA_OUTPUT,{recursive:true});await fs.copyFile(b,path.join(process.env.VERA_EXCEL_QA_OUTPUT,'QA-real-simple.xlsx'));}
          }
          const appended=await ask(chat,dir,'В QA.xlsx на лист Weather добавь в конец одну строку: число 12, текст West.',140000);
          t.diagnostic(JSON.stringify({singleAppend:appended.answer,receipt:appended.meta.tool_receipts}));
          if(ok(appended)){
            attachment(appended,b);const d=await sheets(chat,b);assert.equal(d.Weather.A3,12);assert.equal(d.Weather.B3,'West');
            assert.equal(d.Weather.A1,7);assert.equal(d[tab2].B1,'=1+2');await preview(chat,b,tab,['West','North']);
            if(process.env.VERA_EXCEL_QA_OUTPUT){await fs.mkdir(process.env.VERA_EXCEL_QA_OUTPUT,{recursive:true});await fs.copyFile(b,path.join(process.env.VERA_EXCEL_QA_OUTPUT,'QA-real-append.xlsx'));}
          }
        }
        assert.ok(ok(r),r.answer);
        if(idx<2){attachment(r,b);await verify(chat,b,idx===0?'create':'edit');await preview(chat,b,tab,idx===0?['North','South']:['East','West']);}
      }
      if(process.env.VERA_EXCEL_QA_OUTPUT){await fs.mkdir(process.env.VERA_EXCEL_QA_OUTPUT,{recursive:true});await fs.copyFile(b,path.join(process.env.VERA_EXCEL_QA_OUTPUT,'QA-real.xlsx'));}
    } finally {clearInterval(timer);const layout=(app?.log()||'').split(/\r?\n/).filter(l=>l.startsWith('excel_layout'));for(const line of layout)t.diagnostic(line);await app?.stop();t.diagnostic(JSON.stringify({...stats,gpuPeakMiB:Math.max(...stats.gpu)}));}
});
