/* test_stopkeepui.js: 並びと違う順に流しても、設備停止は組んだ位置（すぐ後ろのロットの前）に出る（§9.643、利用者の報告）
   ============================================================
   「作業スケジュール内の設備停止の位置が作業スケジュールを組んだ位置に配置されず上の方に追いやられて
    並びがぐちゃぐちゃになってしまいました」

   物差し（**直す前にも同じ材料で測った**・前の値は §9.643 の決定記録）: 設備停止ごとに「すぐ後ろの作業ロット」が
   組んだ並びと画面で同じか。判定（どの停止が終わったか・時刻の候補）は test_doneflow.py D9 が固定する。

   ここで固定すること（材料: 予定の1本目の前に停止X・3本目の前に停止Y → 3本目を先に流す）:
    1. まだ予定のロットの前の停止Xは予定のまま、1本目のすぐ上（完了の側へ移らない）
    2. 先に流したロットの前の停止Yは完了の側へ移り、**そのロットのすぐ上**（完了の側の端へ離れない）
    3. 時刻の窓の候補は「終わり＝そのロットの開始」
   材料（停止内容・予定の停止）は自分で足して、自分で消す（§9.351）。ロットへ入れた時刻は予定の作り直し（reseed）が戻す。
   ============================================================ */
'use strict';
const H=require('./lib/harness.js');
const EQ='テスト設備A';
const TAG='RSK'+process.pid;

H.run('test_stopkeepui: 設備停止は組んだ位置に出る（§9.643）',async({page,rec,W,idle,B})=>{
 const made=[];
 let rid=null;
 const post=(p,body)=>page.evaluate(async a=>{
  const t0=Date.now();let last=null;
  while(Date.now()-t0<20000){
   const r=await fetch(a.p,{method:'POST',headers:{'Content-Type':'application/json'},
    body:JSON.stringify(Object.assign({user_id:'test-stopkeepui'},a.b))});
   let j={};try{j=await r.json()}catch(e){j={parseError:String(e)}}
   last={status:r.status,body:j};
   if(r.status!==423)return last;
   await new Promise(z=>setTimeout(z,400));   // 共有の書込ロックが空くのを待つ（§4.2）
  }
  return last;
 },{p,b:body||{}});
 const plan=()=>page.evaluate(e=>fetch('/api/schedule/plan?equipment='+encodeURIComponent(e)+'&history=all').then(r=>r.json()).then(j=>j.entries||[]),EQ);
 const row=id=>`.sc-row-line[data-id="${id}"]`;
 try{
  await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);
  await page.evaluate(e=>{localStorage.setItem('AccessMeasurementConfiguredEquipment',e);
                          localStorage.setItem('AccessMeasurementUserId','tester')},EQ);
  await post('/api/access-mode',{mode:'schedule'});
  const lots=(await plan()).filter(e=>e.parentId==null&&e.kind==='作業'&&e.state==='予定'&&!e.fixedStart);
  rec('材料: 予定のロットが3本以上ある',lots.length>=3,String(lots.length));
  if(lots.length<3)return;
  const p1=lots[0],p3=lots[2];
  const reason=await post('/api/schedule/stop-reason-master',{equipment:EQ,name:TAG+'停止',category:'段取り',standardMinutes:30});
  rid=reason.body.id;
  const addStop=async(name,before)=>{const r=await post('/api/schedule/plan/add',{equipment:EQ,kind:'設備停止',
    title:TAG+name,stopReasonId:rid,estimateMinutes:30,position:'before:'+before});if(r.body.id)made.push(r.body.id);return r.body.id};
  const x=await addStop('X',p1.id),y=await addStop('Y',p3.id);
  rec('材料を足せた（1本目の前に停止X・3本目の前に停止Y）',!!(x&&y),JSON.stringify([x,y]));
  /* 3本目を先に流した（実際の時刻を手で入れる・3時間前〜2時間前）。前の2本は予定のまま。 */
  const iso=h=>{const d=new Date(Date.now()-h*3600000);d.setSeconds(0,0);
   const z=n=>String(n).padStart(2,'0');return `${d.getFullYear()}-${z(d.getMonth()+1)}-${z(d.getDate())}T${z(d.getHours())}:${z(d.getMinutes())}`};
  const startAt=iso(3);
  const st=await post('/api/schedule/plan/update',{equipment:EQ,id:p3.id,actualStart:startAt,actualEnd:iso(2)});
  rec('材料: 3本目のロットを先に流した（時刻を登録できた）',st.status===200,JSON.stringify(st).slice(0,200));

  await page.reload({waitUntil:'domcontentloaded'});await W.booted(page);
  await W.openSchedule(page,EQ);
  await page.waitForSelector(row(y),{timeout:20000});await idle();
  const got=await page.evaluate(a=>{
   const rows=[...document.querySelectorAll('#scTimeline .sc-row-line[data-id]')];
   const ids=rows.map(r=>r.dataset.id);
   const at=id=>ids.indexOf(String(id));
   const cls=id=>{const r=rows[at(id)];return r?['sc-row-done','sc-row-planned'].filter(c=>r.classList.contains(c)).join(''):''};
   return {x:at(a.x),p1:at(a.p1),y:at(a.y),p3:at(a.p3),xCls:cls(a.x),yCls:cls(a.y),
           yNeed:!!rows[at(a.y)]&&rows[at(a.y)].classList.contains('sc-row-needtimes')};
  },{x,y,p1:p1.id,p3:p3.id});
  rec('1: 予定のロットの前の停止Xは予定のまま・1本目のすぐ上',got.xCls==='sc-row-planned'&&got.x>=0&&got.x+1===got.p1,JSON.stringify(got));
  rec('1: 停止Xは先に流したロットより下（完了の側へ移らない）',got.x>got.p3,JSON.stringify(got));
  rec('2: 先に流したロットの前の停止Yは完了の側・そのロットのすぐ上（時刻未登録と名乗る）',got.yCls==='sc-row-done'&&got.y>=0&&got.y+1===got.p3&&got.yNeed,JSON.stringify(got));

  /* ---- 3: 時刻の窓の候補 ---- */
  const e=(await plan()).find(r=>String(r.id)===String(y))||{};
  rec('3: 停止Yの終わりの候補は、すぐ後ろのロットの開始',!!startAt&&((e.timesHint||{}).end||'').slice(0,16)===startAt
      &&/すぐ後ろのロット/.test((e.timesHint||{}).startFrom||''),JSON.stringify({hint:e.timesHint,startAt}));
 }finally{
  for(const id of made)await post('/api/schedule/plan/delete',{equipment:EQ,id});
  if(rid)await post('/api/schedule/stop-reason-master/delete',{id:rid});
  await post('/api/access-mode',{mode:'edit'});
 }
},{viewport:{width:1728,height:1152}});
