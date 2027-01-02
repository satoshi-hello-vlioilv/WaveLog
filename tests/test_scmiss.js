/* test_scmiss.js: 予定を1回読み直せないだけで、出ていた表を消さない（§9.909）
   ------------------------------------------------------------
   見ること:
    1. 読み直しが1回断られても、出ていた行が残り、いつ読んだ内容か・理由・自動で読むことを字で言う
    2. 人が触らなくても読み直し、読めたら知らせが消える
    3. 取り直せていないのに「他のPCの変更を取り込みました」と言わない
    4. まだ何も出ていないとき（設備を開いた最初）は理由を出し、読めるようになれば自分で出る
    5. 全設備の一覧も同じ
    6. 設備の一覧（設備マスタ）を読めなくても画面は開き、自分で読み直す（§9.916）
    7. 読み直せないまま刷る紙は、いつの内容かを紙にも書く（§9.922）
    8. 続けて刷るとき、読めなかった設備が抜けることを言い、読み直せる（§9.923）
    9. 設備を替えて読めないとき、前の設備の行を新しい設備の物として扱わない（§9.925）
   10. 段「履歴」で設備を替えてから「刃組」へ移っても同じ（§9.926）
   11. 出す列の設定を読めないとき、黙って既定の列で出さない（画面・紙・自分で読み直す・§9.928） */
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

 /* ---- 7) 読み直せないまま刷る紙は、いつの内容かを紙にも書く（§9.922） ---- */
 const paper=()=>page.evaluate(()=>{const s=[...document.querySelectorAll('#spPvPaper .sp-page')];
  return {紙:s.length,行:document.querySelectorAll('#spPvPaper .sp-page tbody tr').length,断り:s.map(p=>p.querySelector('.sp-asof')?.textContent||''),
   はみ出し:s.filter(p=>{const a=p.querySelector('.sp-asof'),h=p.querySelector('.sp-head-main');return a&&(a.getBoundingClientRect().right>h.getBoundingClientRect().right+1||a.getClientRects().length>1)}).length}});
 const print=async()=>{await page.click('#scPrintBtn');await page.waitForSelector('#spPvPaper .sp-page tbody tr',{timeout:20000});await idle();
  const p=await paper();if(process.env.WAVELOG_SHOT&&p.断り[0])await page.screenshot({path:process.env.WAVELOG_SHOT.replace(/\.png$/,'-paper.png')});await page.click('#spPvClose');return p};
 miss=99;await page.evaluate(()=>{WL.scheduleView.reloadPlan()});
 await W.until(page,()=>/読み直せません/.test(document.querySelector('#scWarnings').textContent),null,{ms:8000,what:'予定の知らせ'});
 const q1=await print();
 rec('読み直せないまま刷る紙は、全部の枚に「いつ読んだ内容か」を書く',q1.紙>0&&q1.行>0&&q1.断り.every(t=>/^予定は .*に読んだ内容$/.test(t))&&!q1.はみ出し,JSON.stringify(q1));
 miss=0;const q2=await print();
 /* ---- 8) 続けて刷るとき、読めなかった設備が抜けることを、刷るまで言い続ける（§9.923） ---- */
 const OTHER='テスト設備B';
 let every=false;const lose=r=>every||new URL(r.request().url()).searchParams.get('equipment')===OTHER?r.fulfill({status:503,contentType:'application/json',body:JSON.stringify({error:'マスタを開けません（試験）'})}):r.fallback();
 const all=()=>page.evaluate(()=>({設備:[...new Set([...document.querySelectorAll('#spPvPaper .sp-equip')].map(e=>e.textContent))],言う:[...document.querySelectorAll('.sp-pv-say')].map(e=>e.textContent)}));
 await page.route('**/api/schedule/plan?*',lose);
 await page.click('#scPrintBtn');await page.waitForSelector('#spPvPaper .sp-page tbody tr',{timeout:20000});await idle();
 await page.evaluate(()=>{const c=[...document.querySelectorAll('#schedulePrintPreview label')].find(l=>/すべての設備を続けて印刷/.test(l.textContent)).querySelector('input');c.click()});
 await W.until(page,()=>!!document.querySelector('.sp-pv-say'),null,{ms:20000,what:'抜けた設備の知らせ'});await idle();
 const r1=await all();
 rec('続けて刷る紙から読めない設備が抜けたら、窓がその設備と理由を言う',!r1.設備.includes(OTHER)&&r1.設備.length>0&&r1.言う.length===1&&r1.言う[0].includes(OTHER)&&/紙に入っていません/.test(r1.言う[0])&&/マスタを開けません/.test(r1.言う[0]),JSON.stringify(r1));
 if(process.env.WAVELOG_SHOT)await page.screenshot({path:process.env.WAVELOG_SHOT.replace(/\.png$/,'-lost.png')});
 every=true;await page.click('#spPvAgain');
 await W.until(page,()=>!!document.querySelector('#spPvPaper .sp-pv-empty'),null,{ms:20000,what:'紙の無い形'});await idle();
 const r0=await page.$eval('#spPvPaper',e=>e.textContent.trim());
 rec('全部の設備を読めないとき、「予定がありません」と言わない',/読めなかったため/.test(r0)&&!/予定がありません/.test(r0)&&!!await page.$('#spPvAgain'),r0);
 await page.unroute('**/api/schedule/plan?*',lose);
 await page.click('#spPvAgain');
 await W.until(page,e=>[...document.querySelectorAll('#spPvPaper .sp-equip')].some(x=>x.textContent===e),OTHER,{ms:20000,what:'読み直して入る'});await idle();
 const r2=await all();
 rec('「もう一度読む」で、抜けた設備が紙に入り、知らせが消える',r2.設備.includes(OTHER)&&!r2.言う.length,JSON.stringify(r2));
 await page.evaluate(()=>{const c=[...document.querySelectorAll('#schedulePrintPreview label')].find(l=>/すべての設備を続けて印刷/.test(l.textContent)).querySelector('input');c.click()});await idle();
 await page.click('#spPvClose');
 rec('読めるようになっていれば、画面がまだ前の内容でも、紙は読み直した内容で作る',q2.行>0&&q2.断り.every(t=>!t),JSON.stringify(q2));
 await W.until(page,()=>!/読み直せません/.test(document.querySelector('#scWarnings').textContent),null,{ms:40000,what:'自分で読み直す（刷った後）'});

 /* ---- 9) 設備を替えて読めないとき、前の設備の行を新しい設備の物として扱わない（§9.925） ---- */
 const swap=eq=>page.evaluate(e=>{const s=document.querySelector('#scEquipmentSelect');s.value=e;s.dispatchEvent(new Event('change'))},eq);
 const held=()=>page.evaluate(()=>({設備:WL.scheduleView.equipment(),材料:WL.scheduleView.entries().length,字:document.querySelector('#scTimeline').textContent.trim()}));
 await page.evaluate(()=>window.invalidateSchedulePlanCache());
 await page.route('**/api/schedule/plan?*',lose);every=false;await swap(OTHER);
 await W.until(page,()=>/読めませんでした/.test(document.querySelector('#scTimeline').textContent),null,{ms:20000,what:'替えた先を読めない知らせ'});await idle();
 const s1=await held();
 rec('設備を替えて読めなければ、前の設備の予定を手放し、「まだありません」と言わない',s1.設備===OTHER&&s1.材料===0&&/読めませんでした/.test(s1.字)&&!/まだありません/.test(s1.字),JSON.stringify(s1));
 await page.click('#scPrintBtn');await W.until(page,()=>!!document.querySelector('#spPvPaper .sp-pv-empty,#spPvPaper .sp-page'),null,{ms:20000,what:'替えた先の紙'});await idle();
 const s2=await page.evaluate(()=>({紙:document.querySelectorAll('#spPvPaper .sp-page').length,字:document.querySelector('#spPvPaper').textContent.trim().slice(0,60),言う:document.querySelector('.sp-pv-say')?.textContent||''}));
 rec('その設備の名前で、前の設備の予定を刷らない',s2.紙===0&&/読めなかったため/.test(s2.字)&&s2.言う.includes(OTHER),JSON.stringify(s2));
 await page.click('#spPvClose');await page.unroute('**/api/schedule/plan?*',lose);
 await W.until(page,()=>document.querySelectorAll('#scTimeline .sc-row-line').length>0,null,{ms:40000,what:'替えた先を自分で読み直す'});
 await swap(EQ);await idle();

 /* ---- 10) 段「履歴」で設備を替えてから「刃組」へ移っても、前の設備の予定から段取りを探さない（§9.926） ---- */
 const tab=re=>page.evaluate(r=>[...document.querySelectorAll('.sc-mode-toggle-btn')].find(b=>new RegExp(r).test(b.textContent)).click(),re);
 const blade=()=>page.evaluate(()=>({設備:WL.scheduleView.equipment(),先頭:(WL.scheduleView.entries()[0]||{}).lotNo||'',字:document.querySelector('#scBladeBody').textContent.trim().slice(0,80)}));
 const first=await page.evaluate(()=>WL.scheduleView.entries()[0].lotNo);
 await tab('履歴');await idle();await swap(OTHER);await idle();await tab('刃組');await idle();
 const t1=await blade();
 rec('「履歴」で設備を替えてから「刃組」へ移ると、替えた設備の予定で段取りを探す',t1.設備===OTHER&&t1.先頭!==''&&t1.先頭!==first,JSON.stringify({first,...t1}));
 await tab('履歴');await idle();await swap(EQ);await idle();
 await page.evaluate(()=>window.invalidateSchedulePlanCache());every=true;await page.route('**/api/schedule/plan?*',lose);
 await tab('刃組');await W.until(page,()=>/読めませんでした/.test(document.querySelector('#scBladeBody').textContent),null,{ms:20000,what:'刃組の段の読めない知らせ'});
 const t2=await blade();
 rec('予定を読めないとき、刃組の段は「段取りがありません」と言わない',/読めませんでした/.test(t2.字)&&!/ありません。?この/.test(t2.字)&&!/段取りがありません/.test(t2.字)&&t2.先頭==='',JSON.stringify(t2));
 every=false;await page.unroute('**/api/schedule/plan?*',lose);
 await W.until(page,()=>!/読めませんでした|読み込んでいます/.test(document.querySelector('#scBladeBody').textContent),null,{ms:40000,what:'刃組の段が自分で読み直す'});
 await tab('個別');await idle();

 /* ---- 11) 出す列の設定を読めないとき、黙って既定の列で出さない（§9.928） ---- */
 const shown=()=>page.evaluate(()=>WL.scheduleView.visibleColumnKeys().filter(k=>!/^__/.test(k)).join());
 const reopen=async()=>{await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await page.click('#openSchedule');await page.waitForSelector('.sc-board-row');await idle();
  await openRow();await page.waitForSelector('#scTimeline .sc-row-line');await idle()};
 const MINE=['lotNo','残仕掛設備ｺｰｽ'];
 for(const eq of [EQ,OTHER])await page.evaluate(([e,i])=>fetch('/api/schedule-content-master',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({equipment:e,items:i,user_id:'tests'})}),[eq,MINE]);
 await reopen();const u0=await shown();
 let noCols=true,hid=0;const hide=r=>noCols&&r.request().method()==='GET'&&++hid?r.fulfill({status:503,contentType:'application/json',body:JSON.stringify({error:'マスタを開けません（試験）'})}):r.continue();
 await page.route('**/api/schedule-content-master?*',hide);
 await page.evaluate(()=>{document.querySelector('#scRefresh').click()});await idle();
 rec('前に読めた列があれば、読み直せなくてもその列のまま出す',hid>0&&await shown()===u0,`断った ${hid}回 ${u0} → ${await shown()}`);
 await reopen();const u1=await shown(),u1t=await page.evaluate(()=>document.getElementById('toastArea').textContent);
 rec('出す列の設定を読めないとき、いつもと違う列だと言う',u1!==u0&&/出す列の設定を読めませんでした/.test(u1t)&&/自動で読み直します/.test(u1t),`${u1}｜${u1t}`);
 const says=()=>page.evaluate(()=>[...document.querySelectorAll('.sp-pv-say')].map(e=>e.textContent).join());
 await page.click('#scPrintBtn');await page.waitForSelector('#spPvPaper .sp-page tbody tr',{timeout:20000});await idle();
 const u2=await says();
 const everyEq=()=>page.evaluate(()=>{[...document.querySelectorAll('#schedulePrintPreview label')].find(l=>/すべての設備を続けて印刷/.test(l.textContent)).querySelector('input').click()});
 await everyEq();await W.until(page,e=>[...document.querySelectorAll('.sp-pv-say')].some(x=>x.textContent.includes(e+': 出す列')),OTHER,{ms:20000,what:'ほかの設備の列の知らせ'});await idle();
 const u3=await says();
 rec('既定の列の紙だと、印刷の窓が設備ごとに言う',u2.includes(EQ+': 出す列')&&u3.includes(EQ+': 出す列')&&u3.includes(OTHER+': 出す列'),`${u2}｜${u3}`);
 noCols=false;await page.click('#spPvAgain');await W.until(page,()=>!document.querySelector('.sp-pv-say')&&document.querySelector('#spPvPaper .sp-page tbody tr'),null,{ms:20000,what:'列を読み直した紙'});await idle();
 rec('「もう一度読む」で、紙も画面もいつもの列へ戻る',/残仕掛/.test(await page.evaluate(()=>document.querySelector('#spPvPaper .sp-page thead').textContent))&&await shown()===u0,await shown());
 await everyEq();await idle();await page.click('#spPvClose');
 noCols=true;await reopen();noCols=false;
 await W.until(page,w=>WL.scheduleView.visibleColumnKeys().filter(k=>!/^__/.test(k)).join()===w,u0,{ms:15000,what:'列を自分で読み直す'});
 rec('読めるようになれば、触らなくてもいつもの列へ戻る',await shown()===u0,await shown());
 await page.unroute('**/api/schedule-content-master?*',hide);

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

 /* ---- 6) 設備の一覧を読めない ---- */
 let eqMiss=99;
 await page.route('**/api/equipment-master',async r=>{
  if(r.request().method()!=='GET'||eqMiss--<=0)return r.continue();
  return r.fulfill({status:503,contentType:'application/json',body:JSON.stringify({error:'マスタを開けません（試験）'})});
 });
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);
 await page.click('#openSchedule');await page.waitForSelector('.sc-board-row');await idle();
 const pick=()=>page.evaluate(()=>{const s=document.querySelector('#scEquipmentSelect');return {first:s.options[0].textContent,n:s.options.length,why:s.title}});
 const e1=await pick(),e1b=await look();
 rec('設備の一覧を読めなくても画面は開き、理由を言う',e1b.board>0&&/読めません/.test(e1.first)&&/マスタを開けません/.test(e1.why),JSON.stringify({...e1,board:e1b.board}));
 if(process.env.WAVELOG_SHOT)await page.screenshot({path:process.env.WAVELOG_SHOT});
 await openRow();await page.waitForSelector('#scTimeline .sc-row-line');await idle();
 rec('設備の一覧を読めないあいだも、予定の表は出る',(await look()).rows===p0.rows&&/テスト設備A/.test(await page.evaluate(()=>document.querySelector('#scEquipmentSelect').value)),'');
 eqMiss=0;
 await W.until(page,()=>document.querySelector('#scEquipmentSelect').options.length>2,null,{ms:12000,what:'設備の一覧を自分で読み直す'});
 const e2=await pick();
 rec('読めるようになれば、触らなくても設備の一覧がそろう',e2.first==='設備を選択...'&&await page.evaluate(()=>document.querySelector('#scEquipmentSelect').value)===EQ,JSON.stringify(e2));
},{mode:'schedule'});
