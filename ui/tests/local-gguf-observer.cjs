// Test-only local runtime and pass-through observer. No request leaves loopback.
const http = require('node:http'), net = require('node:net'), path = require('node:path');
const {randomUUID}=require('node:crypto'), {once}=require('node:events'), {spawn}=require('node:child_process');
const {until}=require('./webview2.cjs');

async function observedGguf(t,{model,executable,device='Vulkan1',layers='10',alias='local-skill-probe',fixture}) {
 const probe=net.createServer().listen(0,'127.0.0.1'); await once(probe,'listening');
 const port=probe.address().port; await new Promise(r=>probe.close(r));
 const exe=executable||path.resolve(__dirname,'../../llama-server.exe'),key=randomUUID();
 const args=['-m',path.resolve(model),'-c','8192','--host','127.0.0.1','--port',String(port),'--alias',alias,'--api-key',key,
   '--device',device,'--reasoning-budget','0','-ngl',String(layers),'-t','6','-tb','6','-np','1','--no-warmup','--jinja'];
 const child=spawn(exe,args,{cwd:path.dirname(exe),windowsHide:true,stdio:['ignore','pipe','pipe']});
 let end='',startupError='';
 child.on('error',e=>startupError=e.message);
 for(const stream of [child.stderr,child.stdout])stream.on('data',d=>end=(end+d).slice(-2000));
 t.after(async()=>{if(child.pid&&child.exitCode===null){child.kill();await once(child,'close',{signal:AbortSignal.timeout(6000)}).catch(()=>{})}});
 const base='http://127.0.0.1:'+port,headers={Authorization:'Bearer '+key};
 await until(async()=>{if(startupError||child.exitCode!==null)throw new Error('Local runtime failed: '+(startupError||end).replaceAll(key,'[redacted]'));return fetch(base+'/health',{headers,signal:AbortSignal.timeout(1000)}).then(r=>r.ok,()=>false)},'llama.cpp ready',120000);
 const calls=[],statistics=[];
 const server=http.createServer(async(req,res)=>{
   if(!['/v1/models','/v1/chat/completions','/props','/slots'].includes(req.url))return res.writeHead(404).end();
   const chunks=[];for await(const chunk of req)chunks.push(chunk);const raw=Buffer.concat(chunks);
   let stats;
   if(req.method==='POST'){
      const payload=JSON.parse(raw.toString('utf8')); calls.push(payload);
      stats={fixture:false,input:null,output:null,toolCalls:0,finish:null};statistics.push(stats);
      if(fixture&&fixture(payload,res)){stats.fixture=true;return}
   }
   const up=http.request(base+req.url,{method:req.method,headers:{...headers,'Content-Type':'application/json'}},response=>{
     res.writeHead(response.statusCode,response.headers);
     if(stats){
       let pending='';
       response.on('data',chunk=>{
         pending+=chunk.toString();const lines=pending.split('\n');pending=lines.pop();
         for(const line of lines){
           if(!line.startsWith('data: {'))continue;
           let item;try{item=JSON.parse(line.slice(6))}catch{continue}
           const choice=item.choices?.[0];
           stats.input=item.usage?.prompt_tokens??item.timings?.prompt_n??stats.input;
           stats.output=item.usage?.completion_tokens??item.timings?.predicted_n??stats.output;
           stats.toolCalls+=(choice?.delta?.tool_calls||[]).filter(c=>c.function?.name).length;
           stats.finish=choice?.finish_reason??stats.finish;
         }
       });
     }
     response.pipe(res);res.on('close',()=>response.destroy());
   });up.on('error',()=>{if(!res.headersSent)res.writeHead(502);res.end()});up.end(raw);
 });
 server.listen(0,'127.0.0.1');await once(server,'listening');
 t.after(()=>new Promise(r=>{server.close(r);server.closeAllConnections()}));
 return {endpoint:'http://127.0.0.1:'+server.address().port+'/v1',calls,statistics,alias};
}
function protocolComplete(messages) {
    const seen=new Set(),pending=[];
    for(const m of messages){
        if(m.role==='tool'){
            if(!m.tool_call_id||m.tool_call_id!==pending.shift())return false;
        }else{
            if(pending.length)return false;
            for(const call of m.tool_calls||[]){
                if(!call.id||seen.has(call.id))return false;
                pending.push(call.id);seen.add(call.id);
            }
        }
    }
    return !pending.length;
}
module.exports={observedGguf,protocolComplete};
