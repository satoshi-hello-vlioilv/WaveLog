/* tests/lib/wait.js: 「時間」ではなく「条件」で待つための共通の道具（§9.324 R5）
   ============================================================
   固定待ち（`page.waitForTimeout(N)`）は速い画面では無駄に待ち、遅い画面では
   足りない（§9.102・tests/README.md「待ち方」）。ここに置くのは、テストが
   何度も書いていた**同じ待ち**を名前で呼べるようにしたもの:

     booted(page)          起動の覆いが外れた（`app-booting`が消えた）
     openSchedule(page,EQ) 作業スケジュールを開き、その設備のタイムラインが描かれた
     settleFlags(page)     作業可否の「?」が消えた（test_wkfast と同じ判定）
     until(page,fn,arg)    画面の条件が真になった（＋短い落ち着き）
     poll(fn,pred)         サーバーの答えが条件を満たした（書き込みのあとの取り直し）
     settle(page)          短い落ち着き（レイアウトの確定。既定350ms）
     leaveFocus(page)      全幅の画面（マスタ管理）なら「戻る」で出る（§9.593）
     nav(page,sel)         左のメニューの行き先を押す（全幅の画面なら先に「戻る」）

   **上限を超えても投げずに先へ進む**——ここで投げると、その先の判定が
   1つも読めなくなる。時間切れは土台が最後に1つの判定（FAIL）にする
   （§9.828。その先の判定に任せていたら、4本が緑のまま時間切れになっていた）。
   **速くしたら同じものを見ていることを数で確かめる**（README「待ち方」）。
   ============================================================ */
'use strict';
const SETTLE=350;

/* どの待ちに何秒かかったかを出す口。**遅くなった網は測ってから直す**
   （§9.347）——固定待ちを条件待ちへ替えて逆に遅くなったとき、どの条件が
   上限まで待ったのかは、これが無いと当てずっぽうになる。
     WAVELOG_WAIT_TRACE=1 node tests/test_x.js 2>&1 | grep '^\[wait\]'  */
const TRACE=!!process.env.WAVELOG_WAIT_TRACE;
function traced(name,fn){
 if(!TRACE)return fn;
 return async function(...a){const t0=Date.now();try{return await fn.apply(this,a)}
  finally{const ms=Date.now()-t0;if(ms>=300)console.log(`[wait] ${name} ${ms}ms`)}};
}

const settle=(page,ms=SETTLE)=>page.waitForTimeout(ms);
/* 時間切れになった待ち。土台（harness.js の`run()`）が最後に1つの判定にする（§9.828）。 */
const timeouts=[];

/* 画面の条件が真になるまで待ち、そのあと短く落ち着かせる。 */
/* 条件待ち。**timeout しても止めないが、黙ってもいない**（§9.360）。
   握りつぶすと「古い値のまま比べて不一致」という**別の顔**で落ち、
   何を待っていたのかが記録に残らない（実測: `test_opunit`が「単位が
   動かない」に化け、原因に辿り着くのに通しを2回まわした）。
   `WAIT-TIMEOUT:` の1行を出す——ランナーが落ちた本の出力に添えるので、
   失敗の理由が**その場で読める**。
   第4引数はミリ秒か `{ms, what}`。`what` は「何を待っていたか」の一言。 */
async function until(page,fn,arg=null,opt=15000){
 const ms=typeof opt==='number'?opt:(opt&&opt.ms)||15000;
 const what=(opt&&opt.what)||'';
 let ok=true;
 await page.waitForFunction(fn,arg,{timeout:ms}).catch(()=>{ok=false});
 if(!ok){const why=(what||'条件待ち')+' が '+ms+'ms で成立しませんでした';timeouts.push(why);console.log('WAIT-TIMEOUT: '+why)}
 await settle(page);
 return ok;
}

/* 起動の覆い（§9.86）が外れるまで。`#openSchedule`が在るだけでは
   まだ組み上がっていない（`base.js`の4段階が終わるまで`app-booting`が付く）。 */
async function booted(page,ms=20000){
 await page.waitForSelector('#openSchedule',{timeout:ms});
 await until(page,()=>!document.documentElement.classList.contains('app-booting'),null,ms);
}

/* 作業可否の裏取り（§9.51）が落ち着くまで。「?」が1つも無い状態を待つ。
   取り直しが要らなければ即座に真になるので、速い画面では待たない。 */
