/* test_demoisolate.js: デモモード中に測った記録が、通常へ戻ったあと実運用の記録へ混ざらない（§9.765）
   ============================================================
   利用者の指摘「デモモードで実データを取り込んで IndexedDB に入った後、通常モードへ戻ったときにデータが書き換わる恐れはないですか」。
   デモは実データの写しで動くので、ロット番号（＝記録のID）が実運用と同じになる。ブラウザ側の入れ物（IndexedDB・localStorage）が同じだと、
   デモで測った記録が通常へ戻ったあと「共有に無い・手元のほうが新しい」と読まれて実運用の共有を上書きする。

   物差し（評価関数）: デモの画面で保存した記録のうち、通常の入れ物（IndexedDB `MeasurementLocal`・localStorage の写し）へ届いた数、
   と、通常の入れ物にあった記録の中身がデモの保存で変わった数。どちらも 0 であること。
   （デモの印はサーバーが画面の骨組みへ埋める。ここでは骨組みの印を書き換えてデモの画面を作る。）
    I1. 通常: 記録は `MeasurementLocal` と通常の写しに入る
    I2. デモ: 同じIDの記録を保存しても、通常の入れ物の中身は変わらない（上書きされない）
    I3. デモ: 通常の入れ物にある記録はデモからは見えない（デモで開いて直せない）
    I4. デモで保存した記録は、通常の入れ物に1件も届かない
    I5. 通常へ戻ると、通常の記録はそのまま・デモの記録は一覧に出ない
   ============================================================ */
'use strict';
const {run}=require('./lib/harness.js');
const B='http://127.0.0.1:5029',EQ='テスト設備A';

