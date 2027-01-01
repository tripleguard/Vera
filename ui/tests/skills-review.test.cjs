const test=require('node:test');
const assert=require('node:assert/strict');
const {changedLines,chatReviewAction}=require('../src/services/skillReview.ts');
test('linear diff keeps literal changes, including line endings, and omits the surrounding lines',()=>{
    assert.equal(changedLines('a\nb\nc','a\n B\nc'),'@@ 2 @@\n- b\n+  B');
    assert.equal(changedLines('a','a'),'');
    assert.equal(changedLines('one\r\n','one\n'),'@@ 1 @@\n- one\r\n+ one');
});
test('the chat renderer cannot be instructed to commit, bind a session, or use a filesystem path directly',()=>{
    for(const action of ['commit','cancel','install','set_session','set_global','inherit_session','activate','exec','delete','read_file']) {
        assert.equal(chatReviewAction({type:action,token:'sample'},'current'),null);
    }
    assert.equal(chatReviewAction({type:'preview',operation:'auto_install'},'current'),null);
    assert.deepEqual(chatReviewAction({type:'preview',operation:'install',attachment_id:'sample',session_id:'other',token:'sample',force:true},'current'),
        {type:'preview',operation:'install',attachment_id:'sample',session_id:'current'});
});
test('source bytes and the root GitHub path survive unchanged, extra permission fields are dropped',()=>{
    const source='---\r\nname: sample\r\n---\r\n\r\n  keep indent\r\n';
    assert.deepEqual(chatReviewAction({type:'preview',operation:'create',content:source,run:true},'current'),
        {type:'preview',operation:'install',content:source});
    assert.deepEqual(chatReviewAction({type:'preview',operation:'update',name:'sample',path:'',repository:'example/sample',revision:'a',reference:'main'},'current'),
        {type:'preview',operation:'update',name:'sample',path:'',repository:'example/sample',revision:'a',reference:'main'});
    assert.deepEqual(chatReviewAction({type:'refresh',name:'sample',token:'x'},'current'),{type:'refresh',name:'sample'});
    assert.deepEqual(chatReviewAction({type:'discover',url:'https://github.com/example/sample',cookies:'not shared'},'current'),{type:'discover',url:'https://github.com/example/sample'});
});