const settleFlags=(page,ms=30000)=>page.waitForFunction(
  ()=>{const ns=[...document.querySelectorAll('.sc-row-line .sc-row-workable')];
       return ns.length===0||!ns.some(n=>n.classList.contains('is-unknown'))},
  null,{timeout:ms}).catch(()=>{});

/* 作業スケジュールを開いて、その設備のタイムラインが描かれるまで。
   以前は「1200ms → 押す → 2200ms → 設備を押す → 行を待つ → 1500ms」と
   4.9秒の固定待ちを各テストが書き写していた。待っているのは
   ①設備の行（`[data-equipment]`）が描かれた ②その設備の行（`.sc-row-line`）が
   描かれ、タイムラインがその設備を名乗っている ③作業可否が落ち着いた、の3つ。
   `rows:false`は、予定が1本も無い設備を開くときに使う。 */
/* 全幅の画面（`body.view-focus`＝マスタ管理）は左のメニューを伏せている（§9.593）。人と同じく、ヘッダーの
   「戻る」で出てから左のメニューを押す。伏せていなければ何もしない。 */
async function leaveFocus(page,ms=15000){
 if(!await page.evaluate(()=>document.body.classList.contains('view-focus')))return;
 await page.click('#viewBack');
 await until(page,()=>!document.body.classList.contains('view-focus'),null,{ms,what:'「戻る」で全幅の画面を出る'});
}
async function nav(page,sel){await leaveFocus(page);await page.click(sel)}
async function openSchedule(page,EQ,{rows=true,ms=25000}={}){
 await nav(page,'#openSchedule');
 await until(page,e=>!!document.querySelector(`[data-equipment="${e}"]`),EQ,ms);
 await page.evaluate(e=>{const r=document.querySelector(`[data-equipment="${e}"]`);r&&r.click()},EQ);
 if(rows)await page.waitForSelector('.sc-row-line',{timeout:ms});
 await until(page,e=>(document.querySelector('#scTimeline')||{dataset:{}}).dataset.equipment===e,EQ,ms);
 await settleFlags(page);
}

/* サーバーの答えが条件を満たすまで取り直す（書き込みのあと）。
   以前は「3500ms待ってからGET」で、遅い共有では足りず速い端末では無駄だった。
   最後に取った値を返す（満たさなくても返す＝その先の判定でFAILになる）。 */
async function poll(fn,pred,ms=15000,step=250){
 const t0=Date.now();let v;
 while(Date.now()-t0<ms){
  v=await fn();
  if(pred(v))return v;
  await new Promise(r=>setTimeout(r,step));
 }
 return v;
}

/* 操業データ項目の設定窓の「保存」を押して、閉じて「保存しました」が出るまで。
   保存は`closeOpModal()`→`opSay('保存しました')`の順（master-opdata.js）。
   **押す前に前の文言を消す**——前回の「保存しました」が残っていると、
   押した瞬間に条件が真になって何も待たない。 */
/* 保存の結果は頭の知らせ（`#masterMaintSay`・§9.602。前は帯の中の`#opLayoutState`）。 */
async function opSave(page,ms=15000){
 await page.evaluate(()=>{const e=document.getElementById('masterMaintSay');if(e)e.textContent=''});
 await page.click('#opdSave');
 await until(page,()=>{const m=document.getElementById('opItemModal');
   const t=(document.getElementById('masterMaintSay')||{}).textContent||'';
   return (!m||m.hidden)&&/保存しました|できませんでした/.test(t)},null,ms);
}

/* 1行入力の窓（§9.342）に答える。素の`prompt()`をやめたので
   `page.on('dialog')`では答えられない——**あの配線が残っているテストは、
   窓が開いたまま待ち続けて時間切れになる**（実際に`test_colpreset`が
   そうなった）。

   窓は`confirmModal`の器を使い回すので、**閉じきるまで待ってから**次へ
   進む（前の窓が消える前に次を開けると、入力欄が入れ替わって打った字が
   どこへ行ったか分からなくなる）。 */
async function answerPrompt(page,text,timeout=8000){
 await page.waitForSelector('#appPromptInput',{timeout});
 await page.fill('#appPromptInput',String(text));
 await page.click('#appConfirmOk');
 /* **`state:'hidden'`で待つこと。** 既定は`'visible'`なので
    `'#appConfirmModal[hidden]'`は永久に一致しない（伏せた要素は
    「見えない」ので、条件を満たした瞬間に待てなくなる）。 */
 await page.waitForSelector('#appConfirmModal',{state:'hidden',timeout});
}

