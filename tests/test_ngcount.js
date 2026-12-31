/* test_ngcount.js: 保存で変えた中身は、共有と端末の控えにも同じ中身で届く（§9.876）。
   物差し: 「NG登録」を2回押し、そのたびに NG回数が 端末・共有・端末の控え の3か所で同じか。完了した記録を再編集にしたことが、
     一覧を開かなくても共有へ届くか。 */
'use strict';
const {run,HOME}=require('./lib/harness.js');
const path=require('path'),{DatabaseSync}=require('node:sqlite');
const EQ='テスト設備A',FILE=path.join(HOME,'db/records.sqlite3');
run('test_ngcount: 保存で変えた中身が、共有と端末の控えにも届く（§9.876）',async({page,rec,B,W,idle})=>{
 await page.addInitScript(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 const row=(await (await fetch(B+'/api/table?'+new URLSearchParams({db:'SIKALOTNOW',table:'仕掛',page:1,page_size:1,include_hidden:1,
  filters:JSON.stringify([{column:'設備名',op:'contains',value:EQ}])}))).json()).rows[0];
 const id=await page.evaluate(r=>WL.base.lotKey(r),row);
 const shared=()=>{const c=new DatabaseSync(FILE);try{const r=c.prepare('SELECT [状態] st,[ペイロード] j FROM [Web測定バックアップ] WHERE [記録ID]=?').get(id);return r&&{st:r.st,n:JSON.parse(r.j).settings.ngCount||0,at:JSON.parse(r.j).settings.ngLastAt||''}}finally{c.close()}};
 const local=()=>page.evaluate(id=>WL.records.reliableGet(id).then(m=>({st:m.status,n:m.settings.ngCount||0,sync:m.syncState?.status})),id);
 const spare=()=>page.evaluate(id=>WL.terminalStore.records([id]).then(x=>({st:x[0].record.status,n:x[0].record.settings.ngCount||0})),id);
 const settled=()=>W.poll(local,x=>x.sync==='synced',8000);
 await page.evaluate(R=>WL.records.openMeasurement(R),row);await idle();await settled();
 for(const n of [1,2]){
  await page.evaluate(()=>WL.measureNg.register());
  await W.poll(local,x=>x.n===n,8000);await settled();await idle();
  const [l,s,t]=[await local(),shared(),await spare()];
  rec(`NG登録 ${n}回目: 端末の記録は ${n}回`,l.n===n&&l.st==='測定値NG',JSON.stringify(l));
  rec(`NG登録 ${n}回目: 共有の記録も ${n}回（ほかの PC と帳票が読む数）`,s.n===n&&s.st==='測定値NG',JSON.stringify(s));
  rec(`NG登録 ${n}回目: 端末の控えも ${n}回`,t.n===n,JSON.stringify(t));
 }
 rec('NG登録の時刻も共有に入る（15分に1回までの制限が、開き直しても・ほかの PC でも効く）',Date.now()-Date.parse(shared().at)<60000,JSON.stringify(shared()));
 /* 完了 → 再編集。 */
 await page.evaluate(()=>WL.records.saveLocal('完了'));await settled();await idle();
 rec('前提: 共有は完了',shared().st==='完了',JSON.stringify(shared()));
 const open=page.evaluate(R=>WL.records.openMeasurement(R).then(()=>{}),row);
 await page.waitForSelector('#appConfirmModal:not([hidden])');await page.click('#appConfirmOk');await open;await idle();
 rec('再編集にした記録は、端末で編集中',(await local()).st==='編集中',JSON.stringify(await local()));
 rec('再編集にしたことが共有にも届く（届かないと、ほかの PC には完了のまま）',shared().st==='編集中',JSON.stringify(shared()));
},{mode:'edit',viewport:{width:1728,height:1030}});
