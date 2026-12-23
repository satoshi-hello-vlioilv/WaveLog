/* test_bootreport.js: 起動の状況をアプリから取れる（§9.316）

   ============================================================
   ここで固定すること
   ------------------------------------------------------------
    1. `/api/boot-report` が **読むだけ**で1つにまとまって返る
    2. **版は「いま動いているコード」のもの**（/api/build と一致する）
       ——「直したはずの版が実際に動いているか」はここでしか分からない
    3. 置き場は**解決した実際のパス**（設定の綴りではない）
    4. **「在る」だけで済ませない**——0バイトのファイルは「読めない」と言う
       （§9.314。隔離されて中身が消える形が実際に起きうる。答えの作り方は Rust の`boot_report`の試験が見て、ここは画面の見せ方を見る）
    5. 直近の起動1回ぶんのログが入り、区切りが無ければそう書く
    6. 画面は開いた時点で取りに行く（押さないと材料が揃わない、にしない）
    7. 読めない置き場は行そのものが目立つ（§3。文字にも出す）
    8. 「まとめてコピー」は**サーバーが作った文章をそのまま**写す
       （画面で組み立て直すと、貼ってもらった文と実物が食い違いうる）

   4と7の材料は**答えの1行だけ**を差し替えて作る（本物の置き場へ試しの物を書かない・§9.504）。
   ============================================================ */
'use strict';
const {run}=require('./lib/harness.js');
const B='http://127.0.0.1:5029';

