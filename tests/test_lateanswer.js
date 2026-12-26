/* test_lateanswer.js: 答えを待つあいだに次の操作をしても、画面に残るのは最後に頼んだ物の答え（§9.852）。
   一覧の切り替えは`test_listswitch.js`。ここは、期間・条件・設備・ロットを替えて取り直すほかの画面。
   **1つ目の答えだけを遅らせる**——遅らせない網は、直す前でも通る。 */
'use strict';
const {run}=require('./lib/harness.js');
const EQ='テスト設備A';

run('test_lateanswer: 遅れて届いた前の答えを画面に当てない（§9.852）',async({page,rec,B,W,idle,errs,setMode})=>{
 await page.addInitScript(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 const json=(r,o)=>r.fulfill({contentType:'application/json',body:JSON.stringify(o)});
 const later=ms=>new Promise(f=>setTimeout(f,ms));

 /* 1. 値の一覧（サーバーが数える・値の多い列）。答えは網が作る（検証用の置き場には値の多い列が無い）。 */
 const ALL=Array.from({length:900},(_,i)=>`V${String(i).padStart(4,'0')}`),asked=[];
 await page.route('**/api/table/slicer?*',async r=>{
  const q=new URL(r.request().url()).searchParams.get('q')||'';asked.push(q);
  if(q==='V01')await later(900);
  const hit=ALL.filter(v=>v.includes(q));
  await json(r,{values:hit.slice(0,300).map(value=>({value,count:1})),truncated:hit.length>300}).catch(()=>{});
 });
 await page.evaluate(()=>WL.filters.openColumn(S.columns[0],document.querySelector('#grid th')));
 await page.waitForSelector('#filterColPop [data-v="V0000"]');
 const find=t=>page.evaluate(t=>{const e=document.querySelector('#filterColPop .flt-cp-find input');e.value=t;e.dispatchEvent(new Event('input',{bubbles:true}))},t);
 const vals=()=>page.evaluate(()=>[...document.querySelectorAll('#filterColPop [data-v]')].map(e=>e.dataset.v));
 await find('V01');await find('V0002');await idle(400,8000);
 let v=await vals();
 rec('値の一覧: 打ち直した字の値が残る',asked.includes('V01')&&v.join()==='V0002',v.slice(0,5).join()+` ほか ${v.length}`);
 await find('');await idle(400,8000);v=await vals();
 rec('値の一覧: 探す字を消したら、値が元の数に戻る',v.length===300,`${v.length}個`);
 await page.keyboard.press('Escape');await page.evaluate(()=>WL.popMenu.close());await page.unroute('**/api/table/slicer?*');

 /* 2. 品質の集計 */
 const quality=await page.evaluate(()=>WL.dataSource.qualityKey?WL.dataSource.qualityKey():S.catalog.find(x=>WL.dataSource.isQuality(x.key)).key);
 await page.evaluate(k=>document.querySelector(`aside [data-db-key="${k}"]`).click(),quality);await idle();
 await page.route('**/api/quality/analysis?*',async r=>{const q=new URL(r.request().url()).searchParams.get('bucket');if(q==='day')await later(900);await json(r,{total:1,items:[],rows:[],bucket:q,group_col:'軸 '+q}).catch(()=>{})});
 await page.evaluate(()=>{document.getElementById('qaBucket').value='day';document.getElementById('qaRefresh').click()});
 await page.evaluate(()=>{document.getElementById('qaBucket').value='month';document.getElementById('qaRefresh').click()});await idle(400,8000);
 const sum=await page.evaluate(()=>document.getElementById('qaSummary').textContent);
 rec('品質の集計: 後から選んだ区切りの答えが残る',/軸 month/.test(sum),sum);
 await page.unroute('**/api/quality/analysis?*');

 /* 3. ログ: 読んでいる最中に変えた条件を捨てない */
 const levels=[];
 await page.route('**/api/logs?*',async r=>{levels.push(new URL(r.request().url()).searchParams.get('level'));await later(500);await r.continue().catch(()=>{})});
 await page.evaluate(()=>{document.getElementById('openLogView').click()});await page.waitForSelector('#lgHead .lg-step[data-step="logs"]');
 await page.evaluate(()=>document.querySelector('#lgHead .lg-step[data-step="logs"]').click());
 await W.until(page,()=>!!document.querySelector('#lgLevel button'));
 const other=await page.evaluate(()=>{const b=[...document.querySelectorAll('#lgLevel button')].find(x=>x.dataset.v!=='all');b.click();return b.dataset.v});
 await idle(600,9000);
 rec('ログ: 読んでいる最中に選んだ重要度で読み直す',levels[levels.length-1]===other,levels.join(' → ')+`（選んだのは ${other}）`);
 await page.unroute('**/api/logs?*');

 /* 4. 測定の参照データ: 前のロットの公差・品質情報を、後から開いたロットに当てない */
 await page.evaluate(k=>document.querySelector(`aside [data-db-key="${k}"]`).click(),await page.evaluate(()=>WL.dataSource.workKey()));await idle();
 const lots=await page.evaluate(()=>S.rows.slice(0,2).map(r=>WL.sourceValue?WL.sourceValue(r,'lotNo'):r['ロット番号']));
 let hold='';
 await page.route('**/api/measurement/context?*',async r=>{
  const lot=new URL(r.request().url()).searchParams.get('lot');
  const a=await r.fetch(),x=await a.json();x.quality=lot===lots[0]?[{異常内容:'前のロットの異常'}]:[];
  if(lot===hold){hold='';await later(1500)}
  await json(r,x).catch(()=>{});
 });
 await page.evaluate(()=>WL.records.openMeasurement(S.rows[0]));await idle();
 hold=lots[0];
 await page.evaluate(()=>{WL.records.loadMeasurementContext(true)});await later(100);
 await page.evaluate(()=>WL.records.openMeasurement(S.rows[1]));await idle(500,9000);
 const m=await page.evaluate(()=>({lot:S.measure&&S.measure.basic.lotNo,q:S.measure&&S.measure.qualityInfo}));
 rec('測定: 後から開いたロットに、前のロットの品質情報を当てない',m.lot===lots[1]&&!/前のロット/.test(JSON.stringify(m.q)),JSON.stringify(m));
 await page.unroute('**/api/measurement/context?*');

 /* 5. 作業スケジュールの台車のチップ: 前の設備の台車を、替えた後の設備に出さない */
 await page.evaluate(()=>WL.records.closeMeasureModal&&WL.records.closeMeasureModal());
 await setMode('schedule');await page.reload({waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 let first=true;
 await page.route('**/api/bladeset/carriage-state?*',async r=>{
  const eq=new URL(r.request().url()).searchParams.get('equipment');
  if(eq===EQ&&first){first=false;await later(2500)}
  await json(r,{items:[{role:'稼働中',carriage:eq+'の台車',strips:3,thickness:5,knife:200}]}).catch(()=>{});
 });
 await W.openSchedule(page,EQ);
 await page.evaluate(()=>{const s=document.getElementById('scEquipmentSelect');s.value='テスト設備B';s.dispatchEvent(new Event('change',{bubbles:true}))});
 await W.until(page,()=>document.getElementById('scTimeline').dataset.equipment==='テスト設備B',null,{ms:9000,what:'設備を替える'});
 await idle(600,12000);
 const car=await page.evaluate(()=>document.getElementById('scCarriage').textContent.trim());
 rec('作業スケジュール: 替えた後の設備の台車が残る',!first&&/テスト設備Bの台車/.test(car),car);
 rec('エラーが出ない',!errs.length,errs.join(' / '));
});
