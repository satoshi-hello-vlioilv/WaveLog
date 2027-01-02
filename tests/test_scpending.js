/* test_scpending.js: 起動直後の予定は前回の内容ですぐ出し、取り込み終えたら読み直す（§9.829）
   ============================================================
   ほかの端末の測定データを取り込み終えるのを待つと、起動直後の作業スケジュールは数秒〜十数秒出ない。
   待たせずに出すかわりに、画面は「前回の内容」だと字で言い、終わったら自分で読み直す。
     1. 待たずに出してよいと頼む（provisional=1）のは、読み直せる画面だけ。紙へ渡す道は最新を待つ
     2. 取り込み中は「全体」では盤の頭・「個別」ではチップが字で言う
     3. 終わったら1回だけ読み直し、字が消える。操作の途中（予定を選んでいる）なら待つ
     4. 俯瞰の先読みと押したあとの取得は1本にまとまる
     5. 応答は遅いときの内訳（実績の突合・時刻の展開）を運ぶ
   ============================================================ */
'use strict';
const {run}=require('./lib/harness.js');
const EQ='テスト設備A';
run('test_scpending: 起動直後の予定は待たせず、取り込み終えたら読み直す(§9.829)', async ({page,rec,B,W,idle,errs})=>{
 let pending=true;const asked=[];
 page.on('request',r=>{const u=decodeURIComponent(r.url());if(/\/api\/schedule\/(plan\?|overview)/.test(u))asked.push(u.replace(B,''))});
 for(const u of ['**/api/schedule/plan?*','**/api/schedule/overview*','**/api/schedule/sync-status'])await page.route(u,async r=>{
  const a=await r.fetch(),j=await a.json();j.recordsPending=pending;
  if(r.request().url().includes('/overview'))await new Promise(k=>setTimeout(k,600));   // 押すまでに先読みが終わらない PC
  await r.fulfill({response:a,json:j});
 });
 await page.addInitScript(e=>{localStorage.setItem('AccessMeasurementConfiguredEquipment',e);localStorage.setItem('scSplitListCollapsedV1','1')},EQ);
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});
 await W.booted(page);
 await W.poll(async()=>asked.filter(u=>u.includes('/overview')).length,n=>n>0,8000);
 await page.click('#openSchedule');
 await page.waitForSelector('.sc-board-row',{timeout:20000});
 const boards=()=>asked.filter(u=>u.includes('/overview'));
 rec('先読みの途中に押しても、俯瞰の問い合わせは1本',boards().length===1,JSON.stringify(boards()));
 const note=()=>page.$eval('#scBoard',e=>(e.querySelector('.sc-board-note')||{}).innerText||'');
 rec('「全体」は前回の内容だと字で言う',(await note()).includes('前回の内容'),await note());

 await page.click(`.sc-board-row[data-equipment="${EQ}"]`);
 await page.waitForSelector('.sc-row-line',{timeout:20000});await idle();
 const chip=()=>page.$eval('#scSyncChip',e=>e.innerText.replace(/\s+/g,' '));
 rec('「個別」はチップが取り込み中と言う',(await chip()).includes('取り込み中'),await chip());
 rec('チップの説明は、前回の内容で自動で読み直すことまで言う',/前回の内容.*自動で読み直/.test(await page.getAttribute('#scSyncChip','title')));
 const plans=()=>asked.filter(u=>u.startsWith('/api/schedule/plan?')&&u.includes('history='));
 rec('予定の画面は待たずに出してよいと頼む',plans().length>0&&plans().every(u=>u.includes('provisional=1')),JSON.stringify(plans().slice(-1)));

 /* 紙へ渡す道は、前回の内容を頼まない */
 const before=asked.length;
 await page.evaluate(e=>WL.scheduleView.fetchEntries(e),EQ);
 const paper=asked.slice(before);
 rec('紙へ渡す道は最新を待つ（provisional を付けない）',paper.length===1&&!paper[0].includes('provisional'),JSON.stringify(paper));

 /* いま画面に出ている設備の紙も、前回の内容を黙って刷らない（§9.922） */
 const at=asked.length;
 await page.click('#scPrintBtn');await page.waitForSelector('#spPvPaper .sp-page tbody tr',{timeout:20000});await idle();
 const own=asked.slice(at).filter(u=>u.startsWith('/api/schedule/plan?')&&!u.includes('provisional'));
 rec('取り込み中に押した印刷は、最新を読んでから紙にする',own.length===1&&await page.$$eval('#spPvPaper .sp-asof',e=>e.length)===0,JSON.stringify(asked.slice(at)));
 await page.click('#spPvClose');
 /* 予定を選んでいる最中は、取り込み終えても表を入れ替えない */
 const pick=()=>page.evaluate(()=>{const c=document.querySelector('.sc-row-line.sc-row-pickable');if(c)c.dispatchEvent(new MouseEvent('click',{bubbles:true,detail:1}));
  return document.querySelectorAll('.sc-row-line.is-picked').length});
 rec('予定を選べる（前提）',await pick()===1);
 const n0=plans().length;pending=false;
 const asks=()=>page.evaluate(()=>performance.getEntriesByType('resource').filter(x=>x.name.includes('/api/schedule/sync-status')).length);
 const s0=await asks();
 await W.poll(asks,n=>n>=s0+3,8000);
 rec('選んでいる間は読み直さない',plans().length===n0,`${n0}→${plans().length}`);
 await pick();
 await W.poll(async()=>plans().length,n=>n>n0,8000);
 await W.poll(chip,t=>!t.includes('取り込み中'),8000);
 rec('終わったら読み直し、字が消える',!(await chip()).includes('取り込み中'),await chip());
 await idle();const n1=plans().length,s1=await asks();
 await W.poll(async()=>{const st=await page.evaluate(()=>WL.scheduleLoadTimings());return st},t=>!!t,4000);
 const t=await page.evaluate(()=>WL.scheduleLoadTimings());
 rec('内訳は実績の突合と時刻の展開を持つ',typeof t.actual==='number'&&typeof t.expand==='number',JSON.stringify(t));
 rec('読み直すのは1回だけ（聞き続けない）',n1===n0+1,`${n0}→${n1}・状態の問い合わせ ${s0}→${s1}`);
 rec('JSエラーが出ていない',errs.length===0,errs.slice(0,3).join(' | '));
},{mode:'schedule',viewport:{width:1700,height:1000}});
