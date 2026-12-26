/* test_readword.js: 読めなかったのを「無い」と言わない（帳票・帳票レイアウト・マスタの欄・データ一覧・§9.861）。
   物差し: それぞれの読み込みを失敗させ、① 画面に「無い」「見つからない」「登録されていない」と出ない ② 読めなかったと字で言う
     ③ 読めるように戻れば、同じ操作で本物が出る。本当に無い物は、これまでどおり「無い」と言う */
'use strict';
const {run}=require('./lib/harness.js');
const EQ='テスト設備A',OLD='消した設備X';
run('test_readword: 読めなかったのを「無い」と言わない（§9.861）',async({page,rec,B,W,idle,setMode})=>{
 const post=(p,b)=>fetch(B+p,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(b)}).then(r=>r.json());
 let fail=[],asked=[];
 await page.route('**/api/**',r=>{
  const u=decodeURIComponent(r.request().url());asked.push(u);
  /* 一覧には出ていない記録として開く（一覧の応答から外す） */
  if(/backup\/list(-view)?$/.test(u)&&!fail.some(f=>u.includes(f)))return r.fetch().then(async res=>{const j=await res.json();
   j.items=(j.items||[]).filter(x=>!/^READWORD/.test(x.id));return r.fulfill({response:res,json:j})}).catch(()=>{});
  if(r.request().method()!=='GET'||!fail.some(f=>u.includes(f)))return r.continue().catch(()=>{});
  return r.fulfill({status:500,contentType:'application/json',body:JSON.stringify({error:'試験: 読めません'})});
 });
 await page.addInitScript(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
 const boot=async()=>{await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle()};
 const toast=()=>page.evaluate(()=>[...document.querySelectorAll('#toastArea .toast')].map(e=>e.textContent.trim()).filter(Boolean).join('／'));
 const text=s=>page.evaluate(s=>(document.querySelector(s)||{}).textContent||'',s);
 const master=async key=>{await page.click('#openMasterMaint');await idle();
  await page.evaluate(k=>document.querySelector(`#masterMaintNav [data-master="${k}"]`).click(),key);await idle()};

 /* ---------- 帳票: 共有にだけある記録 ---------- */
 const at=new Date().toISOString(),ids=['READWORD-1','READWORD-2'];
 for(const id of ids){
  const m={id,status:'完了',updatedAt:at,registeredEquipment:EQ,basic:{lotNo:id,inspectionNo:'K',castingNo:'C'},settings:{registeredEquipment:EQ},measurements:{}};
  await post('/api/measurement/backup',{id,equipment:EQ,lotNo:id,inspectionNo:'K',castingNo:'C',status:'完了',codec:'json-full-v32',user_id:'tests',updated_at_iso:at,payload:JSON.stringify(m)});
 }
 await setMode('schedule');await boot();
 fail=['/api/measurement/backup/get'];
 const ready=()=>page.evaluate(()=>window.zzP);
 const open=async id=>{await page.evaluate(id=>{window.zzP=window.openReportForRecord(id)},id);await ready();await idle()};
 await open(ids[0]);let t=await text('#reportContent');
 rec('帳票: 記録を読めないのを「見つかりませんでした」と言わない',/読めませんでした/.test(t)&&!/見つかりません/.test(t),t.trim().slice(0,90));
 if(process.env.WAVELOG_SHOT)await page.screenshot({path:process.env.WAVELOG_SHOT+'/readword1.png'});
 fail=[];if(await page.$('#rpReread')){await page.click('#rpReread');await idle()}
 t=await text('#reportContent');
 rec('帳票: 「もう一度読む」で紙が出る',t.includes(ids[0])&&!/読めません/.test(t),t.trim().slice(0,60));
 await open('READWORD-9');t=await text('#reportContent');
 rec('帳票: 本当に無い記録は「見つかりませんでした」',/見つかりませんでした/.test(t),t.trim().slice(0,60));

 await boot();fail=['/api/measurement/backup/get'];asked=[];
 await page.evaluate(ids=>WL.report.bulkPrint(ids),ids);await idle();t=await toast();
 rec('まとめて刷る: 読めないのを「見つかりませんでした」と言わない',/読めませんでした/.test(t)&&!/見つかりません/.test(t),t);
 const all=asked.filter(u=>/backup\/(list|list-view)$/.test(u)).length;
 rec('まとめて刷る: 1件を引くために全件の一覧を読み直さない（帳票を開くときの1回だけ）',all<=1,`${all}回`);

 /* ---------- データ一覧（スケジュールモード）: この端末の件数 ---------- */
 fail=['/api/measurement/backup/list-view'];await boot();
 await page.evaluate(()=>{WL.records.reliableAll=()=>Promise.reject(Error('試験: 端末の記録を読めない'));return WL.records.openRecordsSafe(null)});await idle();
 t=await text('#recordModal');
 rec('データ一覧: 読めなかったのを「表示できるデータがありません」と言わない',/一覧を読めませんでした/.test(t)&&!/表示できるデータがありません/.test(t),(t.match(/一覧を読めませんでした|表示できるデータがありません/)||[''])[0]);
 rec('データ一覧: この端末の件数を読めなければ、そう言う',/件数は読めませんでした/.test(t));

 /* ---------- 帳票レイアウト ---------- */
 await setMode('edit');fail=[];
 for(const e of [EQ,OLD])await post('/api/column-layout-master',{target:'report:'+e,order:['測定データ'],hidden:[],widths:{},names:{},formats:{},rules:{},formulas:{},user_id:'tests'});
 fail=['/api/equipment-master'];await boot();await master('reportLayout');
 t=await text('#masterMaintSay');const bar=()=>text('#masterMaintList .mm-scopebar');
 rec('帳票レイアウト: 設備マスタを読めないあいだ、在る設備を「設備マスタに無し」と言わない',(await bar()).includes(EQ)&&!/設備マスタに無し/.test(await bar()),(await bar()).replace(/\s+/g,' ').slice(0,120));
 rec('帳票レイアウト: 設備マスタを読めなかったと言う',/設備マスタを読めませんでした/.test(t));
 fail=[];await boot();await master('reportLayout');t=await bar();
 rec('帳票レイアウト: 本当に無い設備だけ「設備マスタに無し」',t.includes(OLD+'（設備マスタに無し）')&&!t.includes(EQ+'（設備マスタに無し）'),t.replace(/\s+/g,' ').slice(0,120));
 fail=['/api/column-layout-master?all=1'];await boot();await master('reportLayout');
 const tip=await page.evaluate(()=>[...document.querySelectorAll('#masterMaintList .mm-scopebar [title]')].map(e=>e.title).join('｜'));
 rec('帳票レイアウト: 設定の一覧を読めないのを「既定のまま」と言わない',!/既定のまま/.test(tip)&&/読めませんでした/.test(tip)&&/保存済みの紙の一覧を読めませんでした/.test(await text('#masterMaintSay')),tip.slice(0,90));

 /* ---------- マスタの欄 ---------- */
 await post('/api/roll-master',{equipment:EQ,name:'READWORDロール',contactFace:'上面',diaMin:100,diaMax:110,user_id:'tests'});
 const edit=async()=>{await page.evaluate(()=>{const r=[...document.querySelectorAll('#masterMaintList .mm-row:not(.head)')][0];if(r)r.click()});await idle()};
 fail=['/api/equipment-master'];await boot();await master('roll');await edit();
 const f=await page.evaluate(()=>{const s=document.querySelector('select[data-field="equipment"]');return s?{値:s.value,字:s.closest('.mm-field').textContent.replace(/\s+/g,' ')}:null});
 rec('設備の欄: 設備マスタを読めないあいだ、「設備マスタにありません」と言わない（値は残る）',!!f&&!!f.値&&!/ありません/.test(f.字)&&/読めませんでした/.test(f.字),JSON.stringify(f));
 /* 別のマスタから選ぶ欄: 1回読めなかったのを「候補なし」と覚えない */
 fail=[];await boot();await master('stopReason');
 const add=async()=>{await page.click('#ssbAddStop');await idle();
  return page.evaluate(()=>{const s=document.querySelector('#ssbBasicForm [data-combo-select]');return s?[...s.options].map(o=>o.textContent):[]})};
 fail=['/api/schedule/stop-category-master'];const c1=await add();fail=[];const c2=await add();
 rec('選ぶ欄: 候補を読めなければ、欄の中でそう言う',c1.some(x=>/候補を読めませんでした/.test(x)),JSON.stringify(c1));
 rec('選ぶ欄: 開き直すと候補が出る（空と覚えない）',c2.length>2&&!c2.some(x=>/読めませんでした/.test(x)),JSON.stringify(c2));

 /* ---------- 刃組スケジュール一覧（§9.862） ---------- */
 await setMode('schedule');fail=['/api/bladeset/history'];await boot();await W.openSchedule(page,EQ);
 await page.click('#scModeBlade');await idle();t=await text('#scBladeBody');
 rec('刃組の一覧: 記録を読めないのを「記録が無い」と見せない',/刃組の記録を読めませんでした/.test(t),t.trim().replace(/\s+/g,' ').slice(0,80));
 fail=[];if(await page.$('#scBladeReread'))await page.click('#scBladeReread');await idle();t=await text('#scBladeBody');
 rec('刃組の一覧: 「もう一度読む」で一覧が出る',!/読めませんでした/.test(t)&&/刃組スケジュール|段取りがありません/.test(t),t.trim().replace(/\s+/g,' ').slice(0,80));
},{mode:'edit'});
