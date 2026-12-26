/* test_localread.js: この端末の記録を読めないのを「無い」と言わない・空の記録で上書きしない（§9.859）。
   物差し: ブラウザの保存領域（IndexedDB）を開けなくして、
     ① 測定を開いたとき、入れてあった測定値が残っている（前は空の記録を作り、読めるように戻ったあと上書きしていた）
     ② 一覧の件数が減らない・読めないことを1回だけ言う
     ③ 本体への書込だけ失敗した後は、新しいほう（写し）を出す
     ④ 控えも読めなければ、測定を始めずに理由を言う
     ⑤ データの引継ぎは、押したときの端末の中身で「上書き」を数える
   写し（localStorage）はいっぱいにしておく——いっぱいになると新しい記録が入らず、本体を読めないと写しだけでは足りない。 */
'use strict';
const {run}=require('./lib/harness.js');

run('test_localread: この端末の記録を読めないとき（§9.859）',async({page,rec,B,W,idle})=>{
 await page.addInitScript(eq=>{
  localStorage.setItem('AccessMeasurementConfiguredEquipment',eq);
  const bad=k=>sessionStorage.getItem('zz-'+k)==='1',err=()=>new DOMException('試験: 保存領域を開けない','UnknownError');
  const open=IDBFactory.prototype.open,put=IDBObjectStore.prototype.put;
  /* `zzNext`＝次の何回かだけ開けない（読む3回だけ失敗し、書くときには戻っている） */
  IDBFactory.prototype.open=function(...a){if(/^MeasurementLocal/.test(a[0])&&window.zzNext>0){window.zzNext--;throw err()}if(bad('open')&&/^MeasurementLocal/.test(a[0]))throw err();return open.apply(this,a)};
  IDBObjectStore.prototype.put=function(...a){if(bad('put')&&this.name==='lots')throw err();return put.apply(this,a)};
 },'テスト設備A');
 const bad=(k,on)=>page.evaluate(([n,v])=>sessionStorage.setItem('zz-'+n,v?'1':''),[k,on]);
 const go=async()=>{await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await page.waitForSelector('#grid td[data-col]',{timeout:30000});await idle()};
 const toasts=()=>page.evaluate(()=>[...document.querySelectorAll('#toastArea .toast')].map(e=>e.textContent.trim()).filter(t=>/保存領域を読めません/.test(t)).length);
 const thick=()=>page.evaluate(async i=>{const m=await WL.records.reliableGet(i);return m&&m.measurements.thickness[0][0]},id);
 let spare=true,share=false;      // 共有へまだ送れていない記録で見る（送れていれば共有の版から拾える）
 await page.route('**/api/measurement/backup/**',r=>share?r.continue():r.fulfill({status:503,contentType:'application/json',body:'{"error":"試験: 共有に届かない"}'}));
 await page.route('**/api/terminal/records',r=>spare?r.continue():r.fulfill({status:500,contentType:'application/json',body:'{"error":"試験: 控えを読めない"}'}));

 await go();
 const id=await page.evaluate(async()=>{
  const r=S.rows[0],m=WL.measureView.ensureMeasureShape(WL.measureView.blankMeasure(r));
  m.id=WL.base.lotKey(r);m.status='編集中';m.updatedAt=new Date().toISOString();m.measurements.thickness[0][0]=1.234;
  for(const n of [1<<20,1<<12,1<<6])for(let i=0;i<4096;i++)try{localStorage.setItem(`zzpad${n}-${i}`,'x'.repeat(n))}catch(e){break}
  await WL.records.reliablePut(m);return m.id;
 });
 await W.poll(()=>fetch(B+'/api/terminal/records').then(r=>r.json()),j=>(j.items||[]).some(x=>x.id===id),8000);
 rec('前提: 写しはいっぱいで、記録は本体と端末の控えにだけ在る',await page.evaluate(i=>!(JSON.parse(localStorage.getItem('MeasurementLocalMirrorV31')||'{}'))[i],id));

 /* ---------- ① 読むときだけ失敗した ---------- */
 await page.evaluate(()=>{window.zzNext=3;return WL.records.openMeasurement(S.rows[0]).catch(()=>{})});await idle();
 rec('読むときだけ失敗しても、空の記録で上書きしない',await thick()===1.234,String(await thick()));

 /* ---------- ①② 本体を読めない ---------- */
 await go();
 await bad('open',true);
 const n=await page.evaluate(async()=>(await WL.records.reliableAll()).length);
 rec('読めないあいだも、一覧の件数が減らない',n===1,`${n}件`);
 await page.evaluate(()=>WL.records.reliableAll());
 rec('読めないことを1回だけ言う',await toasts()===1,`${await toasts()}回`);
 await page.evaluate(()=>WL.records.openMeasurement(S.rows[0]).catch(()=>{}));await idle();
 const shown=await page.evaluate(()=>S.measure&&S.measure.measurements.thickness[0][0]);
 rec('測定を開くと、入れてあった測定値で再開する',shown===1.234,String(shown));
 await bad('open',false);
 rec('読めるように戻ったあとも、測定値が残っている',await thick()===1.234,String(await thick()));

 /* ---------- ④ 控えも読めない ---------- */
 await go();await bad('open',true);spare=false;
 const why=await page.evaluate(()=>WL.records.openMeasurement(S.rows[0]).then(()=>'',e=>e.message));
 rec('どこからも読めなければ、測定を始めずに理由を言う',/測定データを読めません/.test(why)&&await page.evaluate(()=>document.getElementById('measureModal').hidden),why||'（何も言わない）');
 await bad('open',false);spare=true;
 rec('そのときも測定値は残っている',await thick()===1.234,String(await thick()));

 /* ---------- ③ 本体への書込だけ失敗した ---------- */
 await page.evaluate(()=>Object.keys(localStorage).filter(k=>k.startsWith('zzpad')).forEach(k=>localStorage.removeItem(k)));
 await bad('put',true);
 await page.evaluate(async i=>{const m=await WL.records.reliableGet(i);m.updatedAt=new Date(Date.now()+1000).toISOString();m.measurements.thickness[0][0]=2.345;await WL.records.reliablePut(m)},id);
 await bad('put',false);
 rec('本体に古い版が残っても、新しいほうを出す',await thick()===2.345,String(await thick()));

 /* ---------- ⑤ データの引継ぎ ---------- */
 share=true;const lot='LR-IMP-1',old=await page.evaluate(async l=>{
  const m=WL.measureView.ensureMeasureShape(WL.measureView.blankMeasure(S.rows[1]));m.id=l;m.basic.lotNo=l;m.status='編集中';m.updatedAt='2026-01-01T00:00:00.000Z';
  await WL.records.backupRecord(m);return m;
 },lot);
 await page.evaluate(()=>document.getElementById('openMasterMaint').click());await idle();
 await page.evaluate(()=>document.querySelector('#masterMaintNav [data-master="importBackup"]').click());
 await page.waitForSelector(`#mmImpList [data-imp-id="${lot}"]`,{timeout:15000});
 await page.evaluate(async m=>{m.updatedAt=new Date().toISOString();await WL.records.reliablePut(m)},old);
 await page.check(`#mmImpList [data-imp-id="${lot}"]`);await page.click('#mmImpRun');
 await page.waitForSelector('#appConfirmModal:not([hidden])',{timeout:8000});
 const said=await page.evaluate(()=>document.querySelector('#appConfirmModal').textContent.replace(/\s+/g,' '));
 rec('引継ぎ: 一覧を読んだ後にできた記録も「上書き」と数える',/上書き: ?1件/.test(said),said.slice(0,160));
 rec('引継ぎ: この端末のほうが新しければ、古い内容に戻ると言う',/この端末のほうが新しい/.test(said),said.slice(0,220));
 await page.keyboard.press('Escape');
},{mode:'edit'});
