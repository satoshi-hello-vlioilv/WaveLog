/* test_listswitch.js: 元データの一覧を続けて切り替えても、最後に選んだ物だけが載る（§9.852）。
   画面は「切り替えた時」と「答えが届いた時」のあいだに次の操作を受ける。前の問い合わせの答えが後から届いたとき、
     ・前の表の名前で、いまの元データを読みに行かない（「無い表」のエラーになる）
     ・いまの見出しの下に、前の元データの行を並べない（エラーも出ないので、気づかずに読み違える）
   **答えをわざと遅らせること**（§9.331と同じ理由）——手元では往復が一瞬なので、遅らせない網は直す前でも通る。 */
'use strict';
const {run}=require('./lib/harness.js');

run('test_listswitch: 元データの一覧を続けて切り替える（§9.852）',async({page,rec,B,W,idle,errs,setMode})=>{
 const slow={};                                          // 道の印 → 遅らせる長さ
 await page.route('**/api/table*',async r=>{
  const u=new URL(r.request().url()),q=u.searchParams,k=`${u.pathname==='/api/tables'?'tables':'rows'}:${q.get('db')}:${q.get('search')||''}`;
  if(slow[k])await new Promise(f=>setTimeout(f,slow[k]));
  await r.continue().catch(()=>{});
 });
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 const keys=await page.evaluate(()=>[...document.querySelectorAll('aside [data-db-key]')].filter(b=>b.offsetWidth).map(b=>b.dataset.dbKey));
 const truth={};
 for(const k of keys){
  const t=(await (await fetch(`${B}/api/tables?db=${encodeURIComponent(k)}`)).json()).tables[0];
  truth[k]={table:t,columns:(await (await fetch(`${B}/api/table?db=${encodeURIComponent(k)}&table=${encodeURIComponent(t)}&page_size=5`)).json()).columns.slice(0,6).join()};
 }
 const [Q,P]=keys;                                       // 前に押す物・後に押す物
 rec('元データが2つ以上あり、列の顔ぶれが違う（見分けられる材料）',keys.length>1&&truth[P].columns!==truth[Q].columns,keys.join());
 const press=k=>page.evaluate(k=>document.querySelector(`aside [data-db-key="${k}"]`).click(),k);
 const now=()=>page.evaluate(()=>({db:S.db,table:S.table,columns:S.columns.slice(0,6).join(),err:document.querySelector('#grid .load-error')?.textContent||'',on:document.querySelector('aside [data-db-key].active')?.dataset.dbKey||''}));
 const right=(s,k)=>s.db===k&&s.table===truth[k].table&&s.columns===truth[k].columns&&!s.err&&s.on===k;
 const fresh=async()=>{await page.evaluate(()=>localStorage.removeItem('listTablesCacheV1'));await page.reload({waitUntil:'domcontentloaded'});await W.booted(page);await idle();errs.length=0};

 await fresh();slow['tables:'+P]=900;
 await press(P);await press(Q);await idle(500,8000);
 let s=await now();
 rec('表の名前の答えが遅れても、後から選んだ元データが載る',right(s,Q),JSON.stringify(s));
 rec('「無い表」を読みに行かない',!errs.length,errs.join(' / '));
 delete slow['tables:'+P];

 await fresh();slow['rows:'+P+':']=900;
 await press(P);await page.waitForRequest(r=>r.url().includes('/api/table?')&&r.url().includes('db='+encodeURIComponent(P)));
 await press(Q);await idle(500,8000);
 s=await now();
 rec('行の答えが遅れても、後から選んだ元データの行が載る',right(s,Q),JSON.stringify(s));
 delete slow['rows:'+P+':'];

 // 検索: 打ち直す前の答えが後から届く
 const lots=await page.evaluate(()=>{const c=S.columns.find(x=>/ロット/.test(x));return S.rows.map(r=>String(r[c]||'')).filter(Boolean)});
 const [a,b]=[lots[0],lots[1]];slow['rows:'+Q+':'+a]=900;
 const type=t=>page.evaluate(t=>{const e=document.getElementById('search');e.value=t;e.dispatchEvent(new Event('input',{bubbles:true}));e.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true}));e.dispatchEvent(new Event('change',{bubbles:true}))},t);
 await type(a);await page.waitForRequest(r=>r.url().includes('/api/table?')&&r.url().includes(encodeURIComponent(a)));
 await type(b);await idle(500,8000);
 const got=await page.evaluate(()=>{const c=S.columns.find(x=>/ロット/.test(x));return {box:document.getElementById('search').value,rows:[...new Set(S.rows.map(r=>String(r[c]||'')))]}});
 rec('検索を打ち直したら、打ち直した字の答えが残る',got.box===b&&got.rows.length>0&&got.rows.every(x=>x.includes(b)),JSON.stringify(got));
 delete slow['rows:'+Q+':'+a];

 // 一覧を読んでいる最中に別の画面へ移る: 後から届いた一覧が、移った先の見出しを書き換えない
 await fresh();slow['rows:'+P+':']=900;
 await press(P);await page.waitForRequest(r=>r.url().includes('/api/table?')&&r.url().includes('db='+encodeURIComponent(P)));
 await page.evaluate(()=>document.getElementById('openDashboard').click());await idle(500,8000);
 const head=await page.evaluate(()=>document.getElementById('fileName').textContent);
 rec('一覧を読んでいる最中にダッシュボードへ移ったら、見出しはダッシュボードのまま',/ダッシュボード/.test(head),head);
 delete slow['rows:'+P+':'];

 // 作業スケジュールが仕掛一覧を読んでいる最中に、左のメニューで別の一覧を押す: 押した一覧へ移る
 await setMode('schedule');
 await page.evaluate(()=>{localStorage.setItem('AccessMeasurementConfiguredEquipment','テスト設備A');localStorage.setItem('scLayoutPrefsV1',JSON.stringify({swap:false,open:'split'}))});
 await fresh();
 await press(P);await idle();slow['rows:'+Q+':']=1200;slow['tables:'+Q]=1200;
 await page.evaluate(()=>{localStorage.removeItem('listTablesCacheV1');document.getElementById('openSchedule').click()});
 const eq=await page.waitForSelector('[data-equipment="テスト設備A"]',{timeout:20000});await eq.evaluate(e=>e.click());
 await page.waitForFunction(()=>document.body.classList.contains('sc-split'),null,{timeout:8000});
 await press(P);await idle(500,9000);
 const at=await page.evaluate(()=>({sc:document.body.classList.contains('sc-mode'),db:S.db,on:document.querySelector('aside [data-db-key].active')?.dataset.dbKey||''}));
 rec('作業スケジュールの組み立て中に別の一覧を押したら、その一覧へ移る',!at.sc&&at.db===P&&at.on===P,JSON.stringify(at));
 rec('エラーが出ない',!errs.length,errs.join(' / '));

 // 写している途中で開けなかった一覧（§9.582）を後から開き直すとき、いまの画面を一覧へ替えない
 delete slow['rows:'+Q+':'];delete slow['tables:'+Q];
 await setMode('edit');
 let copying=true,opened=0;
 await page.route('**/api/tables?*',async r=>{if(copying)return r.fulfill({status:503,contentType:'application/json',body:JSON.stringify({error:'写しています',kind:'copying'})});
  opened++;await r.fallback()});
 await page.route('**/api/db-mirror/source*',r=>r.fulfill({contentType:'application/json',body:JSON.stringify({source:{mirrored:true}})}));
 await page.addInitScript(()=>{const f=window.setInterval;window.setInterval=(fn,ms,...a)=>f(fn,ms===20000?500:ms,...a)});   // 見に行く間隔（20秒）だけ縮める
 await fresh();
 await press(P);await page.waitForSelector('#grid .load-error[data-copying]',{state:'attached',timeout:8000});
 await page.evaluate(()=>document.getElementById('openDashboard').click());copying=false;
 await W.until(page,()=>S.columns.length>0&&!document.querySelector('#grid .load-error'),null,{ms:9000,what:'写し終えて開き直す'});
 const view=await page.evaluate(()=>WL.currentView);
 rec('写し終えた一覧を裏で開き直しても、見ている画面は替わらない',opened>0&&view==='dashboard',view);
});
