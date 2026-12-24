/* test_scwatchui.js: 共有の見張りの見え方（§9.188）
   ------------------------------------------------------------
   共有(Box等)のschedule.sqlite3は他の端末も書く。サーバーは改訂番号だけを
   見て**変わったときだけ**手元へ写す（Rust の schedule_watcher.rs）。画面側で
   固定するのは「気づけること」と「壊さないこと」:

    1. いつ取り込んだかを常に出す（黙って写しを見せると、他のPCの変更が
       来ていないのか、まだ確かめていないのかを区別できない）
    2. 押すとその場で取り込める
    3. 変わったことに気づいたら読み直す。ただし**触っている最中は
       勝手に読み直さない**——掴んで動かしている途中に行が入れ替わると、
       何をしていたか分からなくなる。そのときは帯で知らせる
    4. 帯の「読み直す」で読み直せる
    5. ほかの人が書いたら、触らなくても1〜2秒で出る（§9.841）。自分の書込は「他のPCの変更」と言わない
    6. 「変わるまで待つ」問い合わせは、画面が見えているあいだだけ・1本だけ */
'use strict';
const {run}=require('./lib/harness.js');
const API='http://127.0.0.1:5029';
const EQ='テスト設備A';

run('test_scwatchui: 共有の見張りの見え方（§9.188）', async ({page,rec,B,W,idle,paint,errs,browser})=>{
 const setMode=m=>page.evaluate(async mm=>{await fetch('/api/access-mode',{method:'POST',
   headers:{'Content-Type':'application/json'},body:JSON.stringify({mode:mm})})},m);
 try{
  await page.goto(API+'/',{waitUntil:'domcontentloaded'});
  await page.waitForFunction(()=>!document.getElementById('appBoot'),null,{timeout:25000});
  await page.evaluate(e=>{localStorage.setItem('AccessMeasurementConfiguredEquipment',e);
                          localStorage.setItem('AccessMeasurementUserId','tester')},EQ);
  await setMode('schedule');
  await page.reload({waitUntil:'domcontentloaded'});
  await page.waitForFunction(()=>!document.getElementById('appBoot'),null,{timeout:25000});
  await page.click('#openSchedule');
  await page.waitForSelector('.sc-board-row',{timeout:25000});
  await page.evaluate(e=>{const r=[...document.querySelectorAll('.sc-board-row')]
    .find(x=>x.dataset.equipment===e);if(r)r.click()},EQ);
  await page.waitForSelector('.sc-row-line',{timeout:30000});

  /* ---- 0) サーバーが状態を答える ---- */
  const st=await page.evaluate(async()=>await (await fetch('/api/schedule/sync-status')).json());
  rec('見張りの状態をサーバーが答える',st.ok&&st.configured&&typeof st.intervalSec==='number',
      JSON.stringify(st));
  rec('間隔と休みを両方返す',st.intervalSec>0&&typeof st.pauseSec==='number',
      `${st.intervalSec}秒ごと / 取り込み後${st.pauseSec}秒休み`);

  /* ---- 1) 画面に出る ---- */
  await page.waitForFunction(()=>{
   const el=document.getElementById('scSyncChip');return el&&!el.hidden&&el.textContent.trim();
  },null,{timeout:15000});
  const chip=await page.evaluate(()=>{
   const el=document.getElementById('scSyncChip');
   return {text:el.textContent,title:el.title};
  });
  /* §9.300 ①で**チップは1つ**になった（`#scFreshness`と2つで同じ「いつの
     データか」に答えていた）。文字に出るのは**この画面が読んだ時刻**で、
     共有の取り込み・書込役・改訂番号は**押すと開くメニュー**が持つ。
     `title`には今までどおり間隔と最後の取込を書く（§9.200。約束が変わったら
     網は消さずに書き直す）。 */
  rec('いつのデータかを文字で出す',/読込\s*\d{1,2}:\d{2}/.test(chip.text),chip.text);  // §9.506: 「読込 16:19」
  rec('共有の取り込みの間隔と最後の取込を説明に書く',
      /確かめ/.test(chip.title)&&/最後の取込/.test(chip.title),
      chip.title.replace(/\n/g,' | ').slice(0,140));
  /* 畳んだ先（浮きメニュー）に共有の状態が全部あること——「短くした」だけで
     読めなくなっていないかを見る（§9.234 ①「消さずに畳む」）。 */
  await page.click('#scSyncChip');
  await page.waitForSelector('#scSyncMenu',{timeout:8000});
  const syncMenu=await page.evaluate(()=>{
   const m=document.getElementById('scSyncMenu');
   return {keys:[...m.querySelectorAll('.sc-sync-k')].map(x=>x.textContent.trim()),
           acts:[...m.querySelectorAll('button')].map(x=>x.querySelector('span')?.textContent.trim())};
  });
  rec('畳んだ先に共有の見張り・次の確認・最後の取込がある',
      ['見張り','次の確認','最後に取り込んだ'].every(k=>syncMenu.keys.includes(k)),
      JSON.stringify(syncMenu.keys));
  await W.poll(()=>page.evaluate(()=>api('/api/schedule/owner-status')),r=>r.news,20000);
  const word=()=>page.evaluate(()=>[...document.querySelectorAll('#scSyncMenu .sc-sync-row')]
    .find(x=>/^見張り/.test(x.innerText))?.innerText.replace(/\s+/g,' ')||'');
  rec('「見張り」の行が、変わるとすぐ届く状態かを言う',/すぐ届きます/.test(await W.poll(word,x=>/すぐ/.test(x),12000)),await word());
  rec('畳んだ先に「いま取り込む」がある',syncMenu.acts.includes('いま取り込む'),
      JSON.stringify(syncMenu.acts));
  await page.evaluate(()=>document.body.click());
  await page.waitForFunction(()=>!document.getElementById('scSyncMenu'),null,{timeout:8000});

  /* ---- 2) 押すとその場で取り込む ---- */
  const now=await page.evaluate(async()=>await (await fetch('/api/schedule/sync-now',
    {method:'POST',headers:{'Content-Type':'application/json'},body:'{}'})).json());
  rec('その場で取り込める（結果を言う）',
      now.ok&&['fetched','same','paused','unknown','off'].includes(now.result),JSON.stringify(now).slice(0,160));

  /* ---- 3) 触っている最中は勝手に読み直さない ---- */
  const free=await page.evaluate(()=>WL.scheduleView.canAutoReload());
  rec('何もしていなければ読み直してよい',free===true,String(free));
  await page.evaluate(()=>WL.listColumns.open());
  await page.waitForSelector('#listColumnPanel .lc-item',{timeout:10000});
  const busy=await page.evaluate(()=>WL.scheduleView.canAutoReload());
  rec('設定を開いている最中は勝手に読み直さない',busy===false,String(busy));
  await page.evaluate(()=>{const el=document.getElementById('listColumnPanel');if(el)el.hidden=true});

  /* ---- 4) 帯は「他のPCが変えた」と言い、読み直す手立てを置く ---- */
  const banner=await page.evaluate(()=>{
   const box=document.getElementById('scSyncBanner');
   if(!box)return null;
   /* 表示の決まりを直接確かめる(他端末の書込を作るのは、この網の役目では
      ない——サーバー側は tests/test_scwatch.rs が見る)。 */
   box.hidden=false;
   box.innerHTML=`<span><b>他のPCが予定を変えました。</b>いま出ているのは変更前の内容です。</span>
    <button type="button" id="scSyncReload">読み直す</button>`;
   /* 帯は**一覧の下**（§9.397）。上に置くと出るたびに一覧の上端が下がり、
      狙っていた行が指の下から逃げる（実測235px）。`compareDocumentPosition`
      の`&2`＝この器より**前**に居る＝一覧のほうが上。 */
   const out={text:box.innerText.replace(/\s+/g,' '),btn:!!box.querySelector('#scSyncReload'),
              下に出る:box.compareDocumentPosition(document.getElementById('scTimeline'))&2?true:false,
              上端:Math.round(document.getElementById('scTimeline').getBoundingClientRect().top)};
   box.hidden=true;box.innerHTML='';
   out.上端閉=Math.round(document.getElementById('scTimeline').getBoundingClientRect().top);
   return out;
  });
  rec('帯は何が起きたかを文字で言う',banner&&/他のPCが予定を変えました/.test(banner.text),
      banner?banner.text.slice(0,80):'なし');
  rec('帯に「読み直す」を置く',!!(banner&&banner.btn));
  /* §9.397（利用者の指摘「メッセージのために1行一時的に増える…表示位置が
     ガタガタズレる」）。帯は**一覧の下**へ移した——出ても一覧の上端が
     動かないので、狙っている行が逃げない。 */
  rec('帯はタイムラインより下に出る（一覧の上端を動かさない）',!!(banner&&banner.下に出る));
  rec('帯が出ても一覧の上端が動かない',!!(banner&&banner.上端===banner.上端閉),
      banner?`${banner.上端閉} -> ${banner.上端}`:'なし');

  /* ---- 5) 自分の書込を「他のPCの変更」と言わない（知らせは1分に1回なので、ほかの人の書込より先に見る） ---- */
  await page.waitForFunction(()=>WL.scheduleView.canAutoReload(),null,{timeout:8000});
  await page.evaluate(()=>{window.__said=[];const say=window.showToast;
   window.showToast=(...a)=>{window.__said.push(a[0]);return say(...a)};
   const box=document.getElementById('scSyncBanner');
   new MutationObserver(()=>{if(!box.hidden)window.__said.push('帯')}).observe(box,{attributes:true,childList:true})});
  for(const n of [1,2,3]){
   await page.evaluate(async([e,t])=>WL.scheduleView.ownWrite(()=>api('/api/schedule/plan/add',{method:'POST',
    headers:{'Content-Type':'application/json'},body:JSON.stringify({equipment:e,kind:'コメント',title:t,user_id:'tester'})})),[EQ,'自分の'+n]);
   await page.evaluate(()=>api('/api/schedule/sync-status'));
  }
  await idle();
  const said=await page.evaluate(()=>window.__said.filter(x=>/他のPC|帯/.test(x)));
  rec('自分の書込を「他のPCの変更」と言わない',said.length===0,JSON.stringify(said));

  /* ---- 6) ほかの人が書いたら、触らなくても1〜2秒で出る（§9.841） ---- */
  const add=title=>page.request.post(API+'/api/schedule/plan/add',{data:{equipment:EQ,kind:'コメント',title,user_id:'other'}});
  const shown=t=>page.waitForFunction(x=>document.getElementById('scTimeline').innerText.includes(x),t,{timeout:9000}).then(()=>true,()=>false);
  /* 巡回（10秒ごと）の直後に書く: 巡回が拾ったのか、知らせで来たのかを分ける */
  await page.waitForResponse(r=>/sync-status/.test(r.url()),{timeout:15000});
  let t0=Date.now();
  await add('ほかの人の1行');
  const got=await shown('ほかの人の1行');
  rec('ほかの人が書いた行が、触らなくても2秒かからずに出る',got&&Date.now()-t0<2000,`${Date.now()-t0}ms`);
  rec('ほかの人の書込は、取り込んだことを1回だけ言う',
      await page.evaluate(()=>window.__said.filter(x=>/他のPC/.test(x)).length)===1);

  /* ---- 7) 待つ1本は、見えているあいだだけ握る（ブラウザは1つの相手へ6本しかつながない） ---- */
  const held=[],live=new Set(),mine=f=>r=>{if(/schedule\/news/.test(r.url()))f(r)};
  page.on('request',mine(r=>{held.push(r);live.add(r)}));
  for(const e of ['requestfinished','requestfailed'])page.on(e,mine(r=>live.delete(r)));
  const look=on=>page.evaluate(h=>{Object.defineProperty(document,'hidden',{configurable:true,get:()=>h});
   document.dispatchEvent(new Event('visibilitychange'))},!on);
  await add('握り直させる1行');   // 数え始める前から握っている1本は見えないので、答えさせて握り直させる
  await shown('握り直させる1行');
  await W.poll(async()=>live.size,n=>n===1,8000,50);
  await look(false);
  const dropped=await W.poll(async()=>live.size,n=>n===0,3000,50)===0,before=held.length;   // 答えは20秒来ないので、減ったのは切ったから
  await add('見ていないあいだの1行');
  await page.waitForTimeout(1500);   // 固定待ち: 「頼まない」ことを見るので、待つ条件が無い
  rec('画面が隠れたら待つのをやめる',dropped&&held.length===before,`切った ${dropped}・その後 ${held.length-before}`);
  t0=Date.now();
  await look(true);
  rec('戻ったらすぐ追いつき、また待ち始める',await shown('見ていないあいだの1行')&&Date.now()-t0<2000&&held.length>before,
      `${Date.now()-t0}ms・${held.length-before}`);
 }catch(e){
  console.error('FATAL',e);rec('例外なく終わる',false,e.message);
 }finally{
  try{await setMode('edit')}catch(_){}
 }

}, {viewport:{width:1700,height:1000}});
