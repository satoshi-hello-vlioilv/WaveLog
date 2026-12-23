/* 設備停止分類マスタ(§5.3.1)と入力支援(§9.49)の検証 */
'use strict';
const {run}=require('./lib/harness.js');
/* 触る前の行を控える（§9.362 ⑤）。製品の「削除」は**論理削除**（`有効=0`）
   なので、APIで消しても行は残る。**この実行で増えた行だけ**を素の表から
   片付ける（名前で拾うと、同じ名前を使う他の網の期待と食い違う・§9.284）。 */
const H=require('./lib/harness.js');
const SNAP_TABLES=['設備停止マスタ','設備停止分類マスタ'];
let snapM=null;
run('test_stopcat: 設備停止分類マスタ(§5.3.1)と入力支援(§9.49)の検証', async ({page,rec,B,W,idle,paint,errs,browser})=>{
 snapM=await H.masterSnapshot(SNAP_TABLES);
 page.on('console',m=>{if(m.type()==='error')errs.push('console: '+m.text())});

 /* **待つのは時間ではなく条件**（§9.102）。1.2秒の固定待ちだと、
    再起動直後の1本目（マスタDBの列を足す移行がその場で走る）で
    間に合わず、**一覧が空のまま**「既定の分類が入っていない」と出る
    ——実際に通しの1本目でだけ落ちた。一覧が組み上がるまで待つ。 */
 const openTab=async key=>{
  await W.nav(page,'#openMasterMaint');
  /* 器が**在る**ことだけを待つ（§9.814）。設備停止マスタは専用の画面で、この器を伏せる。読み込みの初めに一瞬だけ
     見える器を「見えるまで」待っていたので、答えが速くなるとその一瞬を見逃して落ちた。描けたかは下の条件が見る。 */
  await page.waitForSelector('#masterMaintForm',{state:'attached',timeout:10000});
  await page.evaluate(k=>{const b=document.querySelector(`[data-master="${k}"]`);if(b)b.click()},key);
  try{
   await page.waitForFunction(k=>{
    const nav=document.querySelector(`#masterMaintNav [data-master="${k}"]`);
    if(!nav||!nav.classList.contains('active'))return false;
    const list=document.getElementById('masterMaintList');
    if(!list)return false;
    const form=document.getElementById('masterMaintForm');
    /* 1画面まるごとの専用画面（共通設定＝`.mm-form-page`）は`.mm-list-wrap`を
       CSSで畳むので、一覧の器には読み込み中の文字が**出たまま残る**。
       その画面では中身を待たない——待つと永久に終わらない。

       **`offsetParent`で「畳んである」を測らないこと**（§9.346）。以前は
       `list.offsetParent===null`なら`true`（＝待ち終わり）としていたが、
       これは「畳んである」だけでなく**「まだ組み上がっていない」でも真**に
       なる。再起動直後の1本目はマスタDBの移行がその場で走るぶん組み上がりが
       遅く、**まだ空の一覧を「出来上がった」と読んで**素通りし、
       `.mm-row`が0件のまま「既定の分類が入っていない」と報告していた
       （通しの1本目でだけ落ちる）。畳んであるかは**器の印で見る**。 */
    if(form&&form.classList.contains('mm-form-page'))return true;
    if(!list.children.length)return false;
    /* **失敗の知らせも「待ち終わり」として受ける。** これを待ち続けると
       20秒かけて「来なかった」としか言えない。中身の判定は下でする。 */
    if(list.querySelector('.mm-empty.error'))return true;
    return !/読み込んでいます/.test(list.textContent||'');
   },key,{timeout:20000});
   /* **「読み込みに失敗しました」を「行が0件」と混同しないこと。**
      `loadMaintInner()`のcatchは一覧を`.mm-empty.error`1件で置き換えるので、
      上の待ちは通り、次の`.mm-row`の数え上げが0件になる——**サーバーが
      500を返したのに「既定の分類が入っていない」と報告される**ことになり、
      直す場所を丸ごと取り違える（実際に通しで1度そうなった。原因は
      読む口が共有DBに触る一度きりの引き継ぎ（いまは起動のときだけ・§9.806）を
      通ることで、この網とは無関係の既存の脆さだった）。
      失敗はその場で理由ごと投げる。 */
   const bad=await page.evaluate(()=>{
    const el=document.querySelector('#masterMaintList .mm-empty.error');
    return el?(el.textContent||'').trim():'';
   });
   if(bad)throw Error(`${key}の一覧が読み込めなかった: ${bad}`);
  }catch(e){
   /* **落ちたときに何が出ていたかを言う**——「待っても来なかった」だけでは
      取りに行けていないのか描けていないのかが分からない。 */
   const st=await page.evaluate(k=>{
    const nav=document.querySelector(`#masterMaintNav [data-master="${k}"]`);
    const list=document.getElementById('masterMaintList');
    const form=document.getElementById('masterMaintForm');
    return {nav:nav?nav.className:'(無い)',
            子:list?list.children.length:-1,
            文:list?(list.textContent||'').trim().slice(0,60):'(無い)',
            器:form?form.className:'(無い)'};
   },key).catch(()=>null);
   throw Error(`${key}のタブが開かない: ${JSON.stringify(st)} / ${errs.slice(-2).join(' | ')}`);
  }
 };
 await page.goto('http://127.0.0.1:5029/',{waitUntil:'domcontentloaded'});
 await page.waitForSelector('#openMasterMaint',{timeout:15000});
 await page.evaluate(v=>{try{localStorage.setItem('AccessMeasurementUserId',v)}catch(e){}},'test');

 // ---- (1) 分類は「設備停止マスタ」の左ペインに並ぶ（§9.397で統合） ----
 /* 分類の独立したタブは無くなった（利用者の指示「設備停止分類と内訳と
    設備停止名の登録を…『設備停止マスタ』としてマスタ統合してほしい」）。
    見るものは同じ——**既定の分類が読める**こと。 */
 await openTab('stopReason');
 /* 1行出たかではなく、既定の分類がそろうまで待つ（§9.825）。開いた直後は続けて描き直すので、間の空の一瞬を読むことがある */
 const base=['保全','段取り','待ち','突発'];
 await W.until(page,want=>{const t=[...document.querySelectorAll('.ssb-cat-row b')].map(b=>b.textContent);return want.every(w=>t.some(x=>x.includes(w)))},base,{ms:15000,what:'既定の分類が並ぶ'});
 const cats=await page.$$eval('.ssb-cat-row b',rs=>rs.map(r=>r.textContent.trim()));
 rec('設備停止マスタの左ペインに分類が並ぶ',cats.length>0,cats.join('/'));
 rec('既定の分類(保全・段取り・待ち・突発)が入っている',
   base.every(c=>cats.some(x=>x.includes(c))),cats.join('/'));

 // ---- (2) 設備停止マスタの「分類」が分類マスタ連動の選択欄になっている ----
 /* 停止内容そのものは右の「基本」の段でその場で作る（§9.598 1g）。欄の組み立ては汎用の窓と同じ1本
    （`WL.mm.inlineFields`）——同じマスタの編集の作法を2通り持たない。入口は頭の「＋ 停止内容を追加」。 */
 await page.click('#ssbAddStop');
 await page.waitForSelector('#ssbBasicForm .mm-field',{timeout:5000});
 await W.until(page,()=>!!document.querySelector('[data-combo-select="category"]'),null,{ms:8000,what:'分類の選択欄'});
 await idle();
 const combo=await page.evaluate(()=>{
  const sel=document.querySelector('[data-combo-select="category"]');
  if(!sel)return null;
  return {opts:[...sel.options].map(o=>o.value),hasNew:[...sel.options].some(o=>o.value==='__new__')};
 });
 rec('分類は自由入力ではなく一覧から選ぶ形になっている',!!combo,JSON.stringify(combo));
 rec('選択肢が分類マスタの登録値から作られる',
   !!combo&&['保全','段取り','待ち','突発'].every(c=>combo.opts.includes(c)),JSON.stringify(combo&&combo.opts));
 rec('「＋ 新しく追加」で未登録の分類も入れられる',!!combo&&combo.hasNew);

 // ---- (3) 標準所要分が上下ボタン付きの数値入力になっている ----
 const num=await page.evaluate(()=>{
  const wrap=document.querySelector('.mm-field-num [data-num-wrap]');
  if(!wrap)return null;
  const input=wrap.querySelector('.mm-num-input');
  return {btns:wrap.querySelectorAll('[data-num-step]').length,
          align:getComputedStyle(input).textAlign,
          unit:wrap.querySelector('.mm-num-unit')?.textContent||''};
 });
 rec('数値欄に増減ボタンが2つ付く',!!num&&num.btns===2,JSON.stringify(num));
 rec('数値は右づめで表示される',!!num&&num.align==='right',JSON.stringify(num));
 rec('単位が添えられる',!!num&&num.unit==='分',JSON.stringify(num));

 // 増減ボタンを押すと step(5) ずつ動く
 /* **押せることを先に確かめる**（§9.221 ④）。器の幅の配り方を間違えると
    ボタンが隣の欄の下へ潜り込み、`page.click`が30秒待って落ちる——
    そのときログに残るのは「Timeout」だけで、何に覆われたのかが読めない。 */
 const plusHit=await page.evaluate(()=>{
  const b=document.querySelector('.mm-field-num [data-num-step="1"]');
  if(!b)return{無い:true};
  const r=b.getBoundingClientRect();
  const top=document.elementFromPoint(Math.round(r.left+r.width/2),Math.round(r.top+r.height/2));
  return{幅:Math.round(r.width),高さ:Math.round(r.height),
    上に居るもの:top?(top.tagName+'.'+(top.className||'')).slice(0,60):'なし',
    自分:top===b||!!(top&&b.contains(top))};
 });
 rec('＋ボタンが実際に押せる位置に出ている',plusHit.自分===true,JSON.stringify(plusHit));
 await page.click('.mm-field-num [data-num-step="1"]');
 await page.click('.mm-field-num [data-num-step="1"]');
 await page.click('.mm-field-num [data-num-step="1"]');
 const after3=await page.$eval('.mm-num-input',i=>i.value);
 rec('＋ボタン3回で5分刻みに増える',after3==='15',after3);

 // ---- (4) 未登録の分類を入力して保存すると分類マスタへ連動登録される ----
 const uniq='検査'+Date.now().toString().slice(-5);
 await page.selectOption('[data-combo-select="category"]','__new__');
 await page.fill('[data-combo-new="category"]',uniq);
 // 対象設備は単一選択のプルダウンから複数選択のタグ入力になった(§9.81)ので、
 // 候補を出してから選ぶ。
 await page.click('[data-equipment-search="equipment"]');
 await page.click('[data-equipment-suggest="equipment"] [data-pick="テスト設備A"]');
 await page.fill('[data-field="name"]','連動テスト'+uniq);
 await page.click('#ssbBasicSave');
 await W.until(page,n=>document.querySelector('.ssb-detail .ssb-title')?.textContent===n&&document.querySelector('#ssbBasicSave')?.textContent==='保存',
   '連動テスト'+uniq,{ms:15000,what:'保存して、作った停止内容が右に開く'});
 await idle();
 const catsAfter=await page.evaluate(async()=>{
  const r=await fetch('/api/schedule/stop-category-master').then(x=>x.json());
  return (r.items||[]).map(i=>i.name);
 });
 rec('未登録の分類が分類マスタへ自動登録される',catsAfter.includes(uniq),catsAfter.join('/'));

 // 設備停止マスタを開き直すと、増えた分類が左ペインに出る（§9.397）
 await openTab('stopReason');
 await page.waitForSelector('.ssb-cat-row',{timeout:15000});
 const cats2=await page.$$eval('.ssb-cat-row b',rs=>rs.map(r=>r.textContent.trim()));
 rec('左ペインの分類にも反映される',cats2.some(c=>c.includes(uniq)),cats2.join('/'));

 // ---- (5) 使用中の分類は確認なしに消さない ----
 const del=await page.evaluate(async u=>{
  const list=await fetch('/api/schedule/stop-category-master').then(x=>x.json());
  const id=(list.items||[]).find(i=>i.name===u)?.id;
  const r=await fetch('/api/schedule/stop-category-master/delete',{method:'POST',
    headers:{'Content-Type':'application/json'},body:JSON.stringify({id,user_id:'test'})});
  return {status:r.status,body:await r.json()};
 },uniq);
 rec('使用中の分類は件数を示して削除を止める',
   del.status===409&&del.body.code==='stop_category_in_use',JSON.stringify(del));

 /* 後片付け: この2件を消してから先へ進む。設備停止マスタと分類マスタは
    共有DBではなく master.sqlite3 にあり、ランナーのフィクスチャ差し替え
    (仕掛/品質/共有スケジュール)では戻らない。**残すと実行のたびに増え続け**、
    設備停止マスタの一覧も分類の選択肢も「連動テスト検査…」で埋まる
    (実際に88件たまっていた)。使用中の分類は消せないので、停止理由が先。
    削除は業務仕様どおり論理削除なので、行そのものは残る(有効=0)。ここで
    確かめるのは「一覧・選択肢に出てこないこと」。 */
 await page.evaluate(async u=>{
  const post=(p,b)=>fetch(p,{method:'POST',headers:{'Content-Type':'application/json'},
    body:JSON.stringify(Object.assign({user_id:'test'},b))});
  const rs=await fetch('/api/schedule/stop-reason-master').then(x=>x.json());
  for(const it of (rs.items||[])) if(it.name==='連動テスト'+u)
    await post('/api/schedule/stop-reason-master/delete',{id:it.id});
  const cs=await fetch('/api/schedule/stop-category-master').then(x=>x.json());
  for(const it of (cs.items||[])) if(it.name===u)
    await post('/api/schedule/stop-category-master/delete',{id:it.id});
 },uniq);
 const leftover=await page.evaluate(async u=>{
  const rs=await fetch('/api/schedule/stop-reason-master').then(x=>x.json());
  const cs=await fetch('/api/schedule/stop-category-master').then(x=>x.json());
  return {stop:(rs.items||[]).some(x=>x.name==='連動テスト'+u),
          cat:(cs.items||[]).some(x=>x.name===u)};
 },uniq);
 rec('検証で作ったデータを一覧・選択肢へ残さない',!leftover.stop&&!leftover.cat,JSON.stringify(leftover));

 // ---- (6) パス設定タブ: 参照ボタン・ドロップ領域・RNE状態表示 ----
 await openTab('pathConfig');
 const pc=await page.evaluate(()=>({
  browse:document.querySelectorAll('[data-path-browse]').length,
  drop:document.querySelectorAll('[data-path-drop]').length,
  nums:document.querySelectorAll('#masterMaintForm .mm-num-input').length,
  rne:!!document.querySelector('#rnePanel'),
  runBtn:!!document.querySelector('#rneRunBtn'),
  /* 落ちたときに「何を見ていたか」を言う（開いていたタブ・器の印・中身の頭）。 */
  at:((document.querySelector('#masterMaintNav .active')||{}).dataset||{}).master||'',
  form:(document.getElementById('masterMaintForm')||{}).className||'',
  head:((document.getElementById('masterMaintList')||{}).textContent||'').replace(/\s+/g,' ').slice(0,60),
 }));
 /* §9.202で「測定データバックアップの複製先」を共通設定から
    「測定データの保存」タブへ移したので、ここのパス欄は3つ
    （共有スケジュール・RNE資材・symnavim.conf）。 */
 rec('パス欄に「参照…」ボタンが付く',pc.browse>=3,JSON.stringify(pc));
 rec('パス欄がドラッグ&ドロップを受け付ける',pc.drop>=3,JSON.stringify(pc));
 rec('間隔などの数値欄も増減ボタン付きになる',pc.nums>=3,JSON.stringify(pc));
 rec('RNE抽出の状態表示パネルがある',pc.rne&&pc.runBtn,JSON.stringify(pc));

 await idle();
 await W.until(page,()=>(document.querySelector('#rnePanel')?.innerText||'').trim().length>0,null,{ms:8000,what:'RNE抽出の状態が描かれる'});
 const rneText=await page.$eval('#rnePanel',e=>e.innerText.replace(/\n+/g,' | '));
 rec('抽出が停止中の理由と有効化の手順を画面に出す',
   /network|local/.test(rneText)&&/再起動/.test(rneText),rneText.slice(0,160));

 /* 参照ダイアログが開き、サーバー側の実際のパスを辿れる。
    **この画面に実在する欄で押すこと**——`sikalotnow_path`はデータ接続の
    カード側へ移った(§9.168)ので、ここには無い。無い相手を押しに行くと
    30秒待ってFATALになり、**この節の残り2件が一度も動かない**(実際に
    そうなっていた)。
    **段（タブ）を開いてから押すこと**(§9.267)——置き場の欄は「置き場」の
    段に移った。DOMには在るが**見えていない**ので、開かずに押すと
    「element is not visible」で30秒待って落ちる(実際に落ちた)。
    段は**名前で開く**(番号だと段が1つ増えただけで落ちる)。 */
 await page.evaluate(()=>{
  const t=[...document.querySelectorAll('#masterMaintForm .mm-tab')]
   .find(e=>e.textContent.includes('置き場'));
  if(t)t.click();
 });
 await page.waitForSelector('[data-path-browse="schedule_share_path"]',{state:'visible',timeout:15000});
 await page.click('[data-path-browse="schedule_share_path"]');
 await page.waitForSelector('#pathPickerModal:not([hidden])',{timeout:5000});
 await idle();
 const picker=await page.evaluate(()=>({
  path:document.querySelector('#pathPickerPath')?.value||'',
  rows:document.querySelectorAll('.pathpick-row').length,
  places:document.querySelectorAll('.pathpick-place').length,
 }));
 rec('参照ダイアログがサーバー上の実際のパスを表示する',
   picker.path.startsWith('/'),JSON.stringify(picker));
 rec('よく使う場所へワンクリックで飛べる',picker.places>0,JSON.stringify(picker));
 /* **中身は「よく使う場所」へ飛んでから見る**——開いた時点の場所は欄の値
    （検証用の置き場）なので、そこに下位フォルダがあるとは限らない。
    実際、検証用の作業フォルダにはファイルが1つあるだけで**フォルダは0件**
    で、`rows>0`は置き場の作り方しだいで落ちる網だった（今までは手前の
    クリックがFATALになっていて、この2件が一度も動いていなかった）。 */
 await page.evaluate(()=>{const p=document.querySelector('.pathpick-place');if(p)p.click()});
 await idle();
 const jumped=await page.evaluate(()=>({
  path:document.querySelector('#pathPickerPath')?.value||'',
  rows:document.querySelectorAll('.pathpick-row').length,
  dirs:document.querySelectorAll('.pathpick-row.is-dir').length,
 }));
 rec('飛んだ先の中身が実際に並ぶ',jumped.rows>0&&jumped.dirs>0,JSON.stringify(jumped));
 // フォルダを1つ潜って「選択」→ 入力欄へ実パスが入る
 await page.evaluate(()=>{const r=[...document.querySelectorAll('.pathpick-row.is-dir')][0];if(r)r.click()});
 await idle();
 await page.click('#pathPickerPick');
 await W.until(page,()=>document.querySelector('#pathPickerModal').hidden,null,{ms:5000,what:'フォルダ選択の窓が閉じる'});
 const filled=await page.$eval('[data-pc-field="schedule_share_path"]',i=>i.value);
 /* **潜った先が入ること**まで見る（開いた時点の値がそのまま残っていても
    `/`で始まるので、それだけでは何も確かめていない）。 */
 rec('選んだ場所が入力欄へ入る(手入力不要)',
   filled.startsWith('/')&&filled!==picker.path,`${filled} (開いた時点: ${picker.path})`);

  try{if(snapM)await H.dropNewMasterRows(snapM)}
  catch(e){console.log('!! 増えた行を消せませんでした: '+(e&&e.message||e))}
}, {viewport:{width:1700,height:1000}});