run('test_demoisolate: デモの記録は通常の入れ物へ混ざらない（§9.765）', async ({page,rec,W,idle,setMode})=>{
 const stamp=Date.now().toString(36);
 const same=`ISO-${stamp}-SAME`,onlyDemo=`ISO-${stamp}-DEMO`;
 const mk=(id,mark)=>({id,status:'完了',updatedAt:new Date().toISOString(),registeredEquipment:EQ,
  basic:{lotNo:id,inspectionNo:'K',castingNo:'C'},settings:{operator:mark},measurements:{},
  syncState:{status:'synced',lastAttempt:new Date().toISOString(),lastError:'',attempts:1}});
 const isHome=u=>u.pathname==='/';
 const homeAsDemo=async r=>{
  const resp=await r.fetch();const body=(await resp.text()).replace('window.__wlDemo=false;','window.__wlDemo=true;');
  await r.fulfill({response:resp,body});
 };
 const open=async demo=>{
  await page.unroute(isHome,homeAsDemo).catch(()=>{});
  for(const g of ['**/api/terminal/**','**/api/measurement/backup/**'])await page.unroute(g).catch(()=>{});
  /* 本番はサーバー側の端末の控えもデモの置き場へ分かれる（Rust の`terminal_root()`・試験は paths.rs）。この網のサーバーはデモではないので、
     デモの画面からの控え・共有バックアップの通信は遮って「別の置き場（空）」を見ている形にする。 */
  if(demo)for(const g of ['**/api/terminal/**','**/api/measurement/backup/**'])await page.route(g,r=>r.fulfill({status:503,contentType:'application/json',body:'{"error":"demo"}'}));
  if(demo)await page.route(isHome,homeAsDemo);
  await page.goto(B+'/',{waitUntil:'domcontentloaded'});
  await page.evaluate(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
  await page.reload({waitUntil:'domcontentloaded'});
  await W.booted(page);await idle();
 };
 /* 入れ物ごとの中身（IndexedDB の名前で引く）。 */
 const dump=name=>page.evaluate(n=>new Promise(ok=>{
  const q=indexedDB.open(n,1);q.onupgradeneeded=()=>{q.transaction.abort();ok(null)};
  q.onerror=()=>ok(null);
  q.onsuccess=()=>{const d=q.result;const g=d.transaction('lots').objectStore('lots').getAll();
   g.onsuccess=()=>{d.close();ok(g.result.map(x=>({id:x.id,op:(x.settings||{}).operator})))};g.onerror=()=>{d.close();ok(null)}}
 }),name);
 const mirrorIds=key=>page.evaluate(k=>Object.keys(JSON.parse(localStorage.getItem(k)||'{}')),key);
 try{
  await setMode('edit');
  /* I1 通常 */
  await open(false);
  await page.evaluate(async r=>{await WL.records.reliablePut(r)},mk(same,'通常'));
  const n1=await dump('MeasurementLocal');
  rec('I1. 通常: 記録は通常の入れ物（MeasurementLocal・通常の写し）に入る',
   (n1||[]).some(x=>x.id===same&&x.op==='通常')&&(await mirrorIds('MeasurementLocalMirrorV31')).includes(same),JSON.stringify(n1));
  /* I2〜I4 デモ */
  await open(true);
  const seen=await page.evaluate(id=>WL.records.reliableGet(id).then(x=>!!x),same);
  rec('I3. デモ: 通常の入れ物にある記録はデモからは見えない',seen===false,String(seen));
  await page.evaluate(async([a,b])=>{await WL.records.reliablePut(a);await WL.records.reliablePut(b)},[mk(same,'デモ'),mk(onlyDemo,'デモ')]);
  const n2=await dump('MeasurementLocal'),d2=await dump('MeasurementLocal-demo');
  const overwritten=(n2||[]).filter(x=>x.id===same&&x.op!=='通常').length;
  rec('I2. デモ: 同じIDの記録を保存しても、通常の入れ物の中身は変わらない（上書き 0 件）',overwritten===0,`上書き${overwritten}件`);
  const leaked=(n2||[]).filter(x=>x.id===onlyDemo).length+(await mirrorIds('MeasurementLocalMirrorV31')).filter(i=>i===onlyDemo).length;
  rec('I4. デモで保存した記録は、通常の入れ物に1件も届かない（届いた 0 件）',leaked===0,`届いた${leaked}件`);
  rec('I4b. デモの記録はデモの入れ物（MeasurementLocal-demo）に入る',
   (d2||[]).some(x=>x.id===onlyDemo)&&(d2||[]).some(x=>x.id===same&&x.op==='デモ'),JSON.stringify(d2));
  /* I5 通常へ戻る */
  await open(false);
  const list=await page.evaluate(()=>WL.records.reliableAll().then(a=>a.map(x=>({id:x.id,op:(x.settings||{}).operator}))));
  rec('I5. 通常へ戻ると、通常の記録はそのまま・デモの記録は一覧に出ない',
   list.some(x=>x.id===same&&x.op==='通常')&&!list.some(x=>x.id===onlyDemo),JSON.stringify(list.filter(x=>x.id.startsWith('ISO-'+stamp))));
 }finally{
  await page.unroute(isHome,homeAsDemo).catch(()=>{});
  for(const g of ['**/api/terminal/**','**/api/measurement/backup/**'])await page.unroute(g).catch(()=>{});
  await page.evaluate(async ids=>{for(const id of ids)await WL.records.reliableDelete(id).catch(()=>{})},[same,onlyDemo]).catch(()=>{});
  await page.evaluate(()=>new Promise(ok=>{const q=indexedDB.deleteDatabase('MeasurementLocal-demo');q.onsuccess=q.onerror=q.onblocked=()=>ok()})).catch(()=>{});
  await page.evaluate(()=>{localStorage.removeItem('MeasurementLocalMirrorV31-demo');localStorage.removeItem('WaveLogPendingBackupDeleteV1-demo');localStorage.removeItem('WaveLogTerminalSyncV1-demo')}).catch(()=>{});
  await fetch(B+'/api/measurement/backup/delete',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({ids:[same,onlyDemo]})}).catch(()=>{});
 }
},{viewport:{width:1728,height:1152}});
