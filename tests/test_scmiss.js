/* test_scmiss.js: 予定を1回読み直せないだけで、出ていた表を消さない（§9.909）
   ------------------------------------------------------------
   見ること:
    1. 読み直しが1回断られても、出ていた行が残り、いつ読んだ内容か・理由・自動で読むことを字で言う
    2. 人が触らなくても読み直し、読めたら知らせが消える
    3. 取り直せていないのに「他のPCの変更を取り込みました」と言わない
    4. まだ何も出ていないとき（設備を開いた最初）は理由を出し、読めるようになれば自分で出る
    5. 全設備の一覧も同じ */
'use strict';
const {run}=require('./lib/harness.js');
const EQ='テスト設備A';

run('test_scmiss: 読み直せないあいだも表を残す（§9.909）', async ({page,rec,B,W,idle})=>{
 await page.addInitScript(e=>{localStorage.setItem('AccessMeasurementConfiguredEquipment',e);
                              localStorage.setItem('AccessMeasurementUserId','tester')},EQ);
 let miss=0;
 const refuse=async r=>{
  if(miss<=0)return r.continue();
  miss--;return r.fulfill({status:503,contentType:'application/json',body:JSON.stringify({error:'マスタを開けません（試験）'})});
 };
 await page.route('**/api/schedule/plan?*',refuse);
 await page.route('**/api/schedule/overview?*',refuse);
 const look=()=>page.evaluate(()=>({
  rows:document.querySelectorAll('#scTimeline .sc-row-line').length,
  board:document.querySelectorAll('#scBoard .sc-board-row').length,
  said:[...document.querySelectorAll('.sc-warning,.sc-empty-note')].filter(e=>e.offsetWidth).map(e=>e.textContent).join(' / '),
  toast:[...document.querySelectorAll('.toast,.wl-toast,[class*=toast]')].map(e=>e.textContent).join(' ')}));
 const told=s=>/(読み直せ|読め)ませんでした/.test(s)&&/自動でもう一度/.test(s)&&/マスタを開けません/.test(s);
 const openRow=()=>page.evaluate(e=>[...document.querySelectorAll('.sc-board-row')].find(x=>x.dataset.equipment===e).click(),EQ);

 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);
 await page.click('#openSchedule');await page.waitForSelector('.sc-board-row');await idle();

 /* ---- 5) 全設備の一覧 ---- */
 const b0=await look();
 miss=1;await page.evaluate(()=>{document.querySelector('#scRefresh').click()});
 await W.until(page,()=>!!document.querySelector('.sc-board-miss'),null,{ms:8000,what:'一覧の知らせ'});
 const b1=await look();
 rec('全設備の一覧も、読み直せないあいだ行を残して理由を言う',b0.board>0&&b1.board===b0.board&&told(b1.said)&&/に読んだ内容/.test(b1.said),`${b0.board}→${b1.board}行 ${b1.said}`);
 await W.until(page,()=>!document.querySelector('.sc-board-miss'),null,{ms:10000,what:'一覧が自分で読み直す'});

 /* ---- 4) 最初に開くとき（先読みの控えが無い） ---- */
 await page.evaluate(()=>window.invalidateSchedulePlanCache());
 miss=1;await openRow();
 await W.until(page,()=>/読めませんでした/.test(document.querySelector('#scTimeline')?.textContent||''),null,{ms:8000,what:'最初の失敗'});
 const f=await look();
 rec('まだ何も出ていないときは理由を出す（「いつ読んだ内容」とは言わない）',f.rows===0&&told(f.said)&&!/に読んだ内容/.test(f.said),f.said);
 await W.until(page,()=>document.querySelectorAll('#scTimeline .sc-row-line').length>0,null,{ms:10000,what:'自分で読み直して出る'});
 await idle();

 /* ---- 1)2) 出ている表 ---- */
 const p0=await look();
 miss=1;await page.evaluate(()=>{WL.scheduleView.reloadPlan()});
 await W.until(page,()=>!document.querySelector('#scWarnings').hidden,null,{ms:8000,what:'予定の知らせ'});
 const p1=await look();
 rec('読み直しが1回断られても、出ていた行が残り、いつの内容かと理由を言う',p0.rows>0&&p1.rows===p0.rows&&told(p1.said)&&/に読んだ内容/.test(p1.said),`${p0.rows}→${p1.rows}行 ${p1.said}`);
 if(process.env.WAVELOG_SHOT)await page.screenshot({path:process.env.WAVELOG_SHOT});
 await W.until(page,()=>!/読み直せません/.test(document.querySelector('#scWarnings').textContent),null,{ms:10000,what:'自分で読み直す'});
 const p2=await look();
 rec('触らなくても読み直し、読めたら知らせが消える',p2.rows===p0.rows&&!told(p2.said),`${p2.rows}行 ${p2.said}`);

 /* ---- 3) ほかの PC の変更の知らせ ---- */
 let up=0;
 await page.route('**/api/schedule/sync-status',async r=>{
  const a=await r.fetch(),j=await a.json();if(up)j.revision=(j.revision||0)+1000*up;
  return r.fulfill({response:a,body:JSON.stringify(j)});
 });
 miss=1;up=1;
 await W.until(page,()=>/読み直せません/.test(document.querySelector('#scWarnings').textContent),null,{ms:25000,what:'知らせを受けた読み直しの失敗'});
 const n=await look();
 rec('取り直せていないのに「取り込みました」と言わない',n.rows===p0.rows&&!/取り込みました/.test(n.toast),`${n.rows}行 知らせ=${n.toast}`);
},{mode:'schedule'});
