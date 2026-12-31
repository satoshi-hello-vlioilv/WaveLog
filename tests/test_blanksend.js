/* test_blanksend.js: 値の入っていない記録を、別の PC の測定済みの記録と入れ替えない（§9.877）。
   物差し: 共有を読めないあいだに、別の PC で測定済みのロットを新しく開く。つながって送り直したあとの共有の中身を見る。
     ① 開いただけ → 測定済みのまま・この PC もその記録になる ② 開いたまま値が無い → 送らない ③ 値を入れた → 送る（前の記録は控えに残る） */
'use strict';
const {run,HOME}=require('./lib/harness.js');
const path=require('path'),{DatabaseSync}=require('node:sqlite');
const EQ='テスト設備A',FILE=path.join(HOME,'db/records.sqlite3');
run('test_blanksend: 値の無い記録で、測定済みの記録を入れ替えない（§9.877）',async({page,rec,B,W,idle})=>{
 const db=f=>{const c=new DatabaseSync(FILE);try{return f(c)}finally{c.close()}};
 let cut=false;
 await page.route('**/api/measurement/backup**',r=>{
  if(cut&&/backup(\/get.*)?$/.test(r.request().url()))return r.fulfill({status:503,contentType:'application/json',body:JSON.stringify({error:'試験: 共有につながりません'})});
  return r.continue().catch(()=>{});
 });
 await page.addInitScript(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
 const boot=async()=>{await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle()};
 await boot();
 const lots=await page.evaluate(async eq=>{
  const j=await(await fetch('/api/table?'+new URLSearchParams({db:'SIKALOTNOW',table:'仕掛',page:1,page_size:50,include_hidden:1}))).json();
  return j.rows.filter(x=>String(x['設備名']||x['BOX設計_設備名']||'').includes(eq)&&!WL.split.hasSplit(x)).slice(0,3).map(row=>({row,id:WL.base.lotKey(row)}));
 },EQ);
 rec('前提: 試すロットが3つある',lots.length===3,String(lots.length));if(lots.length<3)return;
 const shared=id=>db(c=>{const r=c.prepare('SELECT [状態] st,[更新端末名] pc,[ペイロード] j FROM [Web測定バックアップ] WHERE [記録ID]=?').get(id);return r&&{st:r.st,pc:r.pc,v:JSON.parse(r.j).measurements.width?.[0]?.[0]||''}});
 const kept=id=>db(c=>c.prepare("SELECT count(*) n FROM sqlite_master WHERE name='Web測定の控え'").get().n?c.prepare('SELECT count(*) n FROM [Web測定の控え] WHERE [記録ID]=?').get(id).n:0);
 const local=id=>page.evaluate(id=>WL.records.reliableGet(id).then(m=>m&&{st:m.status,v:m.measurements.width?.[0]?.[0]||'',sync:m.syncState?.status}),id);
 const open=async({row},yes)=>{
  const done=page.evaluate(R=>WL.records.openMeasurement(R).then(()=>{}),row);
  if(yes){await page.waitForSelector('#appConfirmModal:not([hidden])');await page.click('#appConfirmOk')}
  await done;await idle();
 };
 const close=async()=>{await page.evaluate(()=>WL.records.closeMeasureModal());await idle()};
 /* 別の PC が、共有を読めないあいだに測り終えた記録を作る（この PC で1度作り、書いた端末を変えて、手元からは消す）。 */
 const other=async lot=>{
  await open(lot);await W.poll(()=>local(lot.id),x=>x?.sync==='synced',8000);await close();
  const at=new Date().toISOString();
  db(c=>{const r=c.prepare('SELECT * FROM [Web測定バックアップ] WHERE [記録ID]=?').get(lot.id),m=JSON.parse(r['ペイロード']);m.updatedAt=at;m.status='完了';m.measurements={...m.measurements,width:[['相手']]};
   c.prepare("UPDATE [Web測定バックアップ] SET [ペイロード]=?,[更新時刻ISO]=?,[状態]='完了',[更新者ID]='田中',[更新端末名]='SLIT2-PC' WHERE [記録ID]=?").run(JSON.stringify(m),at,lot.id)});
 };
 for(const lot of lots)await other(lot);
 /* 手元の3件だけを消す（共有は残す）。 */
 await page.evaluate(async ids=>{const d=await new Promise((ok,no)=>{const r=indexedDB.open('MeasurementLocal',1);r.onsuccess=()=>ok(r.result);r.onerror=()=>no(r.error)});
  await new Promise(ok=>{const t=d.transaction('lots','readwrite');ids.forEach(i=>t.objectStore('lots').delete(i));t.oncomplete=ok});d.close();
  localStorage.removeItem('MeasurementLocalMirrorV31');await WL.terminalStore.deleteRecords(ids,'2000-01-01T00:00:00.000Z')},lots.map(x=>x.id));
 await boot();
 rec('前提: この PC には3件とも無く、共有には相手の測定済みがある',(await Promise.all(lots.map(x=>local(x.id)))).every(x=>!x)&&lots.every(x=>shared(x.id).v==='相手'),JSON.stringify(shared(lots[0].id)));
 const send=async()=>{await page.evaluate(()=>WL.records.syncPendingRecords({silent:true}));await idle()};
 /* ① 開いただけで閉じる。 */
 cut=true;await open(lots[0],true);await close();cut=false;await send();
 let s=shared(lots[0].id),l=await local(lots[0].id);
 rec('① 開いただけの記録は、別の PC の測定済みの記録と入れ替わらない',s.v==='相手'&&s.st==='完了'&&s.pc==='SLIT2-PC',JSON.stringify(s));
 rec('① 開いただけの記録は片付き、「未送信」に残らない',!l||l.v==='相手',JSON.stringify(l));
 await boot();await send();l=await local(lots[0].id);s=shared(lots[0].id);
 rec('① アプリを開き直しても、空の記録は戻らない・共有も測定済みのまま',(!l||l.v==='相手')&&s.v==='相手',JSON.stringify([l,s]));
 const seen=await page.evaluate(id=>WL.records.latestRecordById(id).then(m=>({st:m.status,v:m.measurements.width[0][0]})),lots[0].id);
 rec('① 次に開くと、別の PC の測定済みの記録が出る',seen.v==='相手'&&seen.st==='完了',JSON.stringify(seen));
 await boot();l=await local(lots[0].id);s=shared(lots[0].id);
 rec('① そのあと開き直しても同じ',(!l||l.v==='相手')&&s.v==='相手',JSON.stringify([l,s]));
 /* ② 開いたまま。 */
 cut=true;await open(lots[1],true);cut=false;await send();
 s=shared(lots[1].id);l=await local(lots[1].id);
 rec('② 測定画面を開いたまま値が無いあいだは、入れ替えない',s.v==='相手'&&s.pc==='SLIT2-PC',JSON.stringify(s));
 rec('② 開いている画面の記録は、足元から差し替えない',await page.evaluate(id=>S.measure?.id===id&&S.measure.status==='編集中',lots[1].id),JSON.stringify(l));
 /* ③ その画面で値を入れる。 */
 await page.evaluate(()=>{S.measure.measurements.width=[['こちら']];return WL.records.saveLocal('編集中')});
 await W.poll(()=>local(lots[1].id),x=>x?.sync==='synced',8000);await idle();
 s=shared(lots[1].id);
 rec('③ 値を入れたら共有へ送る（測った物を止めない）',s.v==='こちら',JSON.stringify(s));
 rec('③ 前の測定済みの記録は控えに残る',kept(lots[1].id)===1,String(kept(lots[1].id)));
 await close();
 /* ④ 共有に相手の記録が無い、ふつうの測り始め。 */
 db(c=>c.prepare('DELETE FROM [Web測定バックアップ] WHERE [記録ID]=?').run(lots[2].id));
 await open(lots[2]);await W.poll(()=>local(lots[2].id),x=>x?.sync==='synced',8000);await idle();
 rec('④ 共有に無いロットは、開いた時点で共有に載る（測り始めたことが見える）',shared(lots[2].id)?.st==='編集中',JSON.stringify(shared(lots[2].id)));
},{mode:'edit',viewport:{width:1728,height:1030}});
