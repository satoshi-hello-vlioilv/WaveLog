/* test_readfail.js: 設定を1回読めなかっただけで「空」と覚えない・空を元に共通の設定を書き換えない（§9.854）。
   物差し: 設定の読み込みを**1回だけ**失敗させ（次からは本物が答える）、
     ① その失敗のあとで列幅を引く・設定を保存しても、共通の設定（表示名・幅・式・出す項目）が1つも消えない
     ② 次に読むとき（一覧の読み直し・窓の開き直し）には、本物の設定が効く */
'use strict';
const {run}=require('./lib/harness.js');
const EQ='テスト設備A';

run('test_readfail: 1回読めなかった設定を空と覚えない（§9.854）',async({page,rec,B,W,idle,setMode})=>{
 const post=(p,b)=>fetch(B+p,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(b)}).then(r=>r.json());
 const get=p=>fetch(B+p).then(r=>r.json());
 let fail=[],failed=[];
 await page.route('**/api/**',r=>{
  const u=decodeURIComponent(r.request().url()),i=r.request().method()==='GET'?fail.findIndex(f=>u.includes(f)):-1;
  if(i<0)return r.continue().catch(()=>{});
  failed.push(...fail.splice(i,1));
  return r.fulfill({status:500,contentType:'application/json',body:JSON.stringify({error:'試験: 設定を読めません'})});
 });
 await page.addInitScript(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
 const open=async()=>{await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await page.waitForSelector('#grid th[data-col]',{timeout:30000});await idle()};
 const layout=t=>get('/api/column-layout-master?target='+encodeURIComponent(t));
 const drag=async(sel,dx)=>{
  const g=await page.evaluate(s=>{const r=document.querySelector(s).getBoundingClientRect();return{x:r.x+r.width/2,y:r.y+r.height/2}},sel);
  await page.mouse.move(g.x,g.y);await page.mouse.down();await page.mouse.move(g.x+dx,g.y,{steps:8});await page.mouse.up();await idle(600);
 };
 const toast=()=>page.evaluate(()=>[...document.querySelectorAll('#toastArea .toast')].map(e=>e.textContent.trim()).filter(Boolean).join('／'));

 /* ---------- 仕掛一覧 ---------- */
 await open();
 const T=await page.evaluate(()=>WL.list.listLayoutTarget());
 const cols=await page.evaluate(()=>[...document.querySelectorAll('#grid th[data-col]')].map(e=>e.dataset.col).filter(c=>!/^__/.test(c)).slice(0,4));
 const [c1,c2,c3]=cols;
 const want={target:T,order:[],hidden:[],widths:{[c2]:173,[c3]:191},names:{[c2]:'共通の名前'},formats:{},rules:{[c2]:'試験の決まり'},formulas:{},user_id:'tests'};
 await post('/api/display-rule-master',{name:'試験の決まり',self:'value',rows:[{conditions:[{left:{kind:'self'},op:'not_empty'}],text:'読み替え後',color:''}],user_id:'tests'});
 await post('/api/column-layout-master',want);
 fail=['/api/column-layout-master?target='+T,'/api/display-rule-master'];await open();
 rec('前提: 一覧の設定と表示ルールを1回だけ失敗させた',failed.length===2&&!fail.length,failed.join());
 await drag(`#grid th[data-col="${c1}"] .col-resize`,40);
 let now=await layout(T);
 rec('仕掛一覧: 読めなかった後に列幅を引いても、共通の列幅が消えない',now.widths[c2]===173&&now.widths[c3]===191,JSON.stringify(now.widths));
 rec('仕掛一覧: 表示名も残る',now.names[c2]==='共通の名前',JSON.stringify(now.names));
 await post('/api/column-layout-master',want);
 fail=['/api/column-layout-master?target='+T,'/api/display-rule-master'];await open();
 await page.evaluate(()=>WL.list.load(true));await idle();
 const head=await page.evaluate(c=>({見出し:document.querySelector(`#grid th[data-col="${CSS.escape(c)}"]`)?.textContent.trim(),
  値:document.querySelector(`#grid td[data-col="${CSS.escape(c)}"]`)?.textContent.trim()}),c2);
 rec('仕掛一覧: 次の読み込みで共通の表示名が効く',/共通の名前/.test(head.見出し),JSON.stringify(head));
 rec('仕掛一覧: 次の読み込みで表示ルールが効く',await page.evaluate(()=>WL.displayRules.names().includes('試験の決まり')));

 /* ---------- 列の設定パネルの保存（丸ごと置き換え） ---------- */
 await post('/api/column-layout-master',want);
 fail=['/api/column-layout-master?target='+T];await open();
 const err=await page.evaluate(async t=>{try{await WL.columnLayout.save(t,{...WL.columnLayout.get(t),widths:{x:100}});return ''}catch(e){return e.message}},T);
 now=await layout(T);
 rec('丸ごとの保存でも、読めていない設定を上書きしない',now.names[c2]==='共通の名前'&&now.widths[c2]===173,JSON.stringify(now.widths));
 rec('保存しなかったことと理由を言う',/読/.test(err),err||'（何も言わない）');

 /* ---------- 作業スケジュールの表示列（出す項目） ---------- */
 const items=['lotNo',c2,c3],EQ2=encodeURIComponent(EQ);
 await post('/api/schedule-content-master',{equipment:EQ,items,user_id:'tests'});
 await open();
 fail=['/api/schedule-content-master?equipment='+EQ];
 await page.click('#openSchedule');await page.waitForSelector('#scEquipmentSelect',{state:'attached'});await idle();
 if(fail.length)await page.evaluate(e=>{const s=document.getElementById('scEquipmentSelect');s.value=e;s.dispatchEvent(new Event('change',{bubbles:true}))},EQ);
 await idle();
 rec('前提: 出す項目の設定を1回だけ失敗させた',!fail.length,failed.join());
 const panel=async()=>{await page.evaluate(()=>document.getElementById('scContentModalBtn').click());await idle();
  return page.evaluate(()=>{const e=document.getElementById('lcSave');return !!e&&e.getBoundingClientRect().width>0})};
 const shown=await panel();
 if(shown)await page.evaluate(()=>document.getElementById('lcSave').click());
 await idle(600);
 const m=await get('/api/schedule-content-master?equipment='+EQ2);
 rec('作業スケジュール: 読めなかった後に設定を開いて保存しても、出す項目が消えない',shown&&JSON.stringify(m.items)===JSON.stringify(items),JSON.stringify({開いた:shown,items:m.items}));
 fail=Array(9).fill('/api/column-layout-master?target=timeline:'+EQ);
 await open();await page.click('#openSchedule');await page.waitForSelector('#scEquipmentSelect',{state:'attached'});await idle();
 const no=await panel();
 rec('作業スケジュール: 読めないあいだは設定の窓を開かず、理由を言う',!no&&/読/.test(await toast()),JSON.stringify({開いた:no,知らせ:await toast()}));
 fail=[];

 /* ---------- 帳票ブロックの候補 ---------- */
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 await page.click('#openMasterMaint');await page.waitForSelector('#masterMaintNav [data-master="reportBlock"]');
 await page.click('#masterMaintNav [data-master="reportBlock"]');await idle();
 const blocks=async()=>{
  await page.click('#masterMaintAdd');await idle();
  await page.evaluate(()=>[...document.querySelectorAll('.mm-tab')].find(x=>x.textContent.includes('何を載せるか'))?.click());await idle();
  const n=await page.evaluate(()=>document.querySelectorAll('.fb-cat').length);
  await page.evaluate(()=>document.getElementById('maintEditorClose')?.click());await idle();return n;
 };
 fail=['/api/report-block-master'];
 const a=await blocks(),b=await blocks();
 rec('帳票ブロック: 候補を読めなかった窓を開き直すと、候補が出る',!fail.length&&b>0,`1回目 ${a}・開き直し ${b}`);

 /* ---------- 測定画面の操業データ ---------- */
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 fail=['/api/operation-form?equipment='+EQ];
 const form=async()=>{await page.evaluate(e=>WL.opData.load(e),EQ);return page.evaluate(()=>WL.opData.defs().length)};
 await page.evaluate(()=>WL.opData.forget());
 const f1=await form(),f2=await form();
 rec('操業データ: 1回読めなくても、次に開くと入力欄がそろう',!fail.length&&f1===0&&f2>0,`1回目 ${f1}・次 ${f2}`);

 /* サーバーは、マスタを開けないと「200＋理由＋項目0件」で答える（§9.915）。「項目が無い設備」と覚えず、開いたまま読み直す。 */
 let left=2;
 const blink=r=>left-->0?r.fulfill({status:200,contentType:'application/json',body:JSON.stringify({ok:true,equipment:EQ,items:[],builtinOff:[],gridCols:12,error:'操業データの項目を読めませんでした: database is locked'})}):r.continue();
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 await page.route('**/api/operation-form**',blink);
 await page.evaluate(async()=>{
  const j=await(await fetch('/api/table?'+new URLSearchParams({db:'SIKALOTNOW',table:'仕掛',page:1,page_size:30}))).json();
  await WL.records.openMeasurement(j.rows.find(x=>!WL.split.hasSplit(x)));
 });
 await W.until(page,()=>/入力欄を出せません/.test(document.getElementById('toastArea').textContent),null,{ms:10000,what:'欄を出せない知らせ'});
 const o1=await page.evaluate(()=>({fields:document.querySelectorAll('.opf-host').length,note:document.getElementById('opDataNote').textContent}));
 rec('測定画面: 項目を読めなければ、理由と読み直すことを言う',o1.fields===0&&/番が空きませんでした/.test(o1.note)&&!/登録されていません/.test(o1.note),JSON.stringify(o1));
 await page.selectOption('#crewSize',{index:1});await page.evaluate(()=>document.activeElement.blur());
 const crew=await page.inputValue('#crewSize');
 await W.until(page,()=>document.querySelectorAll('.opf-host').length>0,null,{ms:25000,what:'入力欄が戻る'});await idle();
 const o2=await page.evaluate(()=>({crew:document.querySelector('#crewSize').value,hidden:document.getElementById('opDataNote').hidden,t:document.getElementById('toastArea').textContent}));
 rec('測定画面: 開いたまま入力欄が戻り、先に選んだ値も残る',o2.hidden&&o2.crew===crew&&!!crew&&/入力欄を出しました/.test(o2.t),JSON.stringify(o2));
 await page.unroute('**/api/operation-form**',blink);

 /* 表示ルール・並べ替えの登録も、読めなければ言う（§9.915）。 */
 fail=['/api/display-rule-master','/api/sort-presets?'];await open();
 const o3=await page.evaluate(()=>{document.getElementById('listSortPresetBtn').click();return {t:document.getElementById('toastArea').textContent,menu:document.getElementById('listSortMenu').textContent}});
 rec('仕掛一覧: 表示ルールを読めなければ、元の値のまま出していると言う',/表示ルールを読めませんでした/.test(o3.t),o3.t.slice(0,120));
 rec('並べ替えの登録を読めないのを「まだ登録がありません」と言わない',/読めませんでした/.test(o3.menu)&&!/まだ登録がありません/.test(o3.menu),o3.menu.replace(/\s+/g,' ').slice(0,120));

 /* ---------- 読めなかったことを「無い」「読み込み中」と言わない（§9.855） ---------- */
 const many=x=>Array(99).fill(x),list=()=>page.evaluate(()=>document.getElementById('masterMaintList').textContent.replace(/\s+/g,' ').trim());
 const master=async(k,bad)=>{
  fail=[];await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
  fail=many(bad);
  /* 最初に開く画面（操業データ項目）を読んでいる最中に、目当ての画面へ移る——前の画面が後から届く形。 */
  await page.click('#openMasterMaint');await page.waitForSelector(`[data-master="${k}"]`,{state:'attached'});
  await page.evaluate(k=>document.querySelector(`[data-master="${k}"]`).click(),k);await idle(500,9000);
  const t=await list();fail=[];return t;
 };
 for(const [k,bad,name] of [['equipment','/api/equipment-master','設備'],['accessPermission','/api/access-permission-master','アクセス権限']]){
  const t=await master(k,bad);
  rec(`${name}マスタ: 一覧を読めなければ、失敗と理由を言う（「読み込んでいます…」で止まらない）`,/読めませんでした.*試験/.test(t)&&/もう一度読む/.test(t),t.slice(0,60));
 }
 fail=many('/api/equipment-master');await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 await page.click('#openMasterMaint');await idle();
 for(const [k,name] of [['bladesetBlade','刃マスタ'],['shiftMaster','勤務体系'],['loadFactor','換算係数']]){
  await page.evaluate(k=>document.querySelector(`[data-master="${k}"]`).click(),k);await idle();
  const t=await page.evaluate(()=>document.getElementById('masterMaintPanel').textContent);
  rec(`${name}: 設備マスタを読めないのを「未登録」と言わない`,!/設備マスタが未登録/.test(t)&&/設備マスタを読めませんでした/.test(t),(t.match(/設備マスタ[がを][^。]*。/)||['字なし'])[0]);
 }
 fail=[];

 /* ---------- 自作の帳票ブロック ---------- */
 await post('/api/report-block-master',{name:'試験の塊',kind:'項目',content:'[{"label":"ロット","path":"basic.lotNo"}]',equipment:EQ,span:6,user_id:'tests'});
 const made=(await get('/api/report-block-master?equipment='+EQ2)).items.some(b=>b.name==='試験の塊');
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 fail=many('/api/report-block-master?equipment='+EQ);
 const info=()=>page.evaluate(async e=>{try{return {塊:(await WL.reportLayout.info(e)).blocks.some(b=>b.key==='試験の塊')}}catch(x){return {断り:x.message}}},EQ);
 const r1=await info();fail=[];const r2=await info();
 rec('帳票レイアウト: 自作の塊を読めないあいだは、理由を言って出さない',made&&/読めない/.test(r1.断り||''),JSON.stringify({made,...r1}));
 rec('帳票レイアウト: 次に読めば自作の塊が戻る',r2.塊===true,JSON.stringify(r2));

 /* ---------- 設備停止の追加（§9.856） ---------- */
 const EB='テスト設備B',REASON='/api/schedule/stop-reason-master?equipment=',say=()=>page.evaluate(()=>document.getElementById('scStopButtons').innerText.replace(/\s+/g,' '));
 await setMode('schedule');
 const stop=await post('/api/schedule/stop-reason-master',{equipment:EQ,category:'保全',name:'Aだけの停止',standardMinutes:20,user_id:'tests'});
 await post('/api/schedule/stop-reason-master',{equipment:EB,category:'保全',name:'Bだけの停止',standardMinutes:20,user_id:'tests'});
 await post('/api/schedule/stop-sub-master',{stopReasonId:stop.id,name:'試験の内訳',standardMinutes:15,user_id:'tests'});
 const sched=async()=>{await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();await W.openSchedule(page,EQ);await idle()};
 const to=e=>page.evaluate(e=>{const s=document.getElementById('scEquipmentSelect');s.value=e;s.dispatchEvent(new Event('change',{bubbles:true}))},e);
 await sched();fail=[REASON+EB];await to(EB);await idle();
 let t=await say();
 rec('設備停止: 替えた先の一覧を読めないとき、前の設備の停止内容を並べない',!/Aだけ/.test(t)&&/読めませんでした/.test(t),t.slice(0,80));
 await page.click('#scStopModalBtn');await idle();t=await say();
 rec('設備停止: 窓を開くと読み直して、その設備の停止内容が並ぶ',/Bだけの停止/.test(t),t.slice(0,60));
 await sched();
 let held=0;
 await page.route(u=>decodeURIComponent(u.href).includes(REASON+EQ),async r=>{held++;await new Promise(f=>setTimeout(f,1500));await r.continue().catch(()=>{})});
 await to(EB);await idle();
 const asked=page.waitForRequest(r=>decodeURIComponent(r.url()).includes(REASON+EQ),{timeout:9000});
 await to(EQ);await asked;                                   // 前の設備の答えを待っている最中に、もう一度替える
 await to(EB);await idle(800,12000);t=await say();
 rec('設備停止: 前の設備の答えが後から届いても、いまの設備の停止内容のまま',held>0&&/Bだけの停止/.test(t)&&!/Aだけ/.test(t),`遅らせた ${held}回・${t.slice(0,50)}`);
 await page.unroute(u=>decodeURIComponent(u.href).includes(REASON+EQ)).catch(()=>{});
 fail=['/api/schedule/stop-sub-master'];await sched();
 const pickA=()=>page.evaluate(id=>document.querySelector(`.sc-stop-button[data-id="${id}"]`).click(),stop.id);
 /* 窓を開くと読み直すので、その読み直しも1回失敗させる。 */
 fail=['/api/schedule/stop-sub-master'];await page.click('#scStopModalBtn');await idle();await pickA();await idle();t=await say();
 const btn=await page.evaluate(()=>[!!document.getElementById('scSpGo'),(document.getElementById('scSpReread')||{}).textContent||'']);
 rec('設備停止: 内訳を読めないのを「内訳なし」と言わず、そのまま入れさせない',/内訳を読めませんでした/.test(t)&&!/内訳なし/.test(t)&&!btn[0]&&!!btn[1],JSON.stringify(btn));
 if(btn[1]){await page.click('#scSpReread');await idle()}t=await say();
 rec('設備停止: 読み直すと内訳と時間が入り、追加できる',/試験の内訳/.test(t)&&/時間 15分/.test(t)&&await page.evaluate(()=>!!document.getElementById('scSpGo')&&!document.getElementById('scSpGo').disabled),(t.match(/入るもの.{0,40}/)||[''])[0]);

 /* ---------- 異常位置判定のロール ---------- */
 await setMode('edit');await post('/api/roll-master',{equipment:EQ,name:'試験ロール',diaMax:200,diaMin:190,user_id:'tests'});
 await open();await page.evaluate(()=>WL.records.openMeasurement(S.rows[0]));await idle();
 const roll=async()=>{await page.evaluate(()=>{WL.defect.open();document.querySelector('[data-defect-tab="roll"]').click()});await idle();
  const r=await page.evaluate(()=>document.getElementById('defectRollBasis').textContent);await page.click('#closeDefect');return r};
 fail=['/api/roll-master'];const l1=await roll(),l2=await roll();
 rec('異常位置判定: ロールを1回読めなくても、開き直すと読み直す',/読めませんでした/.test(l1)&&/本を読みました/.test(l2),`${l1.slice(0,50)} → ${l2.slice(0,40)}`);

 /* ---------- 読めないあいだ、聞き続けない（§9.857） ---------- */
 let bad='',asked2=0;
 await page.route(u=>!!bad&&u.pathname===bad,r=>{asked2++;return r.fulfill({status:500,contentType:'application/json',body:JSON.stringify({error:'試験: 設定を読めません'})})});
 const count=async ms=>{asked2=0;await new Promise(f=>setTimeout(f,ms));return asked2};   // 待ち: 決めた時間に何回聞くかを数える
 await page.addInitScript(()=>localStorage.setItem('AccessMeasurementUserId','tester'));
 await open();
 await page.evaluate(async()=>{const send=(u,b)=>fetch(u,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({user_id:'tester',...b})}).then(r=>r.json());
  const j=await send('/api/filter-presets',{name:'いつもの条件',db:S.db,table:S.table,mode:'',filters:[{column:S.columns[1],op:'not_empty',value:''}]});
  await send('/api/filter-presets/marks',{user:'tester',id:j.id,isDefault:true,isLocked:true});
  Object.keys(localStorage).filter(k=>/Filter/i.test(k)).forEach(k=>localStorage.removeItem(k))});
 bad='/api/filter-presets';await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await page.waitForSelector('#grid th[data-col]',{timeout:30000});
 const c1n=await count(3000),saved=()=>page.evaluate(()=>({名:document.getElementById('filterSavedName').textContent,条件:S.genericFilters.length}));
 const g1=await saved(),w1=await toast();
 rec('保存したフィルタ: 読めないあいだ、間をあけて聞く',c1n<=3,`3秒に${c1n}回`);
 rec('保存したフィルタ: 読めないことと、いつも適用が当たっていないおそれを言う',g1.名==='読めません'&&/いつも適用/.test(w1),`${JSON.stringify(g1)} ${w1.slice(0,60)}`);
 bad='';await W.until(page,()=>S.genericFilters.length>0,null,{ms:20000,what:'いつも適用の条件が当たる'});const g2=await saved();
 rec('保存したフィルタ: 読めるようになれば、いつも適用が自動で当たる',g2.条件===1&&g2.名!=='読めません',JSON.stringify(g2));
 await setMode('schedule');await sched();bad='/api/schedule/sync-status';
 await post('/api/schedule/plan/add',{equipment:EQ,kind:'作業',lotNo:'L0001',position:'end',detail:{lotNo:'L0001'},user_id:'tests'});
 await count(1500);const c2n=await count(3000);bad='';
 rec('作業スケジュール: 同期の状態を読めないあいだ、聞き続けない',c2n<=2,`3秒に${c2n}回`);
 fail=['/api/schedule-content-master'];
 const w2=await page.evaluate(async e=>{const says=[];await WL.scheduleView.withEquipment(e,[],()=>1,says);return says.join()},EB);
 rec('一括印刷: ほかの設備の出す項目を読めなければ、既定で載せたことを言う',/テスト設備B.*既定の列/.test(w2),w2.slice(0,90));

 /* ---------- 読めないのを「無い」と言わない（§9.858） ---------- */
 await setMode('edit');bad='/api/measurement/actuals/equipments';await open();await W.nav(page,'#openActuals');await idle();
 const eqs=()=>page.evaluate(()=>[...document.querySelectorAll('#acEquipment option')].map(o=>o.textContent).join('｜'));
 const e1=await eqs(),w3=await toast();
 rec('測定実績: 設備の一覧を読めないのを「実績なし」と言わない',!/実績なし/.test(e1)&&/件数不明/.test(e1)&&/設備の一覧を読めませんでした/.test(w3),`${e1} ${w3.slice(0,50)}`);
 bad='';await open();await W.nav(page,'#openActuals');await idle();const e2=await eqs();
 rec('測定実績: 読めれば、件数か「実績なし」を言う',/（(\d+件|実績なし)）/.test(e2),e2);
 const board=async()=>{await open();await W.nav(page,'#openDashboard');await idle();return page.evaluate(()=>document.querySelector('#dashBar .dash-msg').textContent)};
 bad='/api/dashboard-sets';const b1=await board();
 rec('ダッシュボード: 保存したセットを読めないことを言う',/セットを読めませんでした/.test(b1),b1);
 bad='/api/dashboard/sources';const b2=await board();
 rec('ダッシュボード: データの一覧を読めないことを言う',/データの一覧を読めませんでした/.test(b2),b2);
 const picked=async()=>{const r=page.waitForResponse('**/equip-tree');await page.click('#dashSlicer [data-ds-pick]');if(bad)await r;else r.catch(()=>{});await idle();
  return page.evaluate(()=>document.querySelector('.dash-slicepop').textContent)};
 bad='/api/dashboard/equip-tree';await board();const b3=await picked();
 rec('ダッシュボード: 設備の一覧を読めないのを「数えています」のままにしない',/設備の一覧を読めませんでした/.test(b3)&&/試験: 設定を読めません/.test(b3),b3);
 await page.click('#dashSlicer [data-ds-pick]');bad='';await picked();
 await W.until(page,()=>/テスト設備A/.test(document.querySelector('.dash-slicepop').textContent),null,{ms:8000,what:'開き直して設備が出る'});
 rec('ダッシュボード: 開き直すと、設備の一覧を読み直す',true,'');
 bad='/api/column-preset-master';await open();await page.click('#listColumnBtn');await idle();
 const first=()=>page.evaluate(()=>document.querySelector('#lcPresetSel option').textContent),p1=await first();
 bad='';await open();await page.click('#listColumnBtn');await idle();const p2=await first();
 rec('列の設定: 保存した設定を読めないことを、選ぶ欄が言う',/読めませんでした/.test(p1)&&/選ぶと/.test(p2),`${p1} → ${p2}`);
});
