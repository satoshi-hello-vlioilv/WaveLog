/* test_clockskew.js: PC の時計がずれていても、続きを書いた版がいちばん新しい（§9.875）。
   物差し: この画面の時計だけを10分遅らせ、時計の合っている別の PC が書いた記録の続きを書く。続きの版が「後の版」と読まれるか、
     開き直しても続きが残るか、相手の PC が続きを古い版で置き換えないかを見る。 */
'use strict';
const {run,HOME}=require('./lib/harness.js');
const path=require('path'),{DatabaseSync}=require('node:sqlite');
const EQ='テスト設備A',FILE=path.join(HOME,'db/records.sqlite3'),LATE=10*60*1000;
run('test_clockskew: 時計の遅れた PC で書いた続きが、古い版に負けない（§9.875）',async({page,rec,B,W,idle})=>{
 const db=f=>{const c=new DatabaseSync(FILE);try{return f(c)}finally{c.close()}};
 await page.addInitScript(([e,late])=>{localStorage.setItem('AccessMeasurementConfiguredEquipment',e);
  const D=Date;window.Date=class extends D{constructor(...a){super(...(a.length?a:[D.now()-late]))}static now(){return D.now()-late}};},[EQ,LATE]);
 const boot=async()=>{await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle()};
 await boot();
 const skew=await page.evaluate(()=>Date.now())-Date.now();
 rec('前提: この画面の時計だけが10分遅れている',Math.abs(skew+LATE)<5000,`${Math.round(skew/1000)}秒`);
 const row=(await (await fetch(B+'/api/table?'+new URLSearchParams({db:'SIKALOTNOW',table:'仕掛',page:1,page_size:1,include_hidden:1,
  filters:JSON.stringify([{column:'設備名',op:'contains',value:EQ}])}))).json()).rows[0];
 const id=await page.evaluate(r=>WL.base.lotKey(r),row);
 const local=()=>page.evaluate(id=>WL.records.reliableGet(id).then(m=>m&&{v:m.measurements.width?.[0]?.[0]||'',at:m.updatedAt,st:m.syncState?.status}),id);
 const shared=()=>db(c=>{const r=c.prepare('SELECT [更新時刻ISO] at,[更新端末名] pc,[ペイロード] j FROM [Web測定バックアップ] WHERE [記録ID]=?').get(id);return r&&{at:r.at,pc:r.pc,v:JSON.parse(r.j).measurements.width?.[0]?.[0]||''}});
 const synced=()=>W.poll(local,x=>x?.st==='synced',8000);
 const save=v=>page.evaluate(v=>{S.measure.measurements.width=[[v]];return WL.records.saveLocal('編集中')},v);
 await page.evaluate(R=>WL.records.openMeasurement(R),row);await idle();await synced();
 /* 時計の合っている別の PC が書いた版。 */
 const at=new Date().toISOString();
 db(c=>{const r=c.prepare('SELECT * FROM [Web測定バックアップ] WHERE [記録ID]=?').get(id),m=JSON.parse(r['ペイロード']);m.updatedAt=at;m.measurements={...m.measurements,width:[['相手']]};
  c.prepare('UPDATE [Web測定バックアップ] SET [ペイロード]=?,[更新時刻ISO]=?,[更新者ID]=?,[更新端末名]=? WHERE [記録ID]=?').run(JSON.stringify(m),at,'田中','SLIT2-PC',id)});
 await boot();await page.evaluate(R=>WL.records.openMeasurement(R),row);await idle();
 rec('前提: 相手の版を取り込んで開いた',(await local()).v==='相手',JSON.stringify(await local()));
 await save('続き');await synced();await idle();
 const s=shared();
 rec('続きは共有に届く',s.v==='続き',JSON.stringify(s));
 rec('続きの版の時刻は、元の版より後になる',s.at>at,`元 ${at} → 続き ${s.at}`);
 const back=await page.evaluate(([row,at])=>WL.recordVersion.remoteIsNewer(row,{updatedAt:at}),[{record_updated_at:s.at},at]);
 rec('相手の PC から見て、続きが新しい版と読める（読めないと、相手の PC が古い版を送り直す）',back===true,String(back));
 await boot();await idle();
 rec('アプリを開き直しても、続きが残る',(await local())?.v==='続き',JSON.stringify(await local()));
 await page.evaluate(R=>WL.records.openMeasurement(R),row);await idle();
 rec('開き直した画面にも、続きが出る',await page.evaluate(()=>S.measure.measurements.width[0][0])==='続き',await page.evaluate(()=>S.measure.measurements.width[0][0]));
 /* 控えと入れ替える: 相手がまた書き、この PC の保存で控えへ回った版を、いまの記録へ戻す。 */
 const at2=new Date().toISOString();
 db(c=>{const r=c.prepare('SELECT * FROM [Web測定バックアップ] WHERE [記録ID]=?').get(id),m=JSON.parse(r['ペイロード']);m.updatedAt=at2;m.measurements={...m.measurements,width:[['相手2']]};
  c.prepare('UPDATE [Web測定バックアップ] SET [ペイロード]=?,[更新時刻ISO]=?,[更新者ID]=?,[更新端末名]=? WHERE [記録ID]=?').run(JSON.stringify(m),at2,'田中','SLIT2-PC',id)});
 await save('この PC');await synced();await idle();
 await page.evaluate(k=>WL.records.restoreKept(k),{id,pc:'SLIT2-PC',at:at2});
 const swapped=shared();
 rec('控えと入れ替えた版の時刻は、控えの版より後になる',swapped.v==='相手2'&&swapped.at>at2,`控え ${at2} → ${JSON.stringify(swapped)}`);
 await boot();await idle();
 rec('アプリを開き直しても、入れ替えた記録のまま',(await local())?.v==='相手2',JSON.stringify(await local()));
 /* 完了した記録を再編集する: 時計の合っている PC が完了にした版を開く。 */
 const at3=new Date().toISOString();
 db(c=>{const r=c.prepare('SELECT * FROM [Web測定バックアップ] WHERE [記録ID]=?').get(id),m=JSON.parse(r['ペイロード']);m.updatedAt=at3;m.status='完了';
  c.prepare("UPDATE [Web測定バックアップ] SET [ペイロード]=?,[更新時刻ISO]=?,[状態]='完了',[更新者ID]=?,[更新端末名]=? WHERE [記録ID]=?").run(JSON.stringify(m),at3,'田中','SLIT2-PC',id)});
 const open=page.evaluate(R=>WL.records.openMeasurement(R).then(()=>{}),row);
 await page.waitForSelector('#appConfirmModal:not([hidden])');await page.click('#appConfirmOk');await open;await idle();
 const re=await page.evaluate(id=>WL.records.reliableGet(id).then(m=>({st:m.status,at:m.updatedAt})),id);
 rec('再編集にした版の時刻は、完了の版より後になる',re.st==='編集中'&&re.at>at3,`完了 ${at3} → ${JSON.stringify(re)}`);
},{mode:'edit',viewport:{width:1728,height:1030}});
