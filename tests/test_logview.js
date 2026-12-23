/* test_logview.js: ログ・診断の画面（§9.99）

   ============================================================
   ここで固定すること
   ------------------------------------------------------------
    0. **段は3つ**（報告する／ログを見る／点検と整理・§9.510）。開くと必ず
       「報告する」——報告は**1手で全部の材料**（メモ・画面の失敗・起動の状況・
       エラーのまとめ）が入り、写るのは**見えているプレビューそのもの**。
       主要な一手は1つ・既定の段に消す操作は出さない。
    1. 左メニューから開ける（画面が生えている）
    2. **起動セッションでまとまる**（最新の起動が上・最初から開いている）
    3. **1行ではなく1件**で並ぶ。トレースバックは畳まれ、「＋N行」で開く
    4. 選ぶ・選択解除が効き、件数が出る
    5. 絞り込みを変えるとサーバーへ取り直しに行く（画面側で二重に判定しない）
    6. 画面を出ると自動更新が止まる（別の画面で裏読みを続けない）
    7. 問題のまとめを押すとその件で絞る。消す操作はeditモード以外で押せず理由を字で言う

   2〜4は**中身が決まっていないと確かめられない**ので、そこだけ
   `/api/logs` の応答を差し替える。1・5・6は本物のサーバーで確かめる。
   **消す操作は押すが、応答を差し替えて本物のログには届かせない**（この端末の
   記録を消さないため）。見たいのは「ボタンが本当にAPIへ繋がっているか」で、
   消えた結果は tests/test_logs.rs が一時フォルダで確かめている。
   ============================================================ */
'use strict';
const {run,HOME}=require('./lib/harness.js');
const fs=require('fs'),path=require('path');
const B='http://127.0.0.1:5029';

const REC=(ts,level,text,extra,src,boot)=>({ts,ms:'000',level,levelRaw:level.toUpperCase(),
 logger:src,text,source:src,file:src==='launcher'?'launcher.log':'app.log',
 lines:[ts+',000 '+level.toUpperCase()+' ['+src+'] '+text].concat(extra||[]),
 extra:extra||[],boot:!!boot});

const FIXTURE={ok:true,total:6,matched:6,shown:6,clipped:false,
 counts:{error:1,warning:1,info:4,debug:0},windowBytes:2097152,
 sizes:{'app.log':1234,'launcher.log':567},dir:'/tmp/logs',targets:['app.log','launcher.log'],
 files:[{name:'app.log',stream:'app',streamLabel:'アプリ本体',current:true,generation:0,size:1234,mtime:'2026-08-12 10:00:00'},
        {name:'launcher.log',stream:'launcher',streamLabel:'起動入口',current:true,generation:0,size:567,mtime:'2026-08-12 10:00:00'}],
 records:[
  REC('2026-08-12 09:00:00','info','--- 起動 ---',null,'launcher',true),
  REC('2026-08-12 09:00:01','info','プロセスID  : 100',null,'launcher'),
  REC('2026-08-12 09:00:02','info','一覧を開いた db=SIKALOTNOW',null,'app'),
  REC('2026-08-12 10:00:00','info','--- 起動 ---',null,'launcher',true),
  REC('2026-08-12 10:00:01','error','予期しないエラー',
      ['Traceback (most recent call last):','  File "app.py", line 1','ValueError: 壊れた値'],'app'),
  REC('2026-08-12 10:00:02','warning','共有が遅い elapsed=9s',null,'app'),
 ]};

