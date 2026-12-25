/* データ一覧とスケジュール実績の食い違い(§9.52)の検証 */
const B='http://127.0.0.1:5029';
const setMode=async m=>{await fetch(B+'/api/access-mode',{method:'POST',
 headers:{'Content-Type':'application/json'},body:JSON.stringify({mode:m})})};
const put=async(id,lot,cast,startMin,endMin,status)=>{
 const now=Date.now();
 const payload={basic:{lotNo:lot,castingNo:cast,mfgMaterial:'A5052',mfgTemper:'H34',
   purposeName:'一般用材',inspectionNo:'K'+lot.slice(1)},
  settings:{registeredEquipment:'テスト設備A',operator:'田中'},
  workTime:{startAt:new Date(now-startMin*60000).toISOString(),
            endAt:endMin===null?null:new Date(now-endMin*60000).toISOString()}};
 await fetch(B+'/api/measurement/backup',{method:'POST',headers:{'Content-Type':'application/json'},
  body:JSON.stringify({id,equipment:'テスト設備A',lotNo:lot,inspectionNo:'K'+lot.slice(1),
   castingNo:cast,status,codec:'json-full-v32',payload:JSON.stringify(payload)})});
};
const backupIds=async()=>{
 const r=await fetch(B+'/api/measurement/backup/list').then(x=>x.json());
 return (r.items||[]).map(i=>i.id);
};
/* 待ちは「時間」ではなく「条件」（§9.102・3-15 ③・§9.347）。骨組み
   （起動・rec・pageerror・素のダイアログ・集計・閉じる）は tests/lib/harness.js。
   置き換え前後で全PASS行（測った値ごと）を突き合わせてある。 */
