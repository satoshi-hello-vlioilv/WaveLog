/* test_recgap.js: 共有の記録を読めないとき「無い」として測定を始めない・一覧に入っていない物を言う（§9.864）。
   物差し: サーバーが「読めていない設備がある」（`unread`）・失敗と答える中で、① 別の PC で測定済みかもしれないロットを、聞かずに
     空の記録で始めない（共有へ1件も送らない） ② 一覧が、入っていない設備と壊れた件数を言う ③ 全部読めていれば何も言わない・聞かない */
'use strict';
const {run}=require('./lib/harness.js');
const EQ='テスト設備A',GAP=[{equipment:'テスト設備B',say:'ほかの PC が書いている途中です'}];
run('test_recgap: 共有の記録を読めないのを「無い」と扱わない（§9.864）',async({page,rec,B,W,idle,setMode})=>{
 let get='real',gap=[],broken=false,sent=[];
 const json=(r,status,b)=>r.fulfill({status,contentType:'application/json',body:JSON.stringify(b)});
 await page.route('**/api/measurement/backup**',async r=>{
  const u=decodeURIComponent(r.request().url());
  if(r.request().method()==='POST'){if(/backup$/.test(u))sent.push(JSON.parse(r.request().postData()||'{}').id);return r.continue().catch(()=>{})}
  if(/backup\/get/.test(u)&&get==='gap')return json(r,200,{ok:true,item:null,unread:GAP});
  if(/backup\/get/.test(u)&&get==='fail')return json(r,500,{error:'試験: 読めません'});
  if(!/summary|list-view/.test(u))return r.continue().catch(()=>{});
  const res=await r.fetch(),j=await res.json();
  if(gap.length)j.unread=gap;
  if(broken&&/list-view/.test(u))j.items=[...(j.items||[]),{id:'RECGAP-BAD',lotNo:'RECGAP-BAD',status:'完了',payload:'{"途中で切れ'}];
  return r.fulfill({response:res,json:j}).catch(()=>{});
 });
 await page.addInitScript(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
 const boot=async()=>{await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle()};
 await setMode('edit');await boot();
 const lots=await page.evaluate(async eq=>{
  const j=await(await fetch('/api/table?'+new URLSearchParams({db:'SIKALOTNOW',table:'仕掛',page:1,page_size:50,include_hidden:1}))).json();
  return(j.rows||[]).filter(x=>String(x['BOX設計_設備名']||x['設備']||'').includes(eq)&&!WL.split.hasSplit(x)).slice(0,3).map(row=>({row,id:WL.base.lotKey(row)}));
 },EQ);
 rec('前提: この設備の分割の無いロットが3つある',lots.length===3,String(lots.length));if(lots.length<3)return;
 const open=async({row,id},yes)=>{
  sent=[];
  await page.evaluate(()=>document.querySelectorAll('#toastArea .toast').forEach(t=>t.remove()));
  await page.evaluate(row=>{window.zzDone='';WL.records.openMeasurement(row).then(()=>{window.zzDone='ok'},e=>{window.zzDone='例外: '+e.message})},row);
  const settled=()=>{const m=document.getElementById('appConfirmModal');return !!window.zzDone||!!(m&&!m.hidden)};
  await W.until(page,settled,null,{what:'測定画面が開くか、確かめの窓が出る'});
  const asked=await page.evaluate(()=>{const m=document.getElementById('appConfirmModal');return m&&!m.hidden?m.textContent.replace(/\s+/g,' '):''});
  if(asked&&process.env.WAVELOG_SHOT)await page.screenshot({path:`${process.env.WAVELOG_SHOT}/recgap-ask.png`});
  if(asked)await page.click(yes?'#appConfirmOk':'#closeAppConfirm');
  await W.until(page,()=>!!window.zzDone,null,{what:'開く処理が終わる'});await idle();
  return page.evaluate(async id=>{const shown=!document.getElementById('measureModal').hidden,toast=document.getElementById('toastArea')?.textContent||'';
   const local=await WL.records.reliableGet(id);if(shown)WL.records.closeMeasureModal();return{shown,toast,手元:!!local}},id).then(x=>({...x,asked,送った:sent.includes(id)}));
 };
 const word=x=>JSON.stringify({...x,asked:x.asked.slice(0,80),toast:x.toast.slice(0,60)});
 get='gap';let r=await open(lots[0],false);
 rec('測定を開く: 読めていない設備があれば、始める前に聞く（設備の名前つき）',/テスト設備B/.test(r.asked)&&/取って代わります/.test(r.asked),word(r));
 rec('やめたら、空の記録を作らない・共有へ送らない',!r.手元&&!r.送った&&!r.shown,word(r));
 get='fail';r=await open(lots[0],false);
 rec('共有の問い合わせが失敗したときも、聞いてから',/試験: 読めません/.test(r.asked)&&!r.手元&&!r.送った,word(r));
 get='gap';r=await open(lots[1],true);
 rec('「新しく測り始める」なら測定画面が開く（測定を止めない）',!!r.asked&&r.shown&&r.手元,word(r));
 r=await open(lots[1],false);
 rec('手元に続きがあれば聞かずに開き、確かめられないことを知らせる',!r.asked&&r.shown&&/確かめられません/.test(r.toast),word(r));
 get='real';r=await open(lots[2],false);
 rec('全部読めていれば、聞かずに始める',!r.asked&&r.shown&&r.手元,word(r));

 /* ---------- データ一覧 ---------- */
 const list=async()=>{await boot();await page.evaluate(()=>WL.records.openRecordsSafe(null));await idle();
  return page.evaluate(()=>document.getElementById('recordList').textContent.replace(/\s+/g,' '))};
 const at=new Date().toISOString();
 await page.evaluate(at=>WL.records.reliablePut({id:'RECGAP-LOCAL',status:'編集中',updatedAt:at,basic:{lotNo:'RECGAP-LOCAL'},settings:{},measurements:{},syncState:{status:'synced'}}),at);
 gap=GAP;let t=await list();
 rec('データ一覧: 読めていない設備を名指しする',/入っていない記録があります/.test(t)&&/テスト設備B/.test(t),t.slice(0,120));
 const st=await page.evaluate(async()=>(await WL.records.reliableGet('RECGAP-LOCAL'))?.syncState?.status);
 rec('データ一覧: 読めていないあいだ、送った記録を「共有に無い」として未送信へ戻さない',st==='synced',String(st));
 if(process.env.WAVELOG_SHOT)await page.screenshot({path:`${process.env.WAVELOG_SHOT}/recgap-list.png`});
 gap=[];t=await list();
 rec('データ一覧: 全部読めていれば何も言わない',!/入っていない記録/.test(t),t.slice(0,60));
 await setMode('schedule');broken=true;t=await list();
 rec('データ一覧（スケジュールモード）: 中身の壊れた記録の件数とロット番号を言う',/壊れていて読めない記録が 1件あります（RECGAP-BAD）/.test(t),t.slice(0,160));
 if(process.env.WAVELOG_SHOT)await page.screenshot({path:`${process.env.WAVELOG_SHOT}/recgap-view.png`});
 broken=false;t=await list();
 rec('データ一覧（スケジュールモード）: 壊れた記録が無ければ言わない',!/壊れていて/.test(t));

 /* ---------- 帳票・対象外の確認 ---------- */
 get='gap';await page.evaluate(()=>window.openReportForRecord('RECGAP-NONE'));await idle();
 t=await page.evaluate(()=>document.getElementById('reportContent').textContent);
 rec('帳票: 読めていない設備があれば「見つかりませんでした」と言わない',/テスト設備B/.test(t)&&!/見つかりません/.test(t),t.trim().slice(0,90));
 get='real';await setMode('edit');await boot();
 await page.evaluate(row=>WL.records.openMeasurement(row),{...lots[2].row,用途コード:'Z9'});await idle();
 await page.evaluate(()=>{S.measure.basic.purposeCode='Z9';WL.records.reliableAll=()=>Promise.reject(Error('試験: 端末の記録を読めない'));
  const chip=[...document.querySelectorAll('[data-type-chip]')].pop();chip.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true}))});
 await W.until(page,()=>{const m=document.getElementById('appConfirmModal');return m&&!m.hidden},null,{what:'対象外の確認の窓'});
 t=await page.evaluate(()=>document.getElementById('appConfirmModal').textContent);
 rec('対象外の確認: 端末の記録を読めないのを「完了データがまだ無い」と言わない',/実績を確かめられません/.test(t)&&!/まだ無い/.test(t),t.replace(/\s+/g,' ').slice(0,120));
 await page.click('#closeAppConfirm');
},{viewport:{width:1728,height:1152}});