/* 確認の窓（§9.342）に答える。`page.on('dialog',d=>d.accept())`は素の
   `confirm()`のための配線で、**もう何も受け取らない**——削除や解除を
   押したテストは、窓が開いたまま次の待ちで時間切れになる。 */
async function answerConfirm(page,ok=true,timeout=8000){
 await page.waitForSelector('#appConfirmModal',{state:'visible',timeout});
 await page.click(ok?'#appConfirmOk':'#appConfirmCancel');
 await page.waitForSelector('#appConfirmModal',{state:'hidden',timeout});
}

/* ---------- §9.102 の「実測済みの形」を名前で呼べるようにした3つ（3-15 ②） ----------
   test_fit.js が 70秒→35秒 にしたときの道具そのもの。あちらに閉じていたので
   他の網は同じ待ちを固定の秒数で書き写していた。 */

/* レイアウトの確定。寸法を動かす transition は無い（§9.102）ので、
   描画が1巡（rAF×2）すれば計測してよい。 */
const paint=page=>page.evaluate(()=>new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r))));

/* 「その画面ぶんの取得が終わったか」。**page を作った直後に呼ぶ**（配線は
   最初の航行より前に張らないと、最初の取得を数え損ねる）。返る`idle()`は
   取得が0のまま quiet ミリ秒静かなら次へ進む。「0件になった瞬間」では
   早すぎる——一覧は描き終えたあと requestIdleCallback で追加の問い合わせを
   出す（§9.94）。ハートビートは画面と無関係なので数から外す。
   cap を超えたら黙って先へ進む（その先の判定で FAIL として出る）。 */
/* **本体を読まれない応答は終わらない**（実測・§9.451）。ページの JS が
   `fetch()` の本体を読まないと、Playwright には`requestfinished`が**一度も
   来ない**（頭は届いて`response`は来る）。網の`page.evaluate(()=>fetch(…))`で
   よく起きる形で、それが1本あるだけで以降の`idle()`が**毎回上限（6秒）まで**
   待っていた——条件待ちが黙って固定待ちに化ける（`test_cols`で13→31秒）。
   応答が届いてから UNREAD_MS 経っても終わらない要求は「読まれない」と見て
   数えから外す。この環境の応答は数ms で読み終わるので、1秒は十分に長い。
   **フォントは数えない**（実測・§9.451）。読み込み直しで打ち切られた woff2 の
   代わりに Chrome が ttf を取りに行き、その直後に文書が入れ替わると、ttf には
   `response`も`requestfailed`も**二度と来ない**（`test_collayout`で4回に1回、
   以降の`idle()`が毎回上限まで待ち17→137秒）。文書の切り替えで外す形も試したが、
   ttf の要求が切り替えの合図より**後に**届く回があり外し損ねた（順番に頼れない）。
   `idle()`が待つのは画面ぶんのデータと資材で、アイコンの字形は網が読む値を決めない。 */