run('test_bootreport: 起動の状況をアプリから取れる（§9.316）', async ({page,rec,B,W,idle,paint,errs,browser})=>{

 await page.goto(B+'/',{waitUntil:'domcontentloaded'});
 await page.waitForSelector('#openLogView',{timeout:20000});

 const get=u=>page.evaluate(async x=>(await fetch(x)).json(),u);

 // ---- 1. まとまって返る ----
 const d=await get('/api/boot-report');
 rec('起動の状況が1つにまとまって返る',
     d&&d.ok===true&&Array.isArray(d.places)&&Array.isArray(d.records)&&typeof d.text==='string',
     d&&d.text?String(d.text.length)+'文字':JSON.stringify(d).slice(0,80));
 rec('貼れる文章に版・置き場・ログの3つが入る',
     /版\s*:/.test(d.text)&&/置き場（いま見に行っている先）/.test(d.text)&&/直近の起動のログ/.test(d.text));

 // ---- 2. 版は「いま動いているコード」のもの ----
 const build=await get('/api/build');
 rec('版はいま動いているコードのもの（/api/build と一致）',
     !!d.env&&d.env.version===build.version&&new RegExp('VER'+String(build.version).replace(/\./g,'\\.')).test(d.text),
     'report='+(d.env||{}).version+' build='+build.version);
 rec('アプリの実体・OS・端末も名乗る（どの実体が動いているか）',
     !!(d.env&&d.env.exe&&d.env.platform&&d.env.pcName!==undefined)&&d.text.includes(d.env.exe),
     (d.env||{}).exe+' / '+(d.env||{}).platform+' / '+((d.env||{}).pcName||''));

 // ---- 3. 置き場は解決した実際のパス ----
 const by=n=>d.places.find(p=>p.label===n);
 const root=by('アプリ本体');
 rec('アプリ本体とデスクトップ版の本体の置き場も出る',!!root&&!!root.path&&!!by('デスクトップ版の本体'),root&&root.path);
 rec('見に行く先が一通り並ぶ（ログ・runtime・作業用・local.json・DB）',
     ['ログ','runtime','作業用フォルダ','config/local.json'].every(by)
     && d.places.some(p=>/^DB: /.test(p.label)),
     d.places.map(p=>p.label).join(' / '));

 // ---- 5. 直近の起動のログ ----
 rec('直近の起動のログが入る',d.records.length>0,d.records.length+'件');
 rec('区切りが見つかったかを言う（見つからなければ末尾と書く）',
     typeof d.bootMarkFound==='boolean'
     && (d.bootMarkFound ? !/末尾を出しています/.test(d.text) : /末尾を出しています/.test(d.text)),
     'bootMarkFound='+d.bootMarkFound);

 // ---- 4・7. 0バイトの「在る」を、画面が目立たせる ----
  await page.route('**/api/boot-report',async route=>{
   const r=await route.fetch(),j=await r.json(),p=j.places.find(x=>x.label==='runtime');
   Object.assign(p,{exists:true,readable:false,bad:true,size:0});
   await route.fulfill({response:r,json:j});
  });

  // ---- 7. 読めない置き場は行そのものが目立つ ----
  await page.click('#openLogView');
  await page.waitForSelector('#logPanel:not([hidden])',{timeout:15000});
  // **待って落ちる形にしない**——自動で取りに行かない実装だと FATAL になって
  // 何が壊れたのか読めない。待ってから、出たかどうかを1件として言う。
  let auto=true;
  try{await page.waitForFunction(()=>document.querySelectorAll('#lgBootBody .lg-table tbody tr').length>0,
                                 null,{timeout:8000})}
  catch(e){auto=false;await page.evaluate(()=>WL.logView.showStep('check'));await page.click('#lgBootRun');
           await page.waitForSelector('#lgBootBody .lg-table tbody tr',{timeout:8000})}
  const ui=await page.evaluate(()=>{
   const rows=[...document.querySelectorAll('#lgBootBody .lg-table tbody tr')];
   // **置き場の名前の欄で選ぶこと**——行まるごとを見ると、備考に同じ語を
   // 持つ別の行（runtime）に当たって何も確かめないまま通る。
   const label=r=>((r.children[1]||{}).textContent||'').trim();
   const hit=rows.find(r=>label(r)==='runtime');
   return {rows:rows.length,bad:!!(hit&&hit.classList.contains('is-bad')),
           text:hit?hit.textContent.replace(/\s+/g,' ').slice(0,80):'',
           badCount:rows.filter(r=>r.classList.contains('is-bad')).length,
           env:(document.querySelector('#lgBootBody .lg-facts')||{}).textContent||'',
           /* 無いのがふつうの置き場（local.json）は「要確認」にしない（§9.510） */
           staged:(()=>{const r=rows.find(r=>label(r)==='config/local.json');
             return r?{bad:r.classList.contains('is-bad'),text:(r.children[0]||{}).textContent.trim()}:null})(),
           facts:(document.getElementById('lgFacts')||{}).textContent||''};
  });
  rec('開いた時点で取りに行く（押さなくても材料が揃う）',auto&&ui.rows>1,
      auto?(ui.rows+'行'):'「取得」を押すまで空だった');
  rec('読めない置き場は行が目立つ',ui.bad,ui.text);
  rec('文字でも読める（色だけで伝えない）',/読めない|無い/.test(ui.text),ui.text);
  rec('無いのがふつうの置き場は「無し（ふつう）」で、要確認に数えない（偽の警告を出さない）',
      !ui.staged||(ui.staged.bad===false&&/ふつう|あり/.test(ui.staged.text)),JSON.stringify(ui.staged));
  rec('報告の段も読めない置き場を名指しする（点検の段へ1手で行ける）',
      /置き場\s*\d+か所 要確認.*runtime/.test(ui.facts.replace(/\s+/g,' ')),
      ui.facts.replace(/\s+/g,' ').slice(-80));
  rec('版は画面にも出る',new RegExp('VER'+String(build.version).replace(/\./g,'\\.')).test(ui.env),ui.env.slice(0,60));

  // ---- 8. コピーはサーバーが作った文章をそのまま ----
  const copied=await page.evaluate(async()=>{
   let got='';
   const orig=navigator.clipboard&&navigator.clipboard.writeText;
   try{Object.defineProperty(navigator,'clipboard',{configurable:true,
     value:{writeText:t=>{got=t;return Promise.resolve()}}})}catch(e){}
   document.getElementById('lgBootCopy').click();
   await new Promise(r=>setTimeout(r,300));
   const want=(WL.logView.bootState&&WL.logView.bootState.last||{}).text||'';
   if(orig){try{Object.defineProperty(navigator,'clipboard',{configurable:true,value:{writeText:orig}})}catch(e){}}
   return {got,want};
  });
  rec('「まとめてコピー」はサーバーが作った文章をそのまま写す',
      !!copied.got && copied.got===copied.want,
      'copied='+copied.got.length+' server='+copied.want.length);

}, {viewport:{width:1600,height:950}});