run('test_logview: ログ・診断の画面（§9.99）', async ({page,rec,B,W,idle,paint,errs,browser})=>{
 /* まとめる材料（まっさらな端末のログには、エラーも警告も無い・§9.825） */
 const now=new Date(),at=new Date(now-now.getTimezoneOffset()*60000).toISOString().slice(0,19).replace('T',' ');
 fs.appendFileSync(path.join(HOME,'local/WaveLog/logs/app.log'),`${at},000 WARNING [app] 共有が遅い elapsed=9s\n${at},000 WARNING [app] 共有が遅い elapsed=12s\n`);

 await page.goto(B+'/',{waitUntil:'domcontentloaded'});
 await page.waitForSelector('#openLogView',{timeout:20000});

 /* 報告に入るべき材料を1つ置く（画面の失敗）。後片付けは最後の finally。 */
 await page.evaluate(()=>{const e=new Error('網の失敗');e.status=500;WL.feedback.note('網: 保存',e,{設備:'網'})});

 // ---- 0. 開くと「報告する」の段 ----
 await page.click('#openLogView');
 await page.waitForSelector('#logPanel:not([hidden])',{timeout:15000});
 await page.waitForFunction(()=>/WaveLog 起動の状況/.test(document.getElementById('lgPreview')?.value||''),
                            null,{timeout:15000});
 const first=await page.evaluate(()=>{
  const vis=e=>!!e&&e.getClientRects().length>0;
  const teal=(()=>{const d=document.createElement('i');d.style.color='var(--teal)';document.body.append(d);
   const c=getComputedStyle(d).color;d.remove();return c})();
  const btns=[...document.querySelectorAll('#logPanel button,#lgHead button')].filter(vis);
  return {
   mode:document.body.classList.contains('lg-mode'),
   head:document.getElementById('fileName')?.textContent||'',
   toolbarInHeader:!!document.querySelector('#headerViewBar #lgHead'),
   steps:[...document.querySelectorAll('#lgHead .lg-step')].map(b=>b.textContent.trim()),
   active:(document.querySelector('#lgHead .lg-step.active')||{}).dataset?.step||'',
   pages:[...document.querySelectorAll('#logPanel .lg-page')].map(p=>p.dataset.page+':'+(p.hidden?'隠':'見')),
   primary:btns.filter(b=>getComputedStyle(b).backgroundColor===teal&&!b.matches('[role=tab]')).map(b=>b.textContent.trim()),
   danger:btns.filter(b=>/danger/.test(b.className)).length,
   facts:[...document.querySelectorAll('#lgFacts dt')].map(x=>x.textContent.trim()),
  };
 });
 rec('左メニューからログ・診断を開ける',first.mode&&/ログ/.test(first.head),first.head);
 rec('この画面の操作列がヘッダーへ載る',first.toolbarInHeader);
 rec('段は3つ（報告する／ログを見る／点検と整理）',
     JSON.stringify(first.steps)==='["報告する","ログを見る","点検と整理"]',JSON.stringify(first.steps));
 rec('開くと「報告する」の段（見えるのはその段だけ）',
     first.active==='report'&&first.pages.join()==='report:見,logs:隠,check:隠',first.pages.join());
 rec('主要な一手は1つだけ（報告をコピー）',
     first.primary.length===1&&/報告をコピー/.test(first.primary[0]),JSON.stringify(first.primary));
 rec('既定の段に消す操作を出さない',first.danger===0,first.danger+'個');
 rec('報告に入るものを名前で並べる（端末・失敗・ログの問題・起動・置き場）',
     ['この端末','画面の失敗','ログの問題','直近の起動','置き場'].every(x=>first.facts.includes(x)),first.facts.join('/'));

 /* **1手で全部**。書いたメモ・画面の失敗（機械で読む1行つき）・起動の状況・
    エラーのまとめ・直近の起動のログが1つの文章に入り、**写るのは見えている
    プレビューそのもの**。 */
 await page.fill('#lgMemo','網のメモ: 保存で固まった');
 const copied=await page.evaluate(async()=>{
  const box={got:''};
  Object.defineProperty(navigator,'clipboard',{configurable:true,value:{writeText:t=>{box.got=t;return Promise.resolve()}}});
  document.getElementById('lgReportCopy').click();
  /* 写したことを字で言い終えるまで待つ（写した直後はまだ字が無い） */
  const done=()=>document.getElementById('lgReportDone').textContent;
  for(let i=0;i<60&&!(box.got&&done());i++)await new Promise(r=>setTimeout(r,50));
  return {got:box.got,shown:document.getElementById('lgPreview').value,done:done()};
 });
 const has=t=>copied.got.includes(t);
 rec('報告に書いたメモが入る',has('網のメモ: 保存で固まった'));
 rec('報告に画面の失敗が入る（機械で読む1行まで）',has('網: 保存')&&/\nWLFB1 \{/.test(copied.got));
 rec('報告に起動の状況・置き場・直近の起動のログが入る',
     has('WaveLog 起動の状況')&&has('置き場（いま見に行っている先）')&&has('直近の起動のログ'));
 rec('報告にエラー・警告のまとめが入る（起動をまたいで）',has('エラー・警告のまとめ'));
 rec('写るのは見えているプレビューそのもの',!!copied.got&&copied.got===copied.shown,
     copied.got.length+'字 / '+copied.shown.length+'字');
 rec('コピーしたことを字で言う（次にすることまで）',/コピーしました.*貼って/.test(copied.done),copied.done);

 // ---- 1. ログを見る ----
 await page.click('#lgHead .lg-step[data-step="logs"]');
 await page.waitForFunction(()=>!/読み込んでいます/.test(document.getElementById('lgSummary')?.textContent||''),
                            null,{timeout:15000});
 await page.waitForFunction(()=>document.querySelectorAll('#lgProblems .lg-problem, #lgProblems .lg-empty').length>0,
                            null,{timeout:15000});
 const live=await page.evaluate(()=>({
  summary:document.getElementById('lgSummary')?.textContent||'',
  groups:document.querySelectorAll('#lgTree .lg-group').length,
  lines:document.querySelectorAll('#lgTree .lg-line').length,
  report:document.querySelector('#logPanel .lg-page[data-page="report"]').hidden,
 }));
 rec('段を切り替えると前の段は隠れる',live.report===true);
 rec('本物のログが読める（1件以上）',live.lines>0,live.summary.slice(0,60));
 rec('起動セッションでまとまっている',live.groups>0,'グループ '+live.groups);

 // ---- 5. 絞り込みはサーバーへ取り直しに行く ----
 let asked=[];
 const LOGS_API=/\/api\/logs\?/;   // ?はPlaywrightのglobでは素の文字なので正規表現で書く
 await page.route(LOGS_API,route=>{asked.push(route.request().url());route.continue()});
 await page.click('#lgLevel button[data-v="problem"]');
 await idle();
 rec('重要度を変えるとサーバーへ取り直す',asked.some(u=>/level=problem/.test(u)),String(asked.length)+'回');
 const lvOn=await page.evaluate(()=>[...document.querySelectorAll('#lgLevel button.is-on')].map(b=>b.dataset.v));
 rec('重要度は1つだけ選ばれている（選んだ札が濃い）',JSON.stringify(lvOn)==='["problem"]',JSON.stringify(lvOn));
 /* 問題のまとめを押すとその件で絞る（語はサーバーが決める・数字の手前まで）。 */
 asked=[];
 await page.click('#lgProblems .lg-problem');
 await W.poll(async()=>asked.slice(),a=>a.some(u=>/q=[^&]/.test(u)),5000,50);
 const q=await page.evaluate(()=>({q:document.getElementById('lgQuery').value,
   on:document.querySelectorAll('#lgProblems .lg-problem.is-on').length,
   want:WL.logView.state.problems.items[0].query}));
 rec('問題のまとめを押すと、その件の語で一覧を絞る',!!q.q&&q.q===q.want&&q.on===1,JSON.stringify(q));
 await page.fill('#lgQuery','');await idle();
 await page.fill('#lgQuery','起動');
 await W.poll(async()=>asked.slice(),a=>a.some(u=>/q=/.test(u)&&!/q=&/.test(u)),5000,50);await idle();  // 打ち終わりの1回が出るまで。そのあと余計に投げないかは静まるまで見る
 rec('検索は打ち終わってから1回だけ投げる（1文字ごとに投げない）',
     asked.filter(u=>/q=/.test(u)&&!/q=&/.test(u)).length<=2,
     asked.filter(u=>/q=/.test(u)&&!/q=&/.test(u)).length+'回');
 await page.unroute(LOGS_API);

 // ---- 2〜4. 中身を決めて、まとめ方と1件の扱いを確かめる ----
 await page.route(LOGS_API,route=>route.fulfill({status:200,contentType:'application/json',
   body:JSON.stringify(FIXTURE)}));
 await page.fill('#lgQuery','');
 await page.click('#lgLevel button[data-v="all"]');
 await idle();
 await page.evaluate(()=>WL.logView.load());
 await page.waitForFunction(()=>document.querySelectorAll('#lgTree .lg-group').length===2,null,{timeout:10000});

 const tree=await page.evaluate(()=>{
  const g=[...document.querySelectorAll('#lgTree .lg-group')];
  return {
   titles:g.map(x=>x.querySelector('b')?.textContent||''),
   times:g.map(x=>x.querySelector('.lg-group-time')?.textContent||''),
   open:g.map(x=>x.open),
   counts:g.map(x=>x.querySelectorAll('.lg-line').length),
   more:document.querySelectorAll('#lgTree .lg-more').length,
   extraHidden:[...document.querySelectorAll('#lgTree .lg-extra')].every(x=>x.hidden),
   errorRows:document.querySelectorAll('#lgTree .lg-line.is-error').length,
   warnRows:document.querySelectorAll('#lgTree .lg-line.is-warning').length,
  };
 });
 rec('起動セッションが2つに分かれる',tree.titles.length===2,JSON.stringify(tree.titles));
 rec('最新の起動が上に来る',tree.times[0]>tree.times[1],JSON.stringify(tree.times));
 rec('最新の起動だけ最初から開いている',tree.open[0]===true&&tree.open[1]===false,JSON.stringify(tree.open));
 rec('件はそれぞれの起動へ分かれる',JSON.stringify(tree.counts)==='[3,3]',JSON.stringify(tree.counts));
 rec('トレースバックは1件へ畳まれる（行が散らばらない）',tree.more===1,'＋N行ボタン '+tree.more);
 rec('畳んだ続きは既定で閉じている',tree.extraHidden);
 rec('レベルが行の見た目に出る',tree.errorRows===1&&tree.warnRows===1,
     'error='+tree.errorRows+' warning='+tree.warnRows);

 await page.click('#lgTree .lg-more');
 const opened=await page.evaluate(()=>{
  const pre=document.querySelector('#lgTree .lg-extra');
  return {hidden:pre.hidden,text:pre.textContent,label:document.querySelector('#lgTree .lg-more').textContent};
 });
 rec('「＋N行」で続きが開く',!opened.hidden&&/ValueError/.test(opened.text),opened.text.slice(0,30));
 rec('開いたら閉じる合図に変わる',/^−/.test(opened.label),opened.label);

 await page.click('#lgPickAll');
 const picked=await page.evaluate(()=>({
  checked:[...document.querySelectorAll('#lgTree .lg-pick')].filter(x=>x.checked).length,
  summary:document.getElementById('lgPickState').textContent,
  del:document.getElementById('lgDelPicked').textContent,
 }));
 rec('表示中をすべて選べる',picked.checked===6,'選択 '+picked.checked);
 rec('選んだ件数が出る',/選んだ 6件/.test(picked.summary),picked.summary);
 rec('整理の段の「消す」も選んだ件数を言う（段をまたいで思い出させない）',/選んだ 6件を消す/.test(picked.del),picked.del);
 await page.click('#lgPickNone');
 const cleared=await page.evaluate(()=>[...document.querySelectorAll('#lgTree .lg-pick')].filter(x=>x.checked).length);
 rec('選択を解除できる',cleared===0,'選択 '+cleared);

 // 起動ごとの選択（この起動だけをコピー・削除するための入口）
 await page.click('#lgTree .lg-group-acts button[data-act="pick"]');
 const groupPick=await page.evaluate(()=>({
  checked:[...document.querySelectorAll('#lgTree .lg-pick')].filter(x=>x.checked).length,
  marked:document.querySelectorAll('#lgTree .lg-group.is-picked').length,
 }));
 rec('起動のまとまりごと選べる',groupPick.checked===3&&groupPick.marked===1,JSON.stringify(groupPick));

 /* ---- 消す操作が本当にサーバーへ届く ----
    **押しても本物のログは消さない**: 応答を差し替えて、届いた宛先だけを見る。
    画面にボタンがあるのにAPIへ繋がっていない（またはAPIがあるのにボタンが
    無い）状態は、押すまで気づけないので機械で見る。 */
 const sent=[];
 await page.route(/\/api\/logs\/(clear|rotate|delete-old|delete-lines)$/,async route=>{
  sent.push({url:route.request().url().replace(/^.*\/api/,'/api'),body:route.request().postData()});
  await route.fulfill({status:200,contentType:'application/json',body:'{"ok":true,"removed":0}'});
 });
 /* 確認は素の`confirm()`ではなくなった（§9.342）ので、`window.confirm`を
    差し替えても素通りしない。**開いた窓のOKを押す。** */
 const {answerConfirm}=require('./lib/wait.js');
 /* 点検の段を開くまで接続の診断を走らせない（共有へ触らない）。 */
 const diagBefore=await page.evaluate(()=>({
  body:document.getElementById('lgDiagBody').innerHTML.trim().length,
 }));
 rec('点検の段を開くまで接続の診断は走らない（開くまで共有へ触らない）',diagBefore.body===0,JSON.stringify(diagBefore));
 await page.click('#lgHead .lg-step[data-step="check"]');
 await page.waitForFunction(()=>document.querySelectorAll('#lgFiles tbody tr').length>0,null,{timeout:10000});
 await page.click('#lgClear');
 await answerConfirm(page);
 await idle();
 const clearReq=sent.find(x=>/clear$/.test(x.url));
 rec('「すべて」消去がサーバーへ届く（押せるのに繋がっていない、が無い）',
     !!clearReq&&/app\.log|launcher\.log/.test(clearReq.body||''),JSON.stringify(clearReq||null));
 await page.click('#lgRotate');
 await answerConfirm(page);
 await idle();
 rec('「ここで区切る」もサーバーへ届く',sent.some(x=>/rotate$/.test(x.url)),
     sent.map(x=>x.url).join(' '));
 await page.unroute(/\/api\/logs\/(clear|rotate|delete-old|delete-lines)$/);

 /* ---- 消す操作はeditモードだけ（押せないときは理由を字で・§CLAUDE 画面基準 4） ---- */
 const viewMode=await page.evaluate(()=>{
  const keep=window.accessMode.mode;window.accessMode.mode='view';
  WL.logView.showStep('check');
  const r={disabled:['lgRotate','lgDelOld','lgClear','lgDelPicked'].map(id=>document.getElementById(id).disabled),
           note:document.getElementById('lgMaintNote').hidden?'':document.getElementById('lgMaintNote').textContent};
  window.accessMode.mode=keep;WL.logView.showStep('check');
  r.back=document.getElementById('lgClear').disabled;
  return r;
 });
 rec('editモード以外では区切る・消すを押せず、理由を字で言う',
     viewMode.disabled.every(Boolean)&&/編集モード.*閲覧モード/.test(viewMode.note)&&viewMode.back===false,
     JSON.stringify(viewMode));

 /* ---- 接続の診断(§9.101) ---- */
 await page.waitForFunction(()=>document.querySelectorAll('#lgDiagBody .lg-diag-step').length>0,
                            null,{timeout:20000});
 const diag=await page.evaluate(()=>({
  steps:document.querySelectorAll('#lgDiagBody .lg-diag-step').length,
  targets:[...document.querySelectorAll('#lgDiagDb option')].map(o=>o.value),
  verdict:document.getElementById('lgDiagVerdict').textContent,
  head:document.querySelectorAll('#lgDiagBody .lg-diag-kv').length,
 }));
 rec('点検の段を開くと段階ごとの結果が出る',diag.steps>=5,diag.steps+'段階');
 rec('対象の選択肢はサーバーが返した接続先から作る（決め打ちにしない）',
     diag.targets.length>=3&&diag.targets.includes('MASTER'),JSON.stringify(diag.targets));
 rec('読み込み先・UNCかどうかを添える',diag.head>=3,diag.head+'項目');

 /* **「走った」と「答えが是」を分ける。** 存在確認は例外を出さなければ
    ok=true だが、値が False なら「無い」という答え。✓を付けると成功と
    読めてしまうので、印を分けている（実際に紛らわしかった）。 */
 await page.selectOption('#lgDiagDb','MASTER');
 await page.click('#lgDiagRun');
 await page.waitForFunction(()=>/成功|止まった|失敗/.test(
   document.getElementById('lgDiagVerdict').textContent||''),null,{timeout:20000});
 const okCase=await page.evaluate(()=>({
  verdict:document.getElementById('lgDiagVerdict').textContent,
  ng:document.querySelectorAll('#lgDiagBody .lg-diag-step.is-ng').length,
  no:document.querySelectorAll('#lgDiagBody .lg-diag-step.is-no').length,
 }));
 rec('手元のDBは全段階を通る',okCase.verdict==='すべて成功'&&okCase.ng===0&&okCase.no===0,
     JSON.stringify(okCase));

 /* 届かないDBの見せ方は**応答を差し替えて**確かめる。検証用フィクスチャでは
    仕掛DBも手元に実在して全段階通ってしまい、失敗の描き分けを試せないため。
    ここで見たいのはサーバーの判定ではなく、**画面がどう見せるか**。 */
 const diagCase=async steps=>{
  await page.unroute(/\/api\/db-diagnose/).catch(()=>{});
  await page.route(/\/api\/db-diagnose/,route=>route.fulfill({status:200,
   contentType:'application/json',body:JSON.stringify({
    db:'SIKALOTNOW',path:'\\\\server\\share\\SIKALOTNOW.sqlite3',
    is_absolute:false,is_unc:true,ok:false,
    targets:[{key:'SIKALOTNOW',label:'仕掛（現在）'},{key:'MASTER',label:'マスタ一覧'}],
    steps})}));
  await page.evaluate(()=>{document.getElementById('lgDiagVerdict').textContent=''});
  await page.click('#lgDiagRun');
  await page.waitForFunction(()=>/止まった/.test(
    document.getElementById('lgDiagVerdict').textContent||''),null,{timeout:10000});
  return page.evaluate(()=>{
   const el=[...document.querySelectorAll('#lgDiagBody .lg-diag-step')];
   return {verdict:document.getElementById('lgDiagVerdict').textContent,
           marks:el.map(e=>e.querySelector('.lg-diag-mark').textContent),
           cls:el.map(e=>e.className.replace('lg-diag-step ','')),
           text:document.getElementById('lgDiagBody').textContent};
  });
 };

 /* (1) 例外は出ていないが答えが「無い」——**✓を付けない**。
    存在確認は例外を出さなければ ok=true なので、値を見ないと
    「確認できた＝有る」と読めてしまう(実際に紛らわしかった)。 */
 const noCase=await diagCase([
  {name:'親フォルダの存在確認 (Path.exists)',ok:true,value:'True'},
  {name:'ファイルの存在確認 (Path.exists / os.stat)',ok:true,value:'False'},
  {name:'サイズ・更新時刻 (Path.stat)',ok:false,error:'FileNotFoundError: なし'},
  {name:'SQLiteへ接続してテーブル一覧を取得',ok:false,error:'OperationalError'},
 ]);
 rec('どの段階で止まったかを名指しする',/「ファイルの存在確認」で止まった/.test(noCase.verdict),noCase.verdict);
 rec('答えが「無い」段階に✓を付けない',noCase.marks[1]==='−'&&noCase.cls[1]==='is-no',
     JSON.stringify(noCase.marks)+' / '+JSON.stringify(noCase.cls));
 rec('答えが「無い」ことを日本語で書く',/ありません/.test(noCase.text));
 rec('その先は道連れとして薄く出す（原因と取り違えない）',
     noCase.cls.slice(2).every(c=>c==='is-after'),JSON.stringify(noCase.cls));

 /* (2) 例外で落ちた場合。最初の1件だけが×で、WinErrorは添える
    (現地の切り分けでは番号が決め手になる)。 */
 const errCase=await diagCase([
  {name:'親フォルダの存在確認 (Path.exists)',ok:true,value:'True'},
  {name:'サイズ・更新時刻 (Path.stat)',ok:false,error:'OSError: 予期しないネットワークエラー',winerror:59},
  {name:'SQLiteへ接続してテーブル一覧を取得',ok:false,error:'OperationalError'},
 ]);
 rec('例外で落ちた最初の段階は×',errCase.marks[1]==='×'&&errCase.cls[1]==='is-ng',
     JSON.stringify(errCase.marks)+' / '+JSON.stringify(errCase.cls));
 rec('WinErrorがあれば添える（現地の切り分けで効く）',/WinError 59/.test(errCase.text));
 rec('2件目以降の失敗は薄くする',errCase.cls[2]==='is-after',JSON.stringify(errCase.cls));
 await page.unroute(/\/api\/db-diagnose/);

 // ---- 6. 画面を出ると自動更新が止まる ----
 await page.click('#lgHead .lg-step[data-step="logs"]');
 await page.check('#lgAuto');
 const running=await page.evaluate(()=>WL.logView.state.auto);
 await page.click('#openMasterMaint');
 await W.until(page,()=>document.body.classList.contains("mm-mode"),null,{ms:8000,what:"マスタ管理へ移る"});
 const stopped=await page.evaluate(()=>({auto:WL.logView.state.auto,timer:WL.logView.state.timer,
   hidden:document.getElementById('logPanel').hidden,
   mode:document.body.classList.contains('lg-mode')}));
 rec('自動更新を入れられる',running===true);
 rec('別の画面へ移ると自動更新が止まる',stopped.auto===false&&stopped.timer===0,JSON.stringify(stopped));
 rec('別の画面へ移るとログ画面は閉じる',stopped.hidden===true&&stopped.mode===false,JSON.stringify(stopped));
 await page.evaluate(()=>{try{localStorage.removeItem('wlFeedbackLogV1')}catch(e){console.log('報告ログを消せない: '+e.message)}});

}, {viewport:{width:1600,height:950}});
