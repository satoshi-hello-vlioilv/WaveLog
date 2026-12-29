/* test_reckeepui.js: 別の PC が書いた記録と入れ替わるときは、前の記録を控えに残して知らせる（§9.867）。
   物差し: 共有の行を「別の PC が書いた版」に書き換え、画面から保存したあと、別の PC の中身が置き場に残っているか。
     知っている版（いま取り込んで続きを書いた版）と入れ替わるだけなら、控えも知らせも出さない */
'use strict';
const {run,HOME}=require('./lib/harness.js');
const path=require('path'),{DatabaseSync}=require('node:sqlite');
const EQ='テスト設備A',FILE=path.join(HOME,'db/records.sqlite3');
run('test_reckeepui: 別の PC の記録を、知らないまま消さない（§9.867）',async({page,rec,B,W,idle})=>{
 const db=f=>{const c=new DatabaseSync(FILE);try{return f(c)}finally{c.close()}};
 await page.addInitScript(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
 const boot=async()=>{await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle()};
 await boot();
 const row=(await (await fetch(B+'/api/table?'+new URLSearchParams({db:'SIKALOTNOW',table:'仕掛',page:1,page_size:1,include_hidden:1,
  filters:JSON.stringify([{column:'設備名',op:'contains',value:EQ}])}))).json()).rows[0];
 const id=await page.evaluate(r=>WL.base.lotKey(r),row);
 const kept=()=>db(c=>c.prepare("SELECT name FROM sqlite_master WHERE name='Web測定の控え'").get()?c.prepare('SELECT * FROM [Web測定の控え] WHERE [記録ID]=?').all(id):[]);
 const widthOf=r=>{try{return JSON.parse(r['ペイロード']).measurements.width[0][0]}catch(e){return '読めない: '+e.message}};
 const mine=()=>page.evaluate(id=>WL.records.reliableGet(id),id);
 const sent=()=>W.poll(mine,m=>m?.syncState?.status==='synced'&&m.sharedAt===m.updatedAt,15000);
 /* 別の PC（SLIT2-PC・田中）が続きを書いて送った形。 */
 const other=(width,sec)=>db(c=>{const r=c.prepare('SELECT * FROM [Web測定バックアップ] WHERE [記録ID]=?').get(id),at=new Date(Date.now()+sec*1000).toISOString();
  const m=JSON.parse(r['ペイロード']);m.updatedAt=at;m.measurements={...m.measurements,width:[[width]]};
  c.prepare('UPDATE [Web測定バックアップ] SET [ペイロード]=?,[更新時刻ISO]=?,[更新者ID]=?,[更新端末名]=? WHERE [記録ID]=?').run(JSON.stringify(m),at,'田中','SLIT2-PC',id);return at});
 const save=()=>page.evaluate(()=>WL.records.saveLocal('編集中'));
 const toast=()=>page.evaluate(()=>[...document.querySelectorAll('.toast,.wl-toast,#toast,[class*="toast"]')].filter(e=>e.offsetWidth).map(e=>e.textContent).join(' '));

 await page.evaluate(R=>WL.records.openMeasurement(R),row);await idle();
 const first=await sent();
 rec('保存して送ると、どの版が共有に在るかを記録が持つ',first?.sharedAt===first?.updatedAt&&!!first?.sharedAt,JSON.stringify([first?.sharedAt,first?.updatedAt]));
 rec('自分だけで続けて保存しても、控えは出来ない',(await save(),await sent(),kept().length===0),String(kept().length));

 const at=other('123.4',-1);
 await save();await sent();
 const k=kept();
 rec('開いたままの画面から保存しても、別の PC が進めた中身が控えに残る',k.length===1&&widthOf(k[0])==='123.4'&&k[0]['更新時刻ISO']===at,JSON.stringify(k.map(x=>[x['更新端末名'],widthOf(x)])));
 const say=await toast();
 rec('入れ替わったことを、どの PC・誰・状態と一緒に知らせる',/別の PC の記録と入れ替わりました/.test(say)&&/SLIT2-PC（田中）/.test(say)&&/編集中/.test(say)&&/控え/.test(say),say.slice(0,200));

 /* 2台が同じロットを開いたまま、手を止めるたびに保存が走る形（§9.872）。 */
 const cards=()=>page.evaluate(()=>[...document.querySelectorAll('#toastArea .toast:not(.out)')].filter(e=>/入れ替わりました/.test(e.textContent)).map(e=>e.textContent));
 for(const w of ['124','125','126']){other(w,-1);await save();await sent()}
 const c4=await cards();
 rec('入れ替わりが続いても、知らせは1枚のまま積み重ならない',c4.length===1,`${c4.length}枚`);
 rec('2回目からは、2台で保存していることと、1台に絞ることを言う',/別の PC も同じロット/.test(c4[0])&&/4回目/.test(c4[0])&&/1台だけ/.test(c4[0])&&/SLIT2-PC（田中）/.test(c4[0]),c4[0]);
 const two=await page.evaluate(()=>{const n=()=>document.querySelectorAll('#toastArea .toast:not(.out)').length,b=n();showToast('試し','同じ');showToast('試し','同じ');showToast('試し','違う');return n()-b});
 rec('違う知らせは、今までどおり別々に出る',two===2,`${two}枚`);

 other('200.5',5);await boot();
 await page.evaluate(R=>WL.records.openMeasurement(R),row);await idle();
 const got=await mine();
 rec('前提: 別の PC の続きを取り込んで開いた',got?.measurements?.width?.[0]?.[0]==='200.5',JSON.stringify(got?.measurements?.width?.[0]));
 await W.poll(()=>Date.now()>Date.parse(got.updatedAt),x=>x,10000);   // 別の PC の版は5秒先の時刻で置いた
 await save();await sent();
 rec('取り込んで続きを書いたときは、控えも知らせも増えない',kept().length===1&&!/入れ替わりました/.test(await toast()),String(kept().length));
},{mode:'edit',viewport:{width:1728,height:1030}});
