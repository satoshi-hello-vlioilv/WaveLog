/* test_reckeepview.js: 別の PC の記録と入れ替わった記録を、控えと見比べて、どちらを残すかを決められる（§9.868）。
   物差し: 控えの在る記録に気づけるか（一覧の印・帯のボタン・いまの記録が消えていても）、違う所を数え落とさないか、
     入れ替えても・そのままにしても、どちらの中身も置き場に残るか、決めたら知らせが止むか */
'use strict';
const {run,HOME}=require('./lib/harness.js');
const path=require('path'),{DatabaseSync}=require('node:sqlite');
const EQ='テスト設備A',FILE=path.join(HOME,'db/records.sqlite3');
run('test_reckeepview: 控えと見比べて、どちらを残すかを決める（§9.868）',async({page,rec,B,W,idle})=>{
 const db=f=>{const c=new DatabaseSync(FILE);try{return f(c)}finally{c.close()}};
 const post=(p,b)=>fetch(B+p,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(b)}).then(r=>r.json());
 await page.addInitScript(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 /* 1件を保存し、その行を`pc`が書いたことにする。 */
 const put=async(id,lot,o)=>{
  const m=await page.evaluate(([id,lot,o,EQ])=>{const m=WL.measureView.ensureMeasureShape({id,status:o.status,updatedAt:o.at,createdAt:o.at,registeredEquipment:EQ,basic:{lotNo:lot},
    settings:{registeredEquipment:EQ,horizontalCount:30,verticalCount:1,operator:o.by,opData:o.op||{}}});
   for(const [k,i,j,v] of o.vals)m.measurements[k][i][j]=v;m.workTime={startAt:o.at,endAt:''};return m},[id,lot,o,EQ]);
  await post('/api/measurement/backup',{id,equipment:EQ,lotNo:lot,status:o.status,codec:'json-full-v32',payload:JSON.stringify(m),created_at:o.at,updated_at_iso:o.at,base_updated_at:'知らない版',user_id:o.by});
  db(c=>c.prepare('UPDATE [Web測定バックアップ] SET [更新端末名]=?,[更新者ID]=? WHERE [記録ID]=?').run(o.pc,o.by,id));
 };
 const wide=(i,n,v)=>Array.from({length:n},(_,j)=>['width',i,j,v]);
 const A={status:'完了',at:'2026-03-01T05:20:00.000Z',pc:'SLIT2-PC',by:'田中',op:{品質メモ:'尾に傷'},vals:[...wide(0,30,'50.00'),...wide(1,30,'50.02')]};
 const N={status:'編集中',at:'2026-03-01T05:35:00.000Z',pc:'SLIT1-PC',by:'山田',vals:[...wide(0,30,'50.0').map(x=>x[2]===4?['width',0,4,'50.09']:x),['burr',0,0,'0.02']]};
 await put('k1','見本A',A);await put('k1','見本A',N);
 await put('k2','見本B',A);await put('k2','見本B',N);
 await put('k3','見本C',A);await put('k3','見本C',N);await post('/api/measurement/backup/delete',{ids:['k3']});
 const kept=id=>db(c=>c.prepare('SELECT * FROM [Web測定の控え] WHERE [記録ID]=?').all(id));
 const live=id=>db(c=>c.prepare('SELECT * FROM [Web測定バックアップ] WHERE [記録ID]=?').get(id));
 const widthOf=r=>{const m=JSON.parse(r['ペイロード']).measurements.width;return m[1][0]||'空'};

 await page.evaluate(()=>WL.records.openRecordsSafe('編集中'));await idle();
 const chips=()=>page.evaluate(()=>[...document.querySelectorAll('#recordList .record-list-row')].filter(r=>/入れ替わり/.test(r.innerText)).map(r=>r.dataset.recId).sort());
 rec('一覧の行に「入れ替わり」の印が出る',JSON.stringify(await chips())==='["k1","k2"]',JSON.stringify(await chips()));
 const entry=()=>page.evaluate(()=>{const b=document.getElementById('recordKeptBtn');return b&&!b.hidden?b.innerText:''});
 rec('上の入口は、いまの記録が削除された物も数える',/3ロット/.test(await entry()),await entry());
 await page.click('.record-list-row[data-rec-id="k1"]');
 const bar=await page.evaluate(()=>[...document.querySelectorAll('#recordActionBar button')].map(b=>[b.textContent,getComputedStyle(b).backgroundColor]));
 const filled=bar.filter(([,c])=>c===bar.find(([t])=>t==='控えと比べる')?.[1]).map(([t])=>t);
 rec('まだ見比べていない記録では、「再開」より「控えと比べる」を勧める（塗りは1つ）',filled.length===1&&filled[0]==='控えと比べる',JSON.stringify(bar));

 await page.click('#recordActionBar .rec-kept');
 const shown=()=>W.until(page,()=>{const m=document.getElementById('recordKeptModal');return !!m&&!m.hidden},null,{ms:8000,what:'見比べる窓が開く'});
 await shown();
 const see=()=>page.evaluate(()=>{const w=document.getElementById('recordKeptModal'),q=s=>[...w.querySelectorAll(s)];
  return {題:w.querySelector('h2').innerText,結論:w.querySelector('.kp-verdict').innerText,だけ:w.querySelector('.kp-lead p+p')?.innerText||'',塗り:q('.kp-foot .is-main').length,升:q('.kp-grid td').length,違う:q('td.kp-diff').length,控えだけ:q('td.kp-kept').length,いまだけ:q('td.kp-now').length,
   ほか:q('.kp-rest tbody tr').map(r=>r.innerText.replace(/\s+/g,' ').trim()),PC:q('.kp-ver:not(.kp-vhead)').map(r=>r.innerText.replace(/\s+/g,' ')),
   はみ出し:q('.kp-body,.kp-grid td,.kp-vers').filter(e=>e.scrollWidth>e.clientWidth+1).length}});
 const one=await see();
 rec('違う値・片方にだけある値を、30条の全部で数え落とさない',one.違う===2&&one.控えだけ===30&&one.いまだけ===1,JSON.stringify(one));
 rec('結論は、控えだけの数といまだけの数を言う（測った値＋操業データ）',/控えにだけ 31か所/.test(one.結論)&&/いまの記録にだけ 1か所/.test(one.結論),one.結論);
 rec('いまの記録にだけある値は、中身まで言う（入れ替えると、いまの記録から無くなる）',/入れ替えると、いまの記録から バリ「0\.02」 が外れます/.test(one.だけ),one.だけ);
 rec('どちらにも片方だけの値があるときは、どちらのボタンも塗って勧めない',one.塗り===0,String(one.塗り));
 rec('数の書き方だけの違い（50.00 と 50.0）は、違うと言わない',one.違う===2,'');
 rec('測定値のほか（オペレータ・品質メモ）の違いも出る',one.ほか.some(t=>/オペレータ.*山田.*田中/.test(t))&&one.ほか.some(t=>/品質メモ.*空.*尾に傷/.test(t)),JSON.stringify(one.ほか));
 rec('どの PC の・誰の記録かが、いまの記録と控えの両方で読める',/SLIT1-PC.*山田/.test(one.PC[0])&&/SLIT2-PC.*田中/.test(one.PC[1]),JSON.stringify(one.PC));
 rec('窓の中に、切れる字・横へはみ出す物が無い',one.はみ出し===0,String(one.はみ出し));

 /* 入れ替える */
 await page.click('#recordKeptModal .kp-swap');
 await W.until(page,()=>document.getElementById('recordKeptModal').hidden,null,{ms:8000,what:'入れ替えて窓が閉じる'});await idle();
 const k1=kept('k1');
 rec('入れ替えると、控えがいまの記録になり、いまの記録は控えに残る',widthOf(live('k1'))==='50.02'&&live('k1')['状態']==='完了'&&k1.length===1&&widthOf(k1[0])==='空',JSON.stringify([widthOf(live('k1')),k1.map(widthOf)]));
 const mine=await page.evaluate(()=>WL.records.reliableGet('k1'));
 rec('この PC の手元の記録も、同じ版になる（次に開いて古い版で上書きしない）',mine?.measurements.width[1][0]==='50.02'&&mine.updatedAt===live('k1')['更新時刻ISO']&&mine.sharedAt===mine.updatedAt,JSON.stringify([mine?.updatedAt,live('k1')['更新時刻ISO'],mine?.sharedAt]));
 rec('決めた記録の印は消え、残りだけを知らせる',JSON.stringify(await chips())==='["k2"]'&&/2ロット/.test(await entry()),JSON.stringify([await chips(),await entry()]));

 /* そのままにする */
 await page.evaluate(()=>WL.recordKept.open('k2'));await shown();
 await page.keyboard.press('Escape');
 rec('閉じただけでは決めたことにしない',(await page.evaluate(()=>document.getElementById('recordKeptModal').hidden))&&kept('k2').every(k=>!k['確かめた日時']),'');
 const before=live('k2')['更新時刻ISO'];
 await page.evaluate(()=>WL.recordKept.open('k2'));await shown();
 await page.click('#recordKeptModal .kp-stay');
 await W.until(page,()=>document.getElementById('recordKeptModal').hidden,null,{ms:8000,what:'そのままにして窓が閉じる'});await idle();
 rec('「いまの記録のままにする」は、記録も控えも変えずに印だけを消す',live('k2')['更新時刻ISO']===before&&kept('k2').length===1&&widthOf(kept('k2')[0])==='50.02'&&(await chips()).length===0,JSON.stringify(await chips()));
 await page.click('.record-list-row[data-rec-id="k2"]');
 rec('決めたあとも、帯の「控えと比べる」から見られる',await page.evaluate(()=>!!document.querySelector('#recordActionBar .rec-kept')&&!document.querySelector('#recordActionBar.has-kept')),'');

 /* いまの記録が削除されている */
 await page.click('#recordKeptBtn');await shown();
 const gone=await see();
 rec('いまの記録が削除された物は「控えだけが残っています」と言う',/見本C/.test(gone.題)&&/控えだけ/.test(gone.題)&&/削除されています.*戻せます/.test(gone.結論),JSON.stringify([gone.題,gone.結論]));
 await page.click('#recordKeptModal .kp-swap');
 await W.until(page,()=>document.getElementById('recordKeptModal').hidden,null,{ms:8000,what:'戻して窓が閉じる'});await idle();
 rec('控えから戻せて、入口の知らせも消える',widthOf(live('k3')||{ペイロード:'{"measurements":{"width":[[],[]]}}'})==='50.02'&&await entry()==='',await entry());

 /* 閲覧モード: 見るだけ */
 await post('/api/access-mode',{mode:'view'});
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 await page.evaluate(()=>WL.recordKept.open('k1'));await shown();
 const view=await page.evaluate(()=>{const f=document.querySelector('#recordKeptModal .kp-foot');return {字:f.innerText,押せる:[...f.querySelectorAll('button')].filter(b=>b.offsetWidth).length}});
 rec('閲覧モードでは見るだけで、入れ替えられない理由を言う',view.押せる===0&&/編集モード/.test(view.字),JSON.stringify(view));
},{mode:'edit',viewport:{width:1536,height:864}});
