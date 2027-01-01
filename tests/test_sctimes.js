/* test_sctimes.js: 実際の時刻を入れる（§9.514、利用者の指示）
   ============================================================
   「仕掛にないロットや時間的に完了したであろう設備停止は、色を変え、ユーザーに登録を
    促し開始時間だけ(この場合は登録済みの時間を適用する)もしくは開始時間と終了時間を
    入力(ワンクリックでも入れられるような入力補助をいれ、分単位で…)させるように
    してください。(過去の履歴から修正も可能にしてください)」
   配置は利用者の選択「札＋ボタン1つ」。

   ここで固定すること:
    1. 仕掛から消えたロット・後ろの作業が始まった設備停止は、**色（行の地と左の帯）と
       字（時刻の列に「時刻未登録」）**で名乗り、操作の列に「時刻を入れる」が1つ出る。
       後ろに何も始まっていない停止には出ない（対照）。並びは**完了側の最後**
       （これから並ぶ行より前・末尾へ落とさない）
    2. 知らせの棚に件数と「順に入れる」
    3. 窓は開けた時点で開始の候補が入り、終わりは「見積で終わる」が選ばれている
       ＝**押すだけで登録できる**（ワンクリック）。−5分・今・開始＋見積で分単位に動かせる
    4. 登録すると時刻の列に時刻と「手入力」の印が出て、色が消える（残っていない）
    5. 「終了の時刻を入れる」を選べば開始と終了で登録できる（行のダブルクリックでも開く）
    6. 段「履歴」の行に「時刻を直す」があり、直した時刻が出る
    7. 測定の記録で完了しても、記録に作業時間がそろっていなければ同じように入れられる（§9.848）
   材料（予定）は自分で足して、自分で消す（§9.351）。
   ============================================================ */
'use strict';
const {run}=require('./lib/harness.js');
const EQ='テスト設備A';
const TAG='RTT'+process.pid;