const {run}=require('./lib/harness.js');
run('test_orphan: 孤児になった記録の始末',async({page,rec,W,idle,paint})=>{
 await setMode('edit');

 const openSchedule=async()=>{
  await page.goto(B+'/',{waitUntil:'domcontentloaded'});
  await page.waitForSelector('#openSchedule',{timeout:15000});
  await page.evaluate(()=>localStorage.setItem('AccessMeasurementConfiguredEquipment','テスト設備A'));
  await page.reload({waitUntil:'domcontentloaded'});
  await page.waitForSelector('#openSchedule',{timeout:15000});
  await W.booted(page);
  await page.click('#openSchedule');
  await page.waitForSelector('.sc-row-line',{timeout:15000});
  await W.settleFlags(page);await idle();
 };
 const rowsFor=async lot=>page.$$eval('.sc-row-line',(ns,l)=>ns
   .filter(n=>(n.querySelector('.sc-row-title')?.textContent||'').includes(l))
   .map(n=>({cat:(n.querySelector('.sc-row-cat')?.textContent||'').replace(/[▶✓○⛔\s]/g,'')})),lot);

 // ---- (1) 端末に無いバックアップがスケジュールに「作業中」で出る(再現) ----
 await put('orphan-run','P9001','C9001',40,null,'編集中');
 await openSchedule();
 let r1=await rowsFor('P9001');
 rec('端末に無いバックアップでも実績としてスケジュールに出る(再現)',
   r1.length>0&&r1.some(x=>/作業中/.test(x.cat)),JSON.stringify(r1));

 // ---- (2) バックアップ削除APIで消える ----
 const del=await page.evaluate(async()=>{
  const r=await fetch('/api/measurement/backup/delete',{method:'POST',
   headers:{'Content-Type':'application/json'},body:JSON.stringify({ids:['orphan-run']})});
  return {status:r.status,body:await r.json()};
 });
 rec('バックアップ削除APIが行を消せる',del.status===200&&del.body.deleted===1,JSON.stringify(del.body));
 rec('削除したIDがバックアップ一覧から消える',!(await backupIds()).includes('orphan-run'));
 await openSchedule();
 r1=await rowsFor('P9001');
 rec('削除後はスケジュールからも消える',r1.length===0,JSON.stringify(r1));

 // ---- (3) 終了時刻が無くても「完了」なら作業中にしない ----
 await put('done-noend','P9002','C9002',300,null,'完了');
 await openSchedule();
 const r2=await rowsFor('P9002');
 rec('終了時刻が無くても状態が完了なら「完了」で出る(作業中にしない)',
   r2.length>0&&r2.every(x=>/完了/.test(x.cat))&&!r2.some(x=>/作業中/.test(x.cat)),JSON.stringify(r2));

 // NG扱いも終端として扱う
 await put('ng-noend','P9003','C9003',260,null,'測定値NG');
 await openSchedule();
 const r3=await rowsFor('P9003');
 rec('測定値NGも終端として扱う(作業中にしない)',
   r3.length>0&&!r3.some(x=>/作業中/.test(x.cat)),JSON.stringify(r3));

 // ---- (4) データ一覧からの削除がバックアップへ伝わる ----
 await page.evaluate(async()=>{
  // 端末内(IndexedDB)へ1件作り、バックアップも作る
  const id='local-del-1';
  const m={id,status:'編集中',updatedAt:new Date().toISOString(),
   basic:{lotNo:'P9004',castingNo:'C9004',mfgMaterial:'A5052',inspectionNo:'K9004'},
   settings:{registeredEquipment:'テスト設備A'},
   workTime:{startAt:new Date(Date.now()-30*60000).toISOString(),endAt:null}};
  await WL.records.reliablePut(m);
  await WL.records.backupRecord(m);
 });
 await idle();
 rec('端末内保存でバックアップにも行ができる',(await backupIds()).includes('local-del-1'));
 await page.evaluate(async()=>{await WL.records.reliableDelete('local-del-1')});
 await idle();
 rec('データ一覧から削除するとバックアップからも消える(本体の修正)',
   !(await backupIds()).includes('local-del-1'));

 // ---- (5) 通信できなかった分は控えて次回消す ----
 await put('pending-del','P9005','C9005',20,null,'編集中');
 await page.route('**/api/measurement/backup/delete',r=>r.abort());
 await page.evaluate(async()=>{await WL.records.reliableDelete('pending-del')});
 await idle();
 const stillThere=(await backupIds()).includes('pending-del');
 const queued=await page.evaluate(()=>JSON.parse(localStorage.getItem('WaveLogPendingBackupDeleteV1')||'[]'));
 rec('サーバーへ届かないと削除は保留になる',stillThere&&queued.some(x=>x.id==='pending-del'&&x.at),JSON.stringify(queued));
 await page.unroute('**/api/measurement/backup/delete');
 await page.evaluate(async()=>{await WL.records.flushPendingBackupDeletes()});
 await idle();
 rec('通信が戻ると保留分をまとめて消す',!(await backupIds()).includes('pending-del'),
   JSON.stringify(await page.evaluate(()=>JSON.parse(localStorage.getItem('WaveLogPendingBackupDeleteV1')||'[]'))));

 // ---- (5b) サーバーが「消し切れていない」と答えたときも控え、測り直した記録は消さない（§9.846） ----
 await put('unsettled-del','P9007','C9007',20,null,'編集中');
 await page.route('**/api/measurement/backup/delete',r=>r.fulfill({status:503,contentType:'application/json',
  body:JSON.stringify({error:'測定データの置き場を確かめられません',kind:'unsettled',deleted:0,requested:1})}));
 await page.evaluate(async()=>{await WL.records.reliableDelete('unsettled-del')});
 const said=await page.evaluate(()=>document.body.innerText);
 rec('消し切れていないときは、この端末から消えただけだと言う',/この端末からは消しました/.test(said)&&/自動で/.test(said),(said.match(/この端末からは.{0,80}/s)||[''])[0]);
 await page.unroute('**/api/measurement/backup/delete');
 // 同じロットを測り直す（記録IDは同じ）→ 控えの消し直しが走っても、新しい記録は残る
 await page.evaluate(async()=>{
  const m={id:'unsettled-del',status:'編集中',updatedAt:new Date(Date.now()+1000).toISOString(),
   basic:{lotNo:'P9007',castingNo:'C9007'},settings:{registeredEquipment:'テスト設備A'},workTime:{}};
  await WL.records.reliablePut(m);await WL.records.backupRecord(m);await WL.records.flushPendingBackupDeletes();
 });
 rec('控えの消し直しは、測り直した新しい記録を共有から消さない',(await backupIds()).includes('unsettled-del'),'');
 rec('消し直しが済んだら控えは残らない',await page.evaluate(()=>JSON.parse(localStorage.getItem('WaveLogPendingBackupDeleteV1')||'[]').length===0),'');

 // ---- (6) データ引継ぎ画面で「端末内に無い」行が分かる ----
 await put('orphan-view','P9006','C9006',15,null,'編集中');
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});
 await page.waitForSelector('#openMasterMaint',{timeout:15000});
 await page.click('#openMasterMaint');
 await page.waitForSelector('#masterMaintForm',{timeout:10000});
 await page.evaluate(()=>{
  const t=[...document.querySelectorAll('#masterMaintNav [data-master]')]
   .find(x=>(x.querySelector('.mm-nav-label')||x).textContent.trim()==='データ引継ぎ');
  if(t)t.click();
 });
 await idle(400,15000);
 /* §9.601: 表は札で絞る（「この端末に無い」は橙の数）・食い違いの説明は札の行の右の一言・消すは頭の ⋯ の先（行ごと・取り込むの隣に置かない）。 */
 await page.waitForSelector('#mmImpList .mm-row.mm-imp-row',{timeout:15000});
 const view=await page.evaluate(()=>({
  orphanRows:document.querySelectorAll('#mmImpList .mm-row.is-orphan').length,
  missTab:(document.querySelector('#mmImpList [data-set-ltab="miss"] .mm-ltab-b.is-warn')||{}).textContent||'',
  note:(document.querySelector('#mmImpList .mm-lbar-note')||{}).textContent||'',
  delInRow:document.querySelectorAll('#mmImpList .mm-row button').length,
 }));
 rec('端末内に無いバックアップを一覧で色分けし、札が橙の数で言う',view.orphanRows>0&&/^[1-9]/.test(view.missTab),JSON.stringify(view));
 rec('食い違いの説明を画面に出す（予定にだけ作業中が出る元）',/作業中/.test(view.note),view.note);
 rec('行ごとに消すボタンを置かない',view.delInRow===0,JSON.stringify(view));
 // 札で絞って、見えている行をまとめて選べる
 await page.click('#mmImpList [data-set-ltab="miss"]');
 await W.until(page,()=>!!document.querySelector('#mmImpList [data-set-ltab="miss"].is-on'),null,{ms:5000,what:'札「この端末に無い」'});
 const missOnly=await page.evaluate(()=>[...document.querySelectorAll('#mmImpList .mm-row.mm-imp-row')].every(r=>r.classList.contains('is-orphan')));
 rec('札「この端末に無い」で端末に無い行だけに絞れる',missOnly);
 // 選んで、頭の ⋯ から消せる
 await page.click('#mmImpList [data-imp-id="orphan-view"]');
 await W.until(page,()=>/1件を選択中/.test((document.querySelector('#mmImpPreview')||{}).textContent||''),null,{ms:5000,what:'選んだ件数'});
 await page.click('#masterMaintMore');
 await page.waitForSelector('#mmActMenu [data-imp-act="delete"]',{state:'visible',timeout:5000});
 const isDanger=await page.evaluate(()=>document.querySelector('#mmActMenu [data-imp-act="delete"]').classList.contains('is-danger'));
 rec('消すは ⋯ の中の危ない操作の形',isDanger);
 await page.click('#mmActMenu [data-imp-act="delete"]');
 // 削除はアプリ内の確認モーダル(confirmModal)を通る。OKを押す。
 await page.waitForSelector('#appConfirmOk',{state:'visible',timeout:5000});
 await page.click('#appConfirmOk');
 await idle(400,15000);
 rec('画面から残骸を削除できる',!(await backupIds()).includes('orphan-view'));

 // 後片付け
 await page.evaluate(async()=>{
  await fetch('/api/measurement/backup/delete',{method:'POST',headers:{'Content-Type':'application/json'},
   body:JSON.stringify({ids:['done-noend','ng-noend','orphan-run','pending-del','unsettled-del','orphan-view','local-del-1']})});
 });
});