const UNREAD_MS=1000;
/* 予定の「変わるまで待つ」（§9.841）は、答えが来ないのがふつうなので数えない。 */
function track(page,{ignore=/\/api\/(heartbeat|schedule\/news)/}={}){
 /* 取得中のものを**要求ごとに**持つ（数だけだと、終わりの合図が来ない
    要求が1つ混ざったときに何が塞いでいるのか分からない）。 */
 const live=new Map();   // 要求 → {t:出た時刻, res:応答が届いた時刻（未着は0）}
 /* タブの絵も数えない（§9.825）: 開いてすぐ読み込み直すと取得が打ち切られ、フォントと同じく終わりの合図が来ない */
 const counted=r=>!ignore.test(r.url())&&r.resourceType()!=='font'&&!/\/favicon\.svg/.test(r.url());
 page.on('request',r=>{if(counted(r))live.set(r,{t:Date.now(),res:0})});
 page.on('response',x=>{const e=live.get(x.request());if(e)e.res=Date.now()});
 page.on('requestfinished',r=>{live.delete(r)});
 page.on('requestfailed',r=>{live.delete(r)});
 /* **画面が替わったら、前の画面の要求は数えない**（§9.842）。読み込み直しの直前に出た要求は打ち切られ、終わりの合図が
    二度と来ない（実測: 直前61msの予定の問い合わせ。以降の`idle()`が毎回上限の20秒まで待ち、6秒で消える知らせを見逃した）。
    目印は新しい文書の要求の時刻——それより後に出た物は新しい画面の物なので残す。 */
 let docAt=0;
 page.on('request',r=>{if(r.isNavigationRequest()&&r.frame()===page.mainFrame())docAt=Date.now()});
 page.on('framenavigated',f=>{if(f===page.mainFrame())for(const [r,e] of live)if(e.t<docAt)live.delete(r)});
 const unread=()=>{const now=Date.now();
  for(const [r,e] of live)if(e.res&&now-e.res>=UNREAD_MS){
   live.delete(r);
   if(TRACE)console.log(`[wait] 本体を読まれない応答を数えから外した: ${r.method()} ${r.url().replace(/^https?:\/\/[^/]+/,'')}`);
  }};
 const idle=async(quiet=400,cap=6000)=>{
  const t0=Date.now();let calm=Date.now();
  while(Date.now()-t0<cap){
   unread();
   if(live.size>0)calm=Date.now();
   else if(Date.now()-calm>=quiet)break;
   await new Promise(r=>setTimeout(r,50));
  }
  if(TRACE&&live.size)console.log('[wait] idle が上限に当たった。取得中のまま: '
    +[...live].map(([r,e])=>`${r.method()} ${r.url().replace(/^https?:\/\/[^/]+/,'')} (${Date.now()-e.t}ms)`).join(' | '));
  /* フォントは要求でなく**いまの文書の`document.fonts.ready`**で待つ（字の幅を測る網が
     字形の差し替え前に測らない）。前の文書の要求には引きずられない。上限は3秒。
     読み込み直しの最中は文脈が消えて投げるので、そのときは待たずに進む（理由を出す）。 */
  await page.evaluate(()=>Promise.race([document.fonts.ready,new Promise(r=>setTimeout(r,3000))]).then(()=>true))
   .catch(e=>{if(TRACE)console.log('[wait] fonts.ready を待てなかった: '+String(e&&e.message||e).slice(0,80))});
  await paint(page);
 };
 return {idle,pending:()=>live.size};
}

/* 「文字が変わる」。押す**前に**いまの字を控え、それと違う字になるまで待つ。
   前回の合図が残っていると押した瞬間に真になるので、控えてから押すこと
   （opSave と同じ理由）。 */
async function changed(page,sel,before,ms=15000){
 await page.waitForFunction(a=>{const e=document.querySelector(a.sel);
   return !!e&&(e.textContent||'').trim()!==a.before},{sel,before:String(before||'').trim()},{timeout:ms}).catch(()=>{});
 await settle(page);
}
const textOf=(page,sel)=>page.evaluate(s=>((document.querySelector(s)||{}).textContent||'').trim(),sel);

/* 一覧の「表の見せ方」の浮きパネルを開く（§9.468・§9.505）。行間・並び・表示件数は
   この中に畳んである（表示列は帯に直に出した）。開いていれば何もしない。**押すのは本物のボタン**（人と同じ道）。 */
/* データ一覧（測定データ）の行の帳票を開く（§9.558・利用者の選んだ案C）。操作は行の中ではなく**選んだ1件の帯**
   （`#recordActionBar`）が出すので、行を押して選んでから帯の「帳票」を押す（人と同じ道）。
   どの行かは字で選べる（`has`＝含む字・`not`＝含まない字。省けば1行目）。→ 選べたか。 */
async function openRecordReport(page,{has='',not=''}={}){
 await until(page,()=>document.querySelectorAll('.record-list-row').length>0,null,{ms:25000,what:'記録の一覧に行が出る'});
 const hit=await page.evaluate(([has,not])=>{
  const r=[...document.querySelectorAll('.record-list-row')]
    .find(x=>(!has||(x.textContent||'').includes(has))&&(!not||!(x.textContent||'').includes(not)));
  if(!r)return false;r.click();return true;
 },[has,not]);
 if(!hit)return false;
 await until(page,()=>!!document.querySelector('#recordActionBar .report'),null,{ms:5000,what:'帯に「帳票」が出る'});
 await page.click('#recordActionBar .report');
 return true;
}
/* 帳票の紙が**その設備の設定で描き終わる**まで待つ（§9.814）。紙は先に既定の並びで描き、配置と帳票ブロックが届いてから
   描き直すので、「紙が在る」だけを待つと設定前の紙を読むことがある。描き直して測り終えるまで紙が`aria-busy`を名乗る。 */
