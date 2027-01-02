/* test_storageui.js: 置き場を1枚で見せて、その場で直す（§9.267、利用者の指示
   「マスタの置き場、スケジュールの置き場、測定データの置き場、バックアップの
   置き場などを含めた全ての設定を共通設定に視覚的に表現した上でそのままその
   表示とリンクして設定を簡単にわかりやすく出来るように参照ボタンや
   ドラッグ&ドロップなど、使い勝手の良い機能も使って」）。

   固定するのは6つ。
    ① 置き場が**1枚**に出る（3群・本体3つが必ず居る）
    ② 直せる置き場には**欄と「参照…」とドロップ先**がその場にある
    ③ 直せないものは欄を出さない（押せるのに効かないものを残さない・§4）
    ④ 無い置き場には「作る」が出て、**下見を見るまで作らない**
    ⑤ `config/local.json` の4つも同じ画面から直せる（**画面の外に残さない**）
    ⑤' 保存は**保存値**を送る（効いている値を送り返して焼き付けない・§9.250 ⑩）
    ⑥ 置き場を持つ画面は**共通設定の1つ**（§9.207 入口は1つ・§9.619 で測定データの保存を消した） */
'use strict';
const {run}=require('./lib/harness.js');
const B='http://127.0.0.1:5029';
const setMode=async m=>{await fetch(B+'/api/access-mode',{method:'POST',
 headers:{'Content-Type':'application/json'},body:JSON.stringify({mode:m})})};
