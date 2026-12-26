/* test_keepvalues.js: 読めなかっただけの項目・候補の値を、保存で記録から消さない（§9.863）。
   物差し: 値の入った記録を、操業データの項目（/api/operation-form）か選択肢（/api/measurement/context）を読めないまま開き、
     画面の値を回収して（保存と同じ道）、記録の値が1つも減っていないか。人が自分で空にした欄だけが空になるか */
'use strict';
const {run}=require('./lib/harness.js');
const EQ='テスト設備A';
run('test_keepvalues: 読めなかった項目の値を記録から消さない（§9.863）',async({page,rec,B,W,idle})=>{
 const post=(p,b)=>fetch(B+p,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(b)}).then(r=>r.json());
 await post('/api/operation-item-master',{name:'試験メモ',type:'自由記述',equipment:'*',place:'準備',user_id:'tests'});
 let bad='';
 await page.route('**/api/**',r=>bad&&r.request().url().includes(bad)
  ?r.fulfill({status:500,contentType:'application/json',body:'{"error":"試験: 読めません"}'}):r.continue().catch(()=>{}));
 await page.addInitScript(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
 const boot=async()=>{await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle()};
 const row=(await (await fetch(B+'/api/table?'+new URLSearchParams({db:'SIKALOTNOW',table:'仕掛',page:1,page_size:1,include_hidden:1,
  filters:JSON.stringify([{column:'設備名',op:'contains',value:EQ}])}))).json()).rows[0];
 const SET={operator:'山田',inspector:'鈴木',innerDiameter:'508',spool:'紙',thicknessGauge:'試験の測定器',widthGauge:'試験のノギス'};
 const OP={試験メモ:'大事な値',品質メモ:'品質の値'};
 const open=async why=>{
  bad='';await boot();
  await page.evaluate(async([R,EQ,SET,OP])=>{const id=WL.base.lotKey(R),old=(await WL.records.reliableAll()).find(m=>m.id===id)||{};
   await WL.records.reliablePut(WL.measureView.ensureMeasureShape({...old,id,status:'編集中',updatedAt:new Date().toISOString(),registeredEquipment:EQ,
    basic:{lotNo:R['ロット番号']},mother:{length:'1234'},settings:{registeredEquipment:EQ,...SET,opData:{...OP,外した項目:'前の値'}}}))},[row,EQ,SET,OP]);
  bad=why;await boot();
  await page.evaluate(R=>WL.records.openMeasurement(R),row);await idle();
 };
 const take=()=>page.evaluate(keys=>{const m=WL.measureView.collect();return {欄:Object.fromEntries(keys.map(k=>[k,m.settings[k]])),操業:m.settings.opData,母材:m.mother.length,
  出ている:document.getElementById('operator').value}},Object.keys(SET));
 const same=(a,b)=>Object.keys(b).every(k=>a[k]===b[k]);
 for(const [name,why] of [['どちらも読めた',''],['操業データの項目を読めない','/api/operation-form'],['選択肢を読めない','/api/measurement/context']]){
  await open(why);const x=await take();
  rec(`${name}: 操業データの値が残る`,same(x.操業,OP),JSON.stringify(x.操業));
  rec(`${name}: マスタから外した項目の値も残る`,x.操業.外した項目==='前の値',JSON.stringify(x.操業));
  rec(`${name}: オペレータ・検査員・内径・スプール・測定器が残る`,same(x.欄,SET),JSON.stringify(x.欄));
  rec(`${name}: 母材の値が残り、オペレータは画面にも出ている`,x.母材==='1234'&&x.出ている==='山田',JSON.stringify([x.母材,x.出ている]));
 }
 await open('');
 await page.evaluate(()=>{const put=(e,v)=>{e.value=v;e.dispatchEvent(new Event('input',{bubbles:true}));e.dispatchEvent(new Event('change',{bubbles:true}))};
  put(document.querySelector('[data-op="試験メモ"]'),'');const o=document.getElementById('operator');put(o,[...o.options].map(x=>x.value).find(v=>WL.optionBlank(v)))});
 const y=await take();
 rec('人が空にした欄は空になる（消せない欄にしない）',!('試験メモ' in y.操業)&&y.欄.operator!=='山田'&&y.操業.品質メモ==='品質の値',JSON.stringify([y.操業,y.欄.operator]));
},{mode:'edit'});
