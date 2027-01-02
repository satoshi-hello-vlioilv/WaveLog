/* test_unsurewords.js: サーバーが「確かめられなかった」と答えた物を、画面が黙って捨てない（§9.905）。
   ① 設備の削除: 共有の予定を読めず、残っている作業予定を確かめられなかった ② 測定画面: 選択肢を読めず、候補が空で開いた
   ③ 接続の履歴: 記録を読めなかった（「まだ記録がありません」と言わない）。どれも、確かめられたときは何も足さない。 */
'use strict';
const {run}=require('./lib/harness.js');
const EQ='テスト設備A',WHY='試験: マスタを読めません',KEYS=['operators','devices'];
run('test_unsurewords: 確かめられなかったことを言う（§9.905）',async({page,rec,B,W,idle,setMode})=>{
 let bad=true;
 const json=(r,b)=>r.fulfill({status:200,contentType:'application/json',body:JSON.stringify(b)});
 const add=(pat,f)=>page.route(pat,async r=>{
  const res=await r.fetch(),j=await res.json();
  if(bad)f(j);
  return r.fulfill({response:res,json:j}).catch(()=>{});
 });
 await add('**/api/measurement/context**',j=>{j.diagnostics={...j.diagnostics,operation_choices_error:WHY};KEYS.forEach(k=>{j[k]=[]})});
 await add('**/api/presence',j=>{j.historyReadable=false;j.fleet={...j.fleet,terminals:[],users:[]}});
 await page.route('**/api/equipment-master/delete',r=>json(r,{ok:true,id:1,referencesCheckFailed:bad}));   // 本当には消さない
 await page.addInitScript(e=>{localStorage.setItem('AccessMeasurementConfiguredEquipment',e);localStorage.setItem('AccessMeasurementUserId','tester')},EQ);
 await setMode('edit');
 const toast=()=>page.evaluate(()=>document.getElementById('toastArea')?.textContent||'');
 const clear=()=>page.evaluate(()=>document.querySelectorAll('#toastArea .toast').forEach(t=>t.remove()));
 const boot=async()=>{await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle()};
 const remove=async()=>{
  await page.evaluate(()=>window.openMasterMaint('equipment'));await idle();await clear();
  await page.evaluate(eq=>[...document.querySelectorAll('#masterMaintList [data-mm-id],#masterMaintList tbody tr')].find(x=>x.textContent.includes(eq)).click(),EQ);
  await idle();
  await page.click('#maintEditorMore');await page.click('#mmActMenu [data-row-act="delete"]');
  await W.until(page,()=>/無効化しました/.test(document.getElementById('toastArea').textContent),null,{what:'設備を無効化した知らせ'});
  return toast();
 };
 const history=async()=>{
  await page.evaluate(()=>window.openMasterMaint('presence'));await idle();
  await page.click('#masterMaintForm .mm-tab[data-tab-key="hist"]');await idle();
  return page.evaluate(()=>document.querySelector('#pzTerms').textContent.replace(/\s+/g,' '));
 };
 const measure=async(nth=0)=>{
  await boot();await clear();
  await page.evaluate(async([eq,nth])=>{
   const j=await(await fetch('/api/table?'+new URLSearchParams({db:'SIKALOTNOW',table:'仕掛',page:1,page_size:50,include_hidden:1}))).json();
   const row=(j.rows||[]).filter(x=>String(x['BOX設計_設備名']||x['設備']||'').includes(eq)&&!WL.split.hasSplit(x))[nth];
   await WL.records.openMeasurement(row);
  },[EQ,nth]);
  await idle();return toast();
 };
 const all=async()=>{await boot();return{削除:await remove(),履歴:await history(),測定:await measure()}};
 const a=await all();
 rec('設備の削除: 作業予定が残っているかを確かめていないと言う',/確かめていません/.test(a.削除),a.削除);
 rec('接続の履歴: 読めないのを「まだ記録がありません」と言わない',/読めませんでした/.test(a.履歴)&&!/まだ記録がありません/.test(a.履歴),a.履歴.slice(0,120));
 rec('測定画面: 候補が空なのは選択肢を読めなかったためだと、理由つきで言う',/選択肢を読めませんでした/.test(a.測定)&&a.測定.includes(WHY),a.測定);
 /* 1度読めた記録の続きを、読めないときに開く: 控えてある候補を、空の答えで消さない。 */
 const names=()=>page.evaluate(()=>S.measure.snapshot.context.operators.length);
 bad=false;await measure(1);const had=await names();
 bad=true;const t=await measure(1),now=await names();
 rec('続きを開いて選択肢を読めなくても、前に読めた候補を残して、そう言う',had>0&&now===had&&/前に読めたときの物/.test(t),`${had}→${now} ${t.slice(0,60)}`);
 bad=false;
 const b=await all();
 rec('確かめられたときは、どれも言わない',!/確かめていません/.test(b.削除)&&!/読めませんでした/.test(b.履歴)&&!/選択肢を読めません/.test(b.測定),JSON.stringify(b).slice(0,200));
},{viewport:{width:1728,height:1152}});