/* 検証で触るパス設定は必ず元へ戻す（§9.121。置き土産が次の実行を狂わせる）。 */
let savedShareDir=null;
const readShareDir=async()=>{
 const r=await (await fetch(B+'/api/path-config-master')).json();
 return String((r.values||{}).records_share_dir||'');
};
const writeShareDir=async v=>{
 await fetch(B+'/api/path-config-master',{method:'POST',
  headers:{'Content-Type':'application/json'},
  body:JSON.stringify({records_share_dir:v,user_id:'test_storageui'})});
};
run('test_storageui: 置き場を1枚で見せて、その場で直す（§9.267）', async ({page,rec,B,W,idle,paint,errs,browser})=>{
 try{
 await setMode('edit');
 savedShareDir=await readShareDir();
 const tab=async label=>{await page.evaluate(l=>{const t=[...document.querySelectorAll('#masterMaintNav [data-master]')]
   .find(x=>x.textContent.includes(l));if(t)t.click()},label);await idle()};
 /* 段は**名前で開く**（番号だと段が1つ増えただけで落ちる・§9.261）。 */
 const openSection=async label=>{await page.evaluate(l=>{
   const t=[...document.querySelectorAll('.mm-tabbar.is-page .mm-tab')].find(x=>x.textContent.includes(l));
   if(t)t.click();},label);await idle()};

 await page.goto(B+'/',{waitUntil:'domcontentloaded'});
 await page.waitForSelector('#openMasterMaint',{timeout:15000});
 await page.evaluate(()=>localStorage.setItem('AccessMeasurementConfiguredEquipment','テスト設備A'));
 await page.reload({waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 await page.click('#openMasterMaint');
 await W.until(page,()=>document.body.classList.contains('mm-mode'),null,{what:'マスタ管理が開く'});
 await idle();

 // ---- 前提: 無い置き場を1つ作っておく（「作る」の道を実際に通すため） ----
 // **材料は自分で注ぎ込む**——共有の置き場が設定済みの保証は無く、
 // 「無ければ素通り」の書き方だと直す前でも通ってしまう。
 const missing='/tmp/wl-storageui-'+Date.now()+'/records';
 await writeShareDir(missing);

 await tab('共通設定');
 await openSection('置き場');

 // ---- ① 1枚に出る ----
 const map=await page.evaluate(()=>{
  const rows=[...document.querySelectorAll('.pc-store-row')].map(r=>({
    key:r.dataset.storeKey,
    label:(r.querySelector('.pc-store-label')||{}).textContent||'',
    exists:(r.querySelector('.pc-store-exists')||{}).textContent||'',
    kind:(r.querySelector('.pc-store-kind')||{}).textContent||'',
    input:!!r.querySelector('input[data-field]'),
    browse:!!r.querySelector('.mm-path-browse'),
    drop:!!r.querySelector('[data-path-drop]'),
    make:!!r.querySelector('[data-pc-make]'),
    visible:!!r.offsetParent}));
  return {rows:rows.filter(r=>!/^lc:/.test(r.key)),extra:rows.filter(r=>/^lc:/.test(r.key)),
    readHead:((document.querySelector('[data-store-group="read"]>summary')||{}).textContent||'').replace(/\s+/g,' '),
    readOpen:!!(document.querySelector('[data-store-group="read"]')||{}).open,
    groups:[...document.querySelectorAll('.pc-store-group')].map(g=>g.dataset.storeGroup),
    lc:[...document.querySelectorAll('[data-lc-field]')].map(x=>x.dataset.lcField)};
 });
 const byKey=k=>map.rows.find(r=>r.key===k)||{};
 rec('置き場が1枚に出る（本体3つが必ず居る）',
   ['master','schedule','recordsShare'].every(k=>byKey(k).key),
   map.rows.map(r=>r.key).join(','));
 /* 並びは**よく直す順**（§9.583）: みんなで使う → この端末の中 → 読むだけ（ここでは直さない・行き先だけ）。 */
 rec('群は3つ（みんなで使う／この端末の中／読むだけ）',
   map.groups.join(',')==='share,terminal,read',map.groups.join(','));
 rec('置き場の種類を文字で出す（色だけで伝えない）',
   map.rows.filter(r=>r.kind).length>=3,
   map.rows.map(r=>r.key+':'+r.kind).join(' '));
 rec('在るかどうかも文字で出す',
   map.rows.every(r=>r.exists),map.rows.map(r=>r.key+':'+r.exists).join(' '));
 /* **直す欄を持つ行は畳まない**。読むだけの群は全部そろっていれば畳み、**見出しが件数と状態を言う**（§9.261・§9.583）。 */
 rec('直す欄を持つ行は畳まれずに見えている',
   map.rows.filter(r=>r.input).every(r=>r.visible),map.rows.filter(r=>r.input&&!r.visible).map(r=>r.key).join(',')||'全部見えている');
 rec('畳んだ「読むだけ」は見出しが件数と状態を言う（開かずに読める）',
   map.readOpen||(/4か所/.test(map.readHead)&&/すべてあります|まだ無い|未設定|確かめられない/.test(map.readHead)),map.readHead);

 // ---- ② 直せる置き場は、その場に欄と参照…とドロップ先がある ----
 rec('直せる置き場は欄・参照…・ドロップ先がその場にある',
   ['master','schedule','recordsShare'].every(k=>byKey(k).input&&byKey(k).browse&&byKey(k).drop),
   JSON.stringify(['master','schedule','recordsShare'].map(k=>({k,...byKey(k)}))));
 // ---- ③ 直せないものは欄を出さない ----
 rec('直せないものに欄を出さない（作り直せるファイル）',
   byKey('work').key&&!byKey('work').input&&!byKey('work').make,
   JSON.stringify(byKey('work')));

 // ---- ④ 無い置き場には「作る」が出て、下見を見るまで作らない ----
 rec('前提: 共有の測定データの置き場が「まだありません」になっている',
   byKey('recordsShare').exists.includes('まだ'),byKey('recordsShare').exists);
 rec('無い置き場には「作る」が出る',byKey('recordsShare').make===true,
   JSON.stringify(byKey('recordsShare')));
 rec('在る置き場には「作る」を出さない（在るものを作りに行ったように見せない）',
   byKey('master').make===false,JSON.stringify(byKey('master')));
 /* **下見は1つも作らない**——サーバー側は`test_storage.rs`が見ているので、
    ここは「押すと確認の窓が出て、そこに作るものが並ぶ」ことを見る。 */
 await page.evaluate(()=>document.querySelector('[data-pc-make]').click());
 await page.waitForSelector('#appConfirmModal:not([hidden])',{timeout:15000});
 const cfm=await page.evaluate(()=>({
   title:(document.querySelector('#appConfirmTitle')||{}).textContent||'',
   items:[...document.querySelectorAll('.pc-make-list code')].map(x=>x.textContent),
   ok:(document.querySelector('#appConfirmOk')||{}).textContent||''}));
 rec('押すと「何を作るか」を1つずつ並べて確認する',
   cfm.items.length>0&&/作る/.test(cfm.ok),JSON.stringify(cfm));
 rec('確認には作られるパスそのものが出る',
   cfm.items.some(x=>x.includes('records')),cfm.items.join(' / '));
 await page.click('#appConfirmCancel');await page.waitForSelector('#appConfirmModal',{state:'hidden',timeout:8000});
 const stillMissing=await (await fetch(B+'/api/storage-layout')).json();
 rec('キャンセルしたら1つも作らない',
   (stillMissing.items||[]).find(x=>x.key==='recordsShare').exists===false,
   JSON.stringify((stillMissing.items||[]).find(x=>x.key==='recordsShare')||{}));

 // ---- ⑤ config/local.json の4つも同じ画面から直せる ----
 rec('config/local.json の4つも同じ画面に出る（画面の外に残さない）',
   ['db_dir','master_db_path','records_db_path','master_share_mode']
     .every(k=>map.lc.includes(k)),map.lc.join(','));
 const lcInfo=await page.evaluate(()=>{
  const el=document.querySelector('[data-lc-field="master_db_path"]');
  const row=el&&el.closest('.pc-store-row');
  const grp=row&&row.closest('[data-store-group]');
  return {value:el?el.value:null,placeholder:el?el.placeholder:'',
    tag:grp?((grp.querySelector('summary')||{}).textContent||'')+' '+((grp.querySelector('summary [data-tip]')||{dataset:{}}).dataset.tip||''):'',
    foot:row?(row.querySelector('.pc-store-more')||{}).textContent||'':''};
 });
 /* **保存値を出す**——効いている値を欄へ入れると、画面が送り返すだけで
    値が焼き付く（§9.250 ⑩と同じ形）。 */
 rec('欄に出るのは保存値（効いている値ではない）',lcInfo.value==='',JSON.stringify(lcInfo));
 rec('いま効いている値は欄の薄字と補足（⋯）が言う',/既定: .*master\.sqlite3/.test(lcInfo.placeholder)&&/いま/.test(lcInfo.foot),
   lcInfo.placeholder+' / '+lcInfo.foot.slice(0,60));
 rec('この端末だけの設定だと文字で言う（群の名前と ⓘ）',/この端末の中/.test(lcInfo.tag)&&/config\/local\.json/.test(lcInfo.tag),lcInfo.tag.slice(0,90));
 rec('効くタイミングを書く（再起動）',/再起動/.test(lcInfo.foot),lcInfo.foot.slice(0,80));
 /* ⋯ を押すと補足が浮く（浮いた面は行の中の控えの写し）。 */
 await page.click('[data-store-key="master"] [data-pc-more]');
 await W.until(page,()=>!!document.querySelector('.wl-menu.pc-more'),null,{ms:5000,what:'⋯ の補足が浮く'});
 const more=await page.evaluate(()=>(document.querySelector('.wl-menu.pc-more')||{}).textContent||'');
 rec('⋯ を押すと出どころ・効く時・メモが浮く',/出どころ/.test(more)&&/効く時/.test(more),String(more).slice(0,80));
 await page.keyboard.press('Escape');

 // ---- ⑤* 同じ設定の欄を画面に2つ置かない（§9.207 入口は1つ） ----
 /* 保存は `#masterMaintForm` の `[data-pc-field]` を**全部**集めるので、
    同じ鍵の欄が2つあるとDOM順で後の側が勝つ＝どちらが効くのか分からなくなる。
    実際に `rne_assets_dir` が置き場の行とRNE抽出の節の両方に出ていた。 */
 const dup=await page.evaluate(()=>{
  const seen={};
  document.querySelectorAll('#masterMaintForm [data-pc-field]').forEach(e=>{
   const k=e.dataset.pcField;(seen[k]=seen[k]||[]).push(e.closest('.pc-store-row')?'置き場':'節');
  });
  const lc={};
  document.querySelectorAll('#masterMaintForm [data-lc-field]').forEach(e=>{
   const k=e.dataset.lcField;lc[k]=(lc[k]||0)+1;
  });
  return {pc:Object.entries(seen).filter(([,v])=>v.length>1),
          lc:Object.entries(lc).filter(([,n])=>n>1)};
 });
 rec('同じ設定の欄を画面に2つ置かない',
   dup.pc.length===0&&dup.lc.length===0,JSON.stringify(dup));
 /* 欄を1つに絞ったぶん、**直す場所へは連れて行く**（§4。押せるのに
    効かない欄を残さない代わりに、行き先を必ず出す）。 */
 const roRow=await page.evaluate(()=>{
  const r=document.querySelector('[data-store-key="rneAssets"]');
  return r?{input:!!r.querySelector('input[data-field]'),
            jump:!!r.querySelector('[data-pc-jump],[data-pc-goto]')}:null;
 });
 rec('欄を持たない置き場は、直す場所へ連れて行く',
   !roRow||(!roRow.input&&roRow.jump),JSON.stringify(roRow));

 // ---- ⑤'' マスタの一言は共有かどうかで違う（旧 test_pcshare より・§9.263） ----
 // **置いていない端末に「共有で動いています」と書かない。**
 const mNote=await page.evaluate(()=>{
  const r=document.querySelector('[data-store-key="master"]');
  return (r&&(r.querySelector('.pc-store-note')||{}).textContent||'').trim();
 });
 rec('マスタの置き場の状態を文で書く',
   /この端末の中だけ|共有で動いています/.test(mNote),mNote.slice(0,60));
 rec('共有へ移したらどうなるかを書く',/順番待ち/.test(mNote),mNote.slice(0,60));

 // ---- ⑤''' 判定はサーバーが持つ（§9.163。旧 test_pcshare より） ----
 const srv=await (await fetch(B+'/api/storage-layout')).json();
 rec('サーバーが置き場の一覧を答える',(srv.items||[]).length>=6,String((srv.items||[]).length));
 rec('サーバーが種類・在るか・効くタイミングを答える',
   (srv.items||[]).every(x=>'kind' in x&&'exists' in x&&x.when),
   JSON.stringify((srv.items||[])[0]||{}).slice(0,120));
 /* **画面のJSに判定を書き写していないこと**——2つの答えが出ると、
    片方だけ直した状態が作れる。 */
 /* §9.324 R3: 共通設定の画面は master-data.js（定義は master-defs.js）。 */
 const js=(await Promise.all(['master/master-defs','master/master-maint','master/master-data']
   .map(n=>fetch(B+'/static/js/'+n+'.js').then(r=>r.text()))).catch(()=>[])).join('\n');
 if(js.length<20000)throw new Error('画面のJSを読めていない（取れた長さ '+js.length
   +'）——空の材料では「書き写していない」が必ず通る');
 rec('画面のJSにUNC判定を書き写していない',
   js.length>0&&!/is_network_path|startsWith\('\\\\\\\\'\)/.test(js),
   js.length?'ok':'JSを読めませんでした');

 // ---- ⑦ 設定ファイルを読めないまま始まったら、最初に1回言って直す所へ連れて行く（§9.902） ----
 const why='/x/config/local.json の書き方に誤りがあります（試験）。';
 let broken=true;
 await page.route('**/api/access-mode',async r=>{if(r.request().method()!=='GET'||!broken)return r.continue();
  const a=await r.fetch();await r.fulfill({response:a,json:{...await a.json(),configError:why}})});
 const win=()=>page.evaluate(()=>{const m=document.getElementById('appConfirmModal');return m&&!m.hidden?m.innerText:''});
 const start=async()=>{await page.reload({waitUntil:'domcontentloaded'});await W.booted(page);await idle()};
 await start();
 const said=await win();
 rec('読めないまま始まったら、窓で理由と起きることを言う',said.includes(why)&&/既定の置き場/.test(said)&&/別の場所/.test(said),said.slice(0,90));
 await page.click('#appConfirmOk');
 await W.until(page,()=>document.querySelector('#pcShareRows table')&&document.querySelector('#pcShareRows').getClientRects().length>0,null,{what:'共通設定の「置き場」の段が開く'});
 rec('決めるボタンで、共通設定の「置き場」の段が開く',!(await win()),'');
 /* マスタが壊れていると、どの画面も「0件」か英語の断りになるだけで、なぜかが分からない（§9.903） */
 const bad='このファイルが壊れています: /x/db/master.sqlite3（試験）';
 broken=false;
 const masterLost=async r=>{if(r.request().method()!=='GET')return r.fallback();
  const a=await r.fetch();await r.fulfill({response:a,json:{...await a.json(),masterError:bad}})};
 await page.route('**/api/access-mode',masterLost);
 await start();
 const told=await win();
 rec('マスタを読めないまま始まったら、窓で理由と連絡先を言う',told.includes(bad)&&/登録を読めていません/.test(told)&&/メンテナンス者/.test(told),told.slice(0,90));
 await page.click('#appConfirmOk');
 /* 権限を読めないと既定（編集できる）で始まる。見るだけの PC にそう言う（§9.905） */
 const lost='試験: 権限の表を読めません';
 await page.route('**/api/access-mode',async r=>{if(r.request().method()!=='GET')return r.fallback();
  const a=await r.fetch();await r.fulfill({response:a,json:{...await a.json(),permissionError:lost}})},{times:20});
 await page.unroute('**/api/access-mode',masterLost);await start();
 const perm=await win();
 rec('権限を読めないまま始まったら、既定の権限で動いていることと理由を言う',perm.includes(lost)&&/権限を確かめられません/.test(perm)&&/既定の権限/.test(perm),perm.slice(0,90));
 await page.click('#appConfirmOk');
 await page.unrouteAll({behavior:'wait'});await start();
 rec('読めているときは何も出さない',!(await win()),(await win()).slice(0,60));
 await page.click('#openMasterMaint');await W.until(page,()=>document.querySelectorAll('#masterMaintNav [data-master]').length>0,null,{what:'マスタの一覧が出る'});await idle();

 // ---- ⑥ 入口は1つ（§9.619 で「測定データの保存」の画面を消した。置き場は共通設定のこの段だけ） ----
 const nav=await page.evaluate(()=>[...document.querySelectorAll('#masterMaintNav [data-master]')].map(x=>x.dataset.master));
 rec('置き場を持つ画面は共通設定の1つ（測定データの保存は無い）',!nav.includes('measStorage'),String(nav.length)+'件');
 }finally{
  /* **後片付け**——検証で入れたパス設定を必ず戻す（§9.121）。 */
  try{if(savedShareDir!==null)await writeShareDir(savedShareDir)}catch(e){console.log('!! 置き場の設定を戻せませんでした: '+(e&&e.message||e))}
 }
}, {viewport:{width:1600,height:1000}});
