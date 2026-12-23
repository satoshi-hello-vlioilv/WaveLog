/* tests/lib/harness.js: 網の土台を1本にする（3-15 ①・§9.347）
   ============================================================
   161本の網のうち159本が「起動・rec・pageerror・close」を書き写していた。
   写しが159あると、§9.342 のような横断の変更（素のダイアログをやめる）が
   159箇所の問題になる。ここに集める。

     const {run}=require('./lib/harness.js');
     run('test_x: 何を見るか', async ({page,rec,B,setMode,idle,paint,W})=>{
       await page.goto(B+'/',{waitUntil:'domcontentloaded'});
       await W.booted(page); await idle();
       rec('…',cond,detail);
     }, {mode:'edit', viewport:{width:1700,height:1000}});

   この土台が受け持つこと:
    ・起動（環境変数で上書き可）と page（取得の数え上げ `track` を航行の前に張る）
    ・rec と集計（`PASS:`/`FAIL:` の行と `=== SUMMARY ===`——run_all.sh が数える形）
    ・pageerror の収集（`errs` で読める。**落とすかどうかは網が決める**——
      既存の網は「JSエラーが出ていない」を自分の判定として持っているので、
      土台が勝手に足すと二重に数える）
    ・**素のダイアログが1度も出ないこと**（§9.342。ここは横断の約束なので
      土台が1つ判定を足す。出たら閉じずに記録する——閉じると次の待ちが通って
      何事も無かったように見える）
    ・**条件待ち（`W.until`）が1つも時間切れになっていないこと**（§9.828）
    ・**落ちてもブラウザを閉じる**（閉じ忘れは後続の網を連鎖で落とす）
    ・終了コード: 0＝全部PASS ／ 1＝FAILあり ／ 2＝FATAL（例外）
   データとアクセスモードを始めの値へ戻すのは、次の本の前にランナーがする（§9.825・`tests/lib/server.sh` の `reset_home`）
   ============================================================ */
'use strict';
const W=require('./wait.js');
const B='http://127.0.0.1:5029';
/* ブラウザを起こすのはここ1箇所（§9.347）。`env`は起こすブラウザの環境へ重ねる（§9.625: 字の描き方の設定を変えた
   2つ目のブラウザ＝fontconfig を差し替えて比べる網）。閉じるのは呼んだ側。 */
async function launchBrowser(env={}){
 const {chromium}=require(process.env.WAVELOG_PLAYWRIGHT||'/opt/node22/lib/node_modules/playwright');
 const exe=process.env.WAVELOG_CHROMIUM||'/opt/pw-browsers/chromium-1194/chrome-linux/chrome';
 return chromium.launch({executablePath:exe,env:{...process.env,LC_CTYPE:process.env.LC_CTYPE||'C.UTF-8',...env}});
}
async function run(title,body,opts={}){
 const R=[],errs=[],native=[];
 const rec=(n,ok,d)=>{R.push({n,ok:!!ok,d});console.log((ok?'PASS':'FAIL')+': '+n+(d?' -- '+d:''))};
 const setMode=async m=>{await fetch(B+'/api/access-mode',{method:'POST',
   headers:{'Content-Type':'application/json'},body:JSON.stringify({mode:m})})};
 if(title)console.log('# '+title);
 let b=null,fatal=null;
 try{
  if(opts.mode)await setMode(opts.mode);
  /* ファイル名の文字コードは UTF-8（§9.551）。この網の環境は POSIX（UTF-8 でない）なので、Chromium は日本語の
     保存の名前（a.download）を使えず「download」へ倒す——現場の Windows では日本語のまま保存される。 */
  b=await launchBrowser();
  /* 起動時の画面（§9.630 ⑤）: 製品の既定はダッシュボード。網の多くは「起動したら仕掛一覧」を前提に書いてあるので、
     土台が端末の覚え（`WL.startView`の鍵）に「仕掛一覧」を入れて始める。既定を見る網は`start:'dashboard'`を渡す。
     網が自分で作る文脈（`browser.newContext`）にも同じ仕込みを当てる（書き写させない）。 */
  const startInit=`try{if(!localStorage.getItem('WaveLogStartViewV1'))localStorage.setItem('WaveLogStartViewV1',${JSON.stringify(opts.start||'list')})}catch(e){}`;
  const newCtx=b.newContext.bind(b);
  b.newContext=async(...a)=>{const c=await newCtx(...a);await c.addInitScript(startInit);return c};
  b.newPage=async(o={})=>{const c=await b.newContext(o);const pg=await c.newPage();pg.on('close',()=>c.close().catch(()=>{}));return pg};
  /* 文脈を1つ作る。`init` は最初の航行より前に走らせる小さな仕込み
     （localStorage へ使用設備を入れる等。test_listcache が使う）。 */
  const ctx=await b.newContext({viewport:opts.viewport||{width:1700,height:1000}});
  if(opts.init)await ctx.addInitScript(opts.init);
  const page=await ctx.newPage();
  page.on('pageerror',e=>{errs.push(e.message);console.log('[pageerror]',String(e.message||e).slice(0,160))});
  page.on('dialog',async d=>{native.push(d.type()+':'+d.message().slice(0,60));await d.dismiss().catch(()=>{})});
  const t=W.track(page);
  await body({page,rec,B,setMode,idle:t.idle,pending:t.pending,paint:()=>W.paint(page),W,errs,browser:b});
 }catch(e){
  fatal=e;console.log('FATAL: '+(e&&e.stack||e));
  R.push({n:'FATAL',ok:false,d:String(e&&e.message||e)});
 }finally{
  if(b)await b.close().catch(()=>{});
 }
 rec('素のダイアログが1度も出ていない（§9.342）',native.length===0,native.join(' / '));
 /* 待ちの時間切れ（`W.until`）は合格にしない（§9.828）。待った条件が一度も真にならなかった＝見るつもりの物を見ていない。 */
 rec('条件待ちが時間切れになっていない（§9.828）',W.timeouts.length===0,W.timeouts.join(' / '));
 const ng=R.filter(x=>!x.ok);
 console.log(`\n=== SUMMARY ===\n${R.length-ng.length}/${R.length} passed`);
 ng.forEach(x=>console.log(' -',x.n,x.d||''));
 process.exit(fatal?2:(ng.length?1:0));
}
/* サーバーの置き場（§9.825・`tests/lib/server.sh` が毎回まっさらに作る）。 */
const HOME=process.env.WAVELOG_HOME||'/tmp/wavelog-nets-home';
/* 端末の控え（§9.545）を白紙へ戻す。製品に消す口は無いので、置き場を直に消す。 */
function resetTerminal(){
 require('fs').rmSync(require('path').join(HOME,'local/WaveLog/terminal'),{recursive:true,force:true});
}
/* この端末の、アクセス権限マスタの行を直す（{列: 値}）。戻り値は直す前の値。製品の口では入れられない（自分の権限は自分で
   変えられない・§9.322）ので、マスタへ直に書く。製品は毎回読み直すので、その場で効く。 */
