const test = require('node:test');
const assert = require('node:assert/strict');
const { summary, inputLine, outputText, exitCode } = require('../src/components/toolPresentation.ts');
const { indexToolTurns }=require('../src/services/toolActivity.ts');
const { chatCommand }=require('../src/services/modelJournal.ts');
const step=(name,args,result,outcome='ok')=>({key:'s',name,args,result,outcome});
test('summary counts facts rather than inventing unique files or successes',()=>{
    const steps=[step('project_write','a.txt'),step('project_write','b.txt'),step('shell','dir'),
        step('read_text_file','note.md')];
    assert.deepEqual(summary(steps,false),[{verb:'Записано',item:'2 файла'},{verb:'Выполнено',item:'1 команда'},{verb:'Прочитано',item:'1 файл'}]);
    assert.deepEqual(summary([steps[0],steps[0]],true),[{verb:'Completed',item:'2 writes'}]);
    assert.deepEqual(summary([step('read_document','a',null,'error')],true),[{verb:'',item:'1 read'}]);
    assert.equal(summary(Array.from({length:14},()=>step('shell')),false)[0].item,'14 команд');
});
test('no native payload wrappers in chat, shell payload preserved as opaque text',()=>{
    const cmd='  Get-Content\n  sample.json';
    const out='{"result":[2,1]}\r\n  line  \r\n';
    const s=step('shell',chatCommand('shell',{command:cmd,other:'PRIVATE'}),'exit=0\r\n'+out);
    assert.equal(inputLine(s,false),cmd);assert.equal(outputText(s),out);assert.equal(exitCode(s),0);
    assert.equal(exitCode(step('shell',cmd,'exit=127\nfailed','error')),127);
    assert.equal(outputText(step('shell',cmd,'hello exit=0')), 'hello exit=0');
    assert.equal(chatCommand('shell',{command:'Bearer secret-token'}),'Bearer [redacted]');
    assert.equal(chatCommand('browser',{action:'scroll',direction:'up',url:'PRIVATE'}),'scroll:up');
    assert.equal(inputLine(step('browser','scroll:up'),false),'Прокрутить вверх');
    assert.equal(chatCommand('browser',{action:'arbitrary',query:'PRIVATE'}),undefined);
    assert.equal(chatCommand('read_document',{filename:'x/y'}),undefined);
    assert.equal(chatCommand('memory_save',{items:['PRIVATE']}),undefined);
    assert.equal(outputText(step('browser',null,'Снимок страницы (browser-0123456789abcdef)\nКод')), 'Снимок страницы\nКод');
});
test('chronology: actual thought boundaries, serial starts/results, no diagnostic counts in chat',()=>{
    const e=(id,tool,detail)=>({id,taskId:'one',tool,detail});
    const turn=indexToolTurns([
        e(1,{phase:'thought'},'private'),e(2,{phase:'call',name:'browser',preview:'open'},'{"fields":3}'),
        e(3,{phase:'result',name:'browser',outcome:'ok',preview:'Read'}),
        e(4,{phase:'thought'},'private'),e(5,{phase:'call',name:'memory_save'},'{"fields":1}'),
        e(6,{phase:'terminal',outcome:'cancelled'})
    ]).get('one');
    assert.deepEqual(turn.thoughts,[0,1]);assert.equal(turn.steps[0].args,'open');
    assert.equal(turn.steps[1].args,undefined);assert.equal(turn.terminal,'cancelled');
    assert.doesNotMatch(JSON.stringify(turn),/private|fields/);
});
test('tools alternate with real public text; adjacent calls form one run, also after reload',()=>{
    const {splitToolTurn,readToolReceipts,turnSteps}=require('../src/services/toolActivity.ts');
    const before='Нашёл 🗂️.\n\n', after='Now checking.', text=before+after;
    const steps=['shell','browser','read_text_file'].map((name,i)=>({name,key:String(i),textOffset:i?before.length:0,result:'RAW-CANARY',outcome:'ok'}));
    const receipts=readToolReceipts(steps.map(s=>({name:s.name,text_offset:s.textOffset,outcome:s.outcome})));
    const shape=seq=>splitToolTurn(text,seq).map(p=>p.kind==='tools'?seq.slice(p.start,p.end).map(s=>s.name):text.slice(p.start,p.end));
    const ordered=[['shell'],before,['browser','read_text_file'],after];
    assert.deepEqual(shape(steps),ordered);assert.deepEqual(shape(receipts),ordered);
    assert.deepEqual(shape(turnSteps(steps,receipts)),ordered);
    assert.ok(!JSON.stringify(receipts).includes('CANARY'));assert.equal(turnSteps(steps.slice(1),receipts),receipts);
    assert.deepEqual(splitToolTurn(before,steps).at(-1),{kind:'tools',start:1,end:3}); // stopped mid-run
    for(const invalid of [undefined,-1,Number.NaN,999,before.indexOf('🗂')+1]){
        const bad=steps.map((s,i)=>i===1?{...s,textOffset:invalid}:s);
        assert.deepEqual(shape(bad),[steps.map(s=>s.name),text]);
    }
    const reversed=steps.map((s,i)=>({...s,textOffset:[2,0,3][i]}));
    assert.deepEqual(shape(reversed),[steps.map(s=>s.name),text]);
});