async function paper(page,ms=25000){
 await page.waitForSelector('#reportContent:not([aria-busy]) .rp-blocks',{timeout:ms});
 await settle(page);
}
async function listView(page){
 const isOpen=()=>page.evaluate(()=>{const p=document.getElementById('listViewPanel');return !!p&&!p.hidden});
 if(await isOpen())return;
 /* 狭い器では「道具・見せ方 ▾」に畳んである（§9.612・§9.617）。人と同じく、畳んだ入口から開く。 */
 const folded=await page.evaluate(()=>{const b=document.getElementById('listViewBtn');return !!b&&!b.getClientRects().length});
 if(folded){
  await page.click('#listFold-all');
  await until(page,()=>!!document.querySelector('#listFoldMenu:not([hidden]) [data-fold-to="listViewBtn"]'),null,{ms:5000,what:'「道具・見せ方」の面が開く'});
  await page.click('#listFoldMenu [data-fold-to="listViewBtn"]');
 }else await page.click('#listViewBtn');
 await until(page,()=>{const p=document.getElementById('listViewPanel');return !!p&&!p.hidden},
   null,{ms:5000,what:'「表の見せ方」のパネルが開く'});
}

/* マスタの一覧の道具（Excel・見本・まとめて削除・親のマスタへ）は頭の「⋯」が開け閉めする（§9.598）。人と同じ道で開く。
   道具を持たないマスタ（⋯が無い）では何もしない。 */
async function mmTools(page){
 await until(page,()=>!!document.querySelector('#masterMaintTools')||!!document.querySelector('#masterMaintAdd,#masterMaintForm:not([hidden])'),
   null,{ms:15000,what:'マスタの頭が組み上がる'});
 const shut=await page.evaluate(()=>{const f=document.getElementById('masterMaintForm'),b=document.getElementById('masterMaintTools');return !!b&&!!f&&f.hidden});
 if(!shut)return;
 await page.click('#masterMaintTools');
 await until(page,()=>!document.getElementById('masterMaintForm').hidden,null,{ms:5000,what:'一覧の道具が開く'});
}

/* 刃組の盤（§9.603）: 対象の札の行で設備を選ぶ（人と同じ道・前は頭の選ぶ欄）。もう選ばれていれば押さない。
   `ready`＝描き終えた合図の選択子（盤ごと）。 */
async function bkEquip(page,eq,ready,ms=10000){
 const sel=`#masterMaintList .mm-scopebar [data-mm-scope="${eq}"]`;
 await until(page,s=>!!document.querySelector(s),sel,{ms,what:'設備の札 '+eq});
 if(!await page.evaluate(s=>document.querySelector(s).classList.contains('is-on'),sel))await page.click(sel);
 await until(page,([s,r])=>!!document.querySelector(s+'.is-on')&&(!r||!!document.querySelector(r)),[sel,ready||''],{ms,what:eq+' の盤'});
}
/* 刃組の盤の足元の「保存」（§9.603）。押す前に頭の知らせを空にし、知らせ（保存しました／できませんでした）と
   足元の「変更なし」を待つ——押した物そのものの結果で待つ（`testing.md`）。 */
async function bkSave(page,ms=15000){
 await page.evaluate(()=>{const e=document.getElementById('masterMaintSay');if(e)e.textContent=''});
 await page.click('#masterMaintList .bk-foot [data-bk-save]');
 await until(page,()=>{const t=(document.getElementById('masterMaintSay')||{}).textContent||'';
   const f=document.querySelector('#masterMaintList .bk-foot .pc-dirty');
   return /できませんでした/.test(t)||(/保存しました|登録しました/.test(t)&&!!f&&/^(変更なし|まだ入力)/.test(f.textContent))},null,{ms,what:'足元の保存'});
}

/* 計測の口は公開するものにだけ被せる（中で呼び合うぶんは二重に数えない）。 */
const X={SETTLE,settle,paint,textOf,timeouts,
 leaveFocus:traced('leaveFocus',leaveFocus),nav:traced('nav',nav),
 until:traced('until',until),booted:traced('booted',booted),settleFlags:traced('settleFlags',settleFlags),
 openSchedule:traced('openSchedule',openSchedule),poll:traced('poll',poll),opSave:traced('opSave',opSave),
 answerPrompt:traced('answerPrompt',answerPrompt),answerConfirm:traced('answerConfirm',answerConfirm),
 changed:traced('changed',changed),listView:traced('listView',listView),openRecordReport:traced('openRecordReport',openRecordReport),paper:traced('paper',paper),
 mmTools:traced('mmTools',mmTools),bkEquip:traced('bkEquip',bkEquip),bkSave:traced('bkSave',bkSave),
 track:(page,o)=>{const t=track(page,o);return {idle:traced('idle',t.idle),pending:t.pending}}};
module.exports=X;