async function permission(values){
 const me=await fetch(B+'/api/access-mode').then(r=>r.json());
 const {DatabaseSync}=require('node:sqlite'),db=new DatabaseSync(require('path').join(HOME,'db/master.sqlite3'));
 try{
  db.exec('PRAGMA busy_timeout=5000');
  const at='WHERE [ログインID]=? AND [PC名]=?',who=[me.loginId,me.pcName];
  const old=db.prepare('SELECT * FROM [アクセス権限マスタ] '+at).get(...who);
  if(!old)throw new Error('この端末の行がアクセス権限マスタにありません: '+who.join(' / '));
  for(const [k,v] of Object.entries(values))db.prepare(`UPDATE [アクセス権限マスタ] SET [${k}]=? ${at}`).run(v,...who);
  return Object.fromEntries(Object.keys(values).map(k=>[k,old[k]]));
 }finally{db.close()}
}
/* 後片付け: 触った一覧の列レイアウトを白紙へ戻す（§9.360 の追補）。
   **画面の列を触るとその一覧のレイアウトが保存される**ので、触った網は
   自分で消す（同じ網の後の節が、前の節の列を見ないように。網のあいだはランナーが戻す）。
   送っていない設定だけが生き延びるのを防ぐため `clear:true` を必ず付ける（§9.212 ②）。 */
async function clearLayout(target,userId='test'){
 await fetch(B+'/api/column-layout-master',{method:'POST',
   headers:{'Content-Type':'application/json'},
   body:JSON.stringify({target,clear:true,order:[],hidden:[],widths:{},names:{},
     formats:{},rules:{},formulas:{},locks:[],sorts:{},aligns:{},user_id:userId})}).catch(()=>{});
}
/* 後片付け: この網が置いた実績（`Web測定バックアップ`）を空へ戻す（§9.351）。
   残った実績は**計画外実績として予定表に現れ**（§9.33）、行数・作業可否・
   「作業中」の有無を変えるので、同じ網の後の節の前に呼ぶ（本と本のあいだはランナーが戻す）。
   戻り値は消した件数（0なら何も置いていない）。 */
async function clearRecords(){
 const r=await fetch(B+'/api/measurement/backup/list').then(x=>x.json()).catch(()=>({items:[]}));
 const ids=[...new Set((r.items||[]).map(i=>i.id).filter(Boolean))];
 if(!ids.length)return 0;
 await fetch(B+'/api/measurement/backup/delete',{method:'POST',
   headers:{'Content-Type':'application/json'},body:JSON.stringify({ids})}).catch(()=>{});
 return ids.length;
}
/* 素の表の中身（`id`は rowid）。**持ち主や論理削除まで見える唯一の口**——
   製品のAPIは「いま使える行」しか返さないので、残った行はここからしか分からない。 */
