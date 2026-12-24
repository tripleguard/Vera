const test=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs/promises');
const {existsSync}=require('node:fs');
const {spawnSync}=require('node:child_process');
const path=require('node:path');
const {createSmokeDirectory,smokeBinary}=require('./webview2.cjs');
const repo=path.resolve(__dirname,'../..');
const libs=process.env.VERA_VOICE_NATIVE_SOURCE || path.join(repo,'build/native-voice');
const tts=process.env.SUPERTONIC_CACHE_DIR || path.join(repo,'build/supertonic3');
const en=path.join(repo,'sherpa-onnx-streaming-zipformer-en-20M-2023-02-17');
const ru=path.join(repo,'sherpa-onnx-streaming-zipformer-small-ru-vosk-2025-08-16');
function worker(source,model){
 const settings={
 model:{encoder:path.join(model,'encoder.onnx'),decoder:path.join(model,'decoder.onnx'),joiner:path.join(model,'joiner.onnx'),tokens:path.join(model,'tokens.txt'),
 sample_rate:16000,feature_dim:80,threads:2,beam_search:false,endpoint:true,rule1:2.4,rule2:1.2,rule3:300},
 sherpa:path.join(libs,'sherpa-onnx-c-api.dll'),portaudio:path.join(libs,'libportaudio64bit.dll'),
 activation:'',silence:{secs:2,nanos:0},source};
 const r=spawnSync(smokeBinary(),['--rust-voice-worker'],{input:JSON.stringify(settings),encoding:'utf8',windowsHide:true,timeout:60000});
 assert.equal(r.status,0,r.stderr||String(r.error));
 return r.stdout.split(/\r?\n/).filter(l=>l.startsWith('VERA_VOICE\t')).map(l=>JSON.parse(l.slice(11)));
}
test('real local Supertonic and Sherpa recognize both languages without audio hardware', {
 timeout:125000,skip:![tts,en,ru,libs,smokeBinary()].every(p=>existsSync(p)) },async t=>{
 const dir=await createSmokeDirectory('vera-bilingual-speech-');
 for(const [lang,text,match,model] of [
  ['en','Hello, the weather is good today.',/weather.*good.*to\s*day/i,en],
  ['ru','Привет! Сегодня хорошая погода.',/сегодня.*хорошая.*погода/iu,ru],
 ]){
  const destination=path.join(dir,lang+'.wav');
  const speech=worker({Speech:{models:tts,library:path.join(libs,'onnxruntime.dll'),record:destination,record_only:true,
   text,language:lang,voice:'F2',rate:1.15,volume:50,steps:5,threads:2}},model);
  assert.equal(speech.at(-1),'Spoken',JSON.stringify(speech));
  const size=(await fs.stat(destination)).size;assert.ok(size>4096);
  const items=worker({Wave:destination},model);
  const transcript=items.find(event=>event.Transcript)?.Transcript;
  assert.match(transcript||JSON.stringify(items),match);
  t.diagnostic(lang+': '+transcript+' ('+size+' bytes)');
 }
});