run('test_sctimes: 実際の時刻を入れる（§9.514）', async ({page,rec,B,W,idle,paint,errs,browser})=>{
 const made=[];
 let rid=null;   // 自分で作った停止内容（後片付けで消す）
 const post=(p,body)=>page.evaluate(async a=>{
  const t0=Date.now();let last=null;
  while(Date.now()-t0<20000){
   const r=await fetch(a.p,{method:'POST',headers:{'Content-Type':'application/json'},
    body:JSON.stringify(Object.assign({user_id:'test-sctimes'},a.b))});
   let j={};try{j=await r.json()}catch(e){j={parseError:String(e)}}
   last={status:r.status,body:j};
   if(r.status!==423)return last;
   await new Promise(z=>setTimeout(z,400));   // 共有の書込ロックが空くのを待つ（§4.2）
  }
  return last;
 },{p,b:body||{}});
 const rowOf=id=>`.sc-row-line[data-id="${id}"]`;
 const look=id=>page.evaluate(sel=>{
  const r=document.querySelector(sel);if(!r)return null;
  const b=r.querySelector('[data-times]');
  return {need:r.classList.contains('sc-row-needtimes'),
          badge:b?(b.getAttribute('aria-label')||b.textContent.trim()):'',kind:b?b.dataset.times:'',
          btn:!!r.querySelector('.sc-row-times'),bg:getComputedStyle(r).backgroundColor};
 },rowOf(id));
 const refresh=async()=>{await page.evaluate(()=>WL.refreshScheduleIfOpen());await idle()};
 try{
  await page.goto(B+'/',{waitUntil:'domcontentloaded'});
  await page.waitForFunction(()=>!document.getElementById('appBoot'),null,{timeout:25000});
  await page.evaluate(e=>{localStorage.setItem('AccessMeasurementConfiguredEquipment',e);
                          localStorage.setItem('AccessMeasurementUserId','tester')},EQ);
  await post('/api/access-mode',{mode:'schedule'});
  await page.reload({waitUntil:'domcontentloaded'});
  await page.waitForFunction(()=>!document.getElementById('appBoot'),null,{timeout:25000});
  await page.click('#openSchedule');
  await page.waitForSelector('.sc-board-row',{timeout:25000});
  await page.evaluate(e=>{const r=[...document.querySelectorAll('.sc-board-row')]
    .find(x=>x.dataset.equipment===e);if(r)r.click()},EQ);
  await page.waitForSelector('.sc-row-line',{timeout:30000});

  /* 材料: 停止S1 → 仕掛落ちのロット → 停止S2（後ろの作業が始まった停止／対照） */
  /* 停止内容も**自分で作る**（§9.592 の追補）。前は「その設備に停止内容が1つ以上ある」ことを当てにしており、
     別の物（撮影の台本）が作って消した置き土産が無くなった日から「材料を足せた」で落ち続けた。 */
  const reason=await post('/api/schedule/stop-reason-master',{equipment:EQ,name:TAG+'停止',category:'段取り',standardMinutes:30});
  rid=reason.body.id;
  const addStop=async name=>{const r=await post('/api/schedule/plan/add',{equipment:EQ,kind:'設備停止',
    title:TAG+name,stopReasonId:rid,estimateMinutes:30});if(r.body.id)made.push(r.body.id);return r.body.id};
  const s1=await addStop('S1');
  const g=await post('/api/schedule/plan/add',{equipment:EQ,kind:'作業',lotNo:TAG+'GONE',castingNo:'C0001',
   title:TAG+'GONE',detail:{'ロット番号':TAG+'GONE','鋳造番号':'C0001','前工程実績_作業終了_日付':'2026-09-09'}});
  if(g.body.id)made.push(g.body.id);
  const gone=g.body.id;
  const s2=await addStop('S2');
  rec('材料を足せた（停止2件・仕掛落ちのロット1件）',!!(s1&&gone&&s2),JSON.stringify([s1,gone,s2]));
  await refresh();
  await page.waitForSelector(rowOf(gone),{timeout:20000});

  // ---- 1. 色と字で名乗る・ボタンが1つ ----
  const lg=await look(gone),l1=await look(s1),l2=await look(s2);
  rec('1: 仕掛から消えたロットは「時刻未登録」の札・色・「時刻を入れる」',
      !!lg&&lg.need&&lg.badge==='時刻未登録'&&lg.btn,JSON.stringify(lg));
  rec('1: 後ろの作業が始まった設備停止も同じ',!!l1&&l1.need&&l1.badge==='時刻未登録'&&l1.btn,JSON.stringify(l1));
  rec('1: 後ろに何も始まっていない停止には出ない（対照）',!!l2&&!l2.need&&!l2.btn,JSON.stringify(l2));
  const order=await page.evaluate(a=>{
   const ids=[...document.querySelectorAll('#scTimeline .sc-row-line')].map(r=>r.dataset.id);
   const planned=[...document.querySelectorAll('#scTimeline .sc-row-line.sc-row-planned')].map(r=>ids.indexOf(r.dataset.id));
   return {gone:ids.indexOf(String(a.gone)),s1:ids.indexOf(String(a.s1)),firstPlanned:Math.min(...planned)};
  },{gone,s1});
  rec('1: 時刻未登録の行は完了側の最後（これから並ぶ行より前）',order.gone>=0&&order.s1>=0
      &&order.gone<order.firstPlanned&&order.s1<order.firstPlanned,JSON.stringify(order));

  // ---- 2. 知らせの棚 ----
  const note=await page.evaluate(()=>{const b=document.getElementById('scTimesNeeded');
   return b&&!b.hidden?{text:b.textContent.replace(/\s+/g,' '),btn:!!b.querySelector('#scTimesInOrder')}:null});
  rec('2: 知らせの棚に件数と「順に入れる」',!!note&&/件の実際の時刻が未登録です/.test(note.text)&&note.btn,
      JSON.stringify(note).slice(0,140));

  // ---- 3. ワンクリック: 候補が入り、見積で終わるが選ばれている ----
  await page.click(rowOf(gone)+' .sc-row-times');
  await page.waitForSelector('#sctForm',{timeout:10000});
  const f0=await page.evaluate(()=>({start:document.getElementById('sctStart').value,
   from:document.getElementById('sctStartFrom').textContent,
   est:(document.querySelector('[data-end="estimate"]')||{}).classList?.contains('is-on'),
   endHidden:document.getElementById('sctEndRow').hidden,
   sum:document.getElementById('sctSum').textContent}));
  rec('3: 開けた時点で開始の候補が入り、出どころを言う',/^\d{4}-\d\d-\d\dT\d\d:\d\d$/.test(f0.start)&&/候補/.test(f0.from),
      JSON.stringify(f0));
  rec('3: 終わりは「見積で終わる」が選ばれている（押すだけで登録できる）',f0.est===true&&f0.endHidden===true,JSON.stringify(f0));
  rec('3: 所要と見積をその場で出す',/所要 \d+分/.test(f0.sum)&&/見積/.test(f0.sum),f0.sum);
  await page.click('[data-sct="start:-5"]');
  const f1=await page.evaluate(()=>document.getElementById('sctStart').value);
  const diff=(new Date(f0.start)-new Date(f1))/60000;
  rec('3: −5分で分単位に動かせる',diff===5,`${f0.start} → ${f1}`);
  await page.click('#appConfirmOk');
  await W.until(page,sel=>{const r=document.querySelector(sel);return !!r&&!!r.querySelector('[data-times="manual"]')},
   rowOf(gone),{ms:20000,what:'登録した行が「手入力」になる'});

  // ---- 4. 登録すると札が「手入力」・色が消える ----
  const lg2=await look(gone);
  rec('4: 登録すると時刻の列が「手入力」の印つきの時刻になり、色とボタンが消える',!!lg2&&!lg2.need&&lg2.badge==='手入力'&&!lg2.btn,JSON.stringify(lg2));
  const t=await page.evaluate(sel=>(document.querySelector(sel+' .sc-row-time')||{}).textContent||'',rowOf(gone));
  rec('4: 時刻の列に登録した時刻が出る',/\d\d:\d\d/.test(t),t);

  // ---- 5. 開始と終了（ダブルクリックでも開く） ----
  await page.dblclick(rowOf(s1)+' .sc-row-cat');
  await page.waitForSelector('#sctForm',{timeout:10000});
  await page.click('[data-end="input"]');
  await page.click('[data-sct="end:est"]');
  const f2=await page.evaluate(()=>({end:document.getElementById('sctEnd').value,shown:!document.getElementById('sctEndRow').hidden}));
  rec('5: 「終了の時刻を入れる」で終了の欄が出て、「開始＋見積」で入る',f2.shown&&!!f2.end,JSON.stringify(f2));
  await page.click('#appConfirmOk');
  await W.until(page,sel=>{const r=document.querySelector(sel);return !!r&&!!r.querySelector('[data-times="manual"]')},
   rowOf(s1),{ms:20000,what:'停止が「手入力」になる'});
  const ent=await page.evaluate(id=>(WL.scheduleView.entries?WL.scheduleView.entries():[]).find(e=>String(e.id)===String(id)),s1);
  rec('5: 開始と終了で登録できる（終わりの出どころ＝手入力）',!!ent&&ent.actual&&ent.actual.endFrom==='手入力',
      JSON.stringify(ent&&ent.actual));

  // ---- 7. 測定の記録で完了したのに、記録に作業時間がそろっていない行（§9.848） ----
  const short=TAG+'SHORT',began=new Date();began.setSeconds(0,0);
  const w=await post('/api/schedule/plan/add',{equipment:EQ,kind:'作業',lotNo:short,castingNo:'C0002',title:short,
   detail:{lotNo:short,castingNo:'C0002',mfgMaterial:'A5052'}});
  if(w.body.id)made.push(w.body.id);
  const basic={lotNo:short,castingNo:'C0002',mfgMaterial:'A5052'};
  await post('/api/access-mode',{mode:'edit'});   // 記録を書けるのは編集可能モードだけ
  const kept=await post('/api/measurement/backup',{id:short,status:'完了',equipment:EQ,lotNo:short,castingNo:'C0002',codec:'json-full-v32',
   payload:JSON.stringify({id:short,status:'完了',basic,settings:{registeredEquipment:EQ},measurements:{},
    workTime:{startAt:began.toISOString(),endAt:''}})});
  await post('/api/access-mode',{mode:'schedule'});
  rec('7: 作業時間に終わりの無い完了の記録を置けた',kept.status===200,JSON.stringify(kept).slice(0,160));
  await refresh();
  await W.until(page,sel=>!!document.querySelector(sel+' .sc-row-times'),rowOf(w.body.id),{ms:20000,what:'記録で完了した行に「時刻入力」'});
  const l7=await look(w.body.id);
  rec('7: 作業時間のそろわない記録で完了した行も「時刻未登録」と「時刻を入れる」',!!l7&&l7.need&&l7.badge==='時刻未登録'&&l7.btn,JSON.stringify(l7));
  if(process.env.WAVELOG_SHOT)await page.screenshot({path:process.env.WAVELOG_SHOT+'-row.png'});
  await page.click(rowOf(w.body.id)+' .sc-row-times');
  await page.waitForSelector('#sctForm',{timeout:10000});
  const f7=await page.evaluate(()=>({why:document.querySelector('.sct-lead span')?.textContent||'',
   start:document.getElementById('sctStart').value,from:document.getElementById('sctStartFrom').textContent}));
  const want7=new Date(began-began.getTimezoneOffset()*60000).toISOString().slice(0,16);
  rec('7: 窓が理由を言い、開始は記録に在る時刻から入る',/作業時間/.test(f7.why)&&f7.start===want7&&/測定の記録の開始/.test(f7.from),JSON.stringify([f7,want7]));
  if(process.env.WAVELOG_SHOT)await page.screenshot({path:process.env.WAVELOG_SHOT+'-form.png'});
  await page.click('#appConfirmOk');
  await W.until(page,sel=>!!document.querySelector(sel+' [data-times="manual"]'),rowOf(w.body.id),{ms:20000,what:'入れた時刻が出る'});
  const e7=await page.evaluate(id=>WL.scheduleView.entries().find(e=>String(e.id)===String(id)),w.body.id);
  rec('7: 登録すると入れた時刻が出て、記録との結び付きは残る',!!e7.actual&&e7.actual.manual===true&&e7.actualRecordId===short&&!e7.timesNeeded,
      JSON.stringify([e7.actual,e7.actualRecordId]));

  // ---- 6. 段「履歴」から直す ----
  await page.click('#scModeHistory');
  await W.until(page,()=>!!WL.scheduleHistory&&!WL.scheduleHistory.state().loading&&!!document.querySelector('#shScroll table'),
   null,{ms:20000,what:'履歴を読めた'});
  /* 入れた時刻は2時間半ほど前なので、現場歴の日（07:00）をまたぐと「今日」には出ない。行の日と次の日を期間で出す（§9.882）。 */
  const day=String(ent.actual.startAt).slice(0,10),shift=n=>{const d=new Date(day+'T12:00:00Z');d.setUTCDate(d.getUTCDate()+n);return d.toISOString().slice(0,10)};
  await page.click('[data-unit="range"]');await idle();
  await page.fill('#shTo',shift(1));await idle();
  await page.fill('#shFrom',shift(-1));await idle();
  const rowS1='#shScroll tr[data-id="'+s1+'"]';
  await W.until(page,sel=>!WL.scheduleHistory.state().loading&&!!document.querySelector(sel),rowS1,{ms:20000,what:'履歴に停止の行が出る'});
  const fixSel=`#shScroll [data-fix="${s1}"]`;
  const hasFix=await page.$(fixSel);
  rec('6: 段「履歴」の行に「時刻を直す」がある（手で入れた時刻だけ）',!!hasFix,'');
  /* 時刻を入れた停止は、その時刻・実際の分・手入力と出る（前は「入れた→外した」の日時と「見積」「外した」で出していた・§9.882）。 */
  const h6=await page.evaluate(sel=>{const q=c=>(document.querySelector(sel+' '+c)||{}).textContent||'';
   return {time:q('.sh-c-time'),min:q('.sh-c-min'),rec:q('.sh-c-rec')}},rowS1);
  const clock=t=>String(t).slice(11,16);
  rec('6: 時刻を入れた設備停止は、入れた開始〜終了で出る',h6.time.includes(clock(ent.actual.startAt)+'〜'+clock(ent.actual.endAt)),JSON.stringify(h6));
  rec('6: 所要は実際の分で、「見積」「外した」と言わない',!/見積/.test(h6.min)&&/^手入力/.test(h6.rec)&&!/外した/.test(h6.rec),JSON.stringify(h6));
  if(hasFix){
   await page.click(fixSel);
   await page.waitForSelector('#sctForm',{timeout:10000});
   const title=await page.textContent('#appConfirmTitle');
   const before=await page.evaluate(()=>document.getElementById('sctStart').value);
   await page.click('[data-sct="start:+5"]');
   await page.click('#appConfirmOk');
   const want=before.slice(11,16).split(':').map(Number);const m=want[0]*60+want[1]+5;
   const hhmm=`${String(Math.floor(m/60)%24).padStart(2,'0')}:${String(m%60).padStart(2,'0')}`;
   /* 「読み込み中でない」だけでは、再読込が始まる前に抜ける。直した時刻が行に出るまで待つ。 */
   await W.until(page,([id,t])=>{const r=document.querySelector(`#shScroll tr[data-id="${id}"] .sh-c-time`);
    return !WL.scheduleHistory.state().loading&&!!r&&r.textContent.includes(t)},[s1,hhmm],{ms:20000,what:'直した時刻が履歴に出た'});
   const after=await page.evaluate(id=>{const r=document.querySelector(`#shScroll tr[data-id="${id}"] .sh-c-time`);
    return r?r.textContent:''},s1);
   rec('6: 窓は「直す」と名乗る',/直す/.test(title),title);
   rec('6: 直した時刻が履歴に出る',after.includes(hhmm),`${after} ⊃ ${hhmm}?`);
  }
  rec('JSエラーが出ていない',!errs.length,errs.slice(0,2).join(' / '));
 }finally{
  for(const id of made)await post('/api/schedule/plan/delete',{equipment:EQ,id});
  if(rid)await post('/api/schedule/stop-reason-master/delete',{id:rid});
  await post('/api/access-mode',{mode:'edit'});
 }
},{viewport:{width:1728,height:1030}});