async function masterRows(table){
 const j=await fetch(B+'/api/master-table/'+encodeURIComponent(table)+'?limit=2000')
   .then(r=>r.json()).catch(()=>({}));
 return j.items||[];
}
/* 触る前の行を控える（§9.362 ⑤）。
   製品の「削除」が**論理削除**（`有効=0`）のマスタ——設備・勤務体系など——は、
   APIで消しても**行は残る**。触った網は自分で片付ける必要がある。
   **名前で拾わないこと**——名前を前提にすると、同じ名前を使う他の網の期待と
   食い違う（§9.284）。「**触る前に居なかった行**」だけを消す。 */
async function masterSnapshot(tables){
 const snap=new Map();
 for(const t of tables)snap.set(t,new Set((await masterRows(t)).map(r=>r.id)));
 return snap;
}
/* 控えより後に増えた行を消す。戻り値は消した件数（0なら何も残していない）。 */
async function dropNewMasterRows(snap){
 let n=0;
 for(const [t,ids] of snap){
  for(const r of await masterRows(t)){
   if(ids.has(r.id))continue;
   await fetch(B+'/api/master-table/'+encodeURIComponent(t)+'/delete',{method:'POST',
     headers:{'Content-Type':'application/json'},body:JSON.stringify({id:r.id})}).catch(()=>{});
   n++;
  }
 }
 return n;
}
/* 材料は自分で注ぎ込む（§9.351・§9.362 ⑥）。「記録が1件ある」ことを前提に
   する網は、**他の本の置き土産に頼らない**——ランナーが実績を1本ごとに空へ
   戻すようになった（§9.362 ①）ので、頼っていた網は待ちが timeout する。

   中身は`codec:'json-full-v32'`＝**レコードそのままのJSON**で渡すこと。
   `'x'`のような当て字だと一覧には出るが、**開いた先の帳票が組み立てられない**
   （実測: `.record-list-row`は出るのに`#reportContent .rp-blocks`で25秒待つ）。
   戻り値は記録ID。後片付けは`clearRecords()`が持つ。 */
async function seedRecord(opt={}){
 const id=opt.id||('seed-'+Date.now().toString(36)+'-'+Math.random().toString(36).slice(2,6));
 const equipment=opt.equipment||'テスト設備A';
 const lotNo=opt.lotNo||('SEED-'+String(id).slice(-6));
 const basic={lotNo,inspectionNo:opt.inspectionNo||'',castingNo:opt.castingNo||''};
 const status=opt.status||'編集中';
 const body={id,equipment,lotNo,inspectionNo:basic.inspectionNo,castingNo:basic.castingNo,
   status,codec:'json-full-v32',user_id:opt.userId||'tests',
   payload:JSON.stringify(Object.assign(
     {id,status,basic,settings:{registeredEquipment:equipment},measurements:{}},opt.extra||{}))};
 await fetch(B+'/api/measurement/backup',{method:'POST',
   headers:{'Content-Type':'application/json'},body:JSON.stringify(body)}).catch(()=>{});
 return id;
}
/* 列レイアウトを**控えて、控えた形へ丸ごと戻す**（§9.360 の追補）。`clearLayout()`は白紙へ戻すので、
   **元から設定が在った対象では消しすぎる**（通しで test_actuals が「列レイアウトマスタ -1」と名指しされた）。
   逆に一部の鍵（`formulas`だけ等）を戻すと、元が空の対象に行が残る（test_colsrcfx が +3）。
   触る前に`snapLayout()`で控え、`restoreLayout()`で戻す——元が空なら白紙、そうでなければ控えた全部。 */
const LAYOUT_KEYS=['order','widths','hidden','names','formats','rules','formulas','locks','sorts','aligns'];
async function snapLayout(target){
 return fetch(B+'/api/column-layout-master?target='+encodeURIComponent(target)).then(r=>r.json()).catch(()=>({}));
}
async function restoreLayout(target,l,userId='test'){
 const v=l||{};
 const empty=!LAYOUT_KEYS.some(k=>{const x=v[k];return Array.isArray(x)?x.length:(x&&Object.keys(x).length)});
 if(empty){await clearLayout(target,userId);return}
 const body={target,user_id:userId};
 LAYOUT_KEYS.forEach(k=>{body[k]=v[k]||(k==='order'||k==='hidden'||k==='locks'?[]:{})});
 await fetch(B+'/api/column-layout-master',{method:'POST',headers:{'Content-Type':'application/json'},
   body:JSON.stringify(body)}).catch(()=>{});
}
module.exports={run,launchBrowser,B,HOME,resetTerminal,permission,clearLayout,clearRecords,seedRecord,masterRows,masterSnapshot,dropNewMasterRows,snapLayout,restoreLayout};
