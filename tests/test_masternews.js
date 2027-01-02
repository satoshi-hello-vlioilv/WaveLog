/* test_masternews.js: ほかの PC が直したマスタが、開いたままの画面にも届く（§9.930）
   ============================================================
   画面は設定（列・紙の配置・表示ルール・設備・保存したフィルタ・操業データの項目など）を1回読んだら、窓を閉じるまで読み直さなかった。
   何日も開いたままの PC には変更が届かず、古い控えから作った保存が相手の変更を黙って元へ戻していた。
   サーバーが「生きている」の答えでマスタの見かけを返し、変わっていれば次に使うときに読み直す。

   物差し（「ほかの PC」は画面を通さずに口へ直に書く）:
    1. 開き直した紙に相手の変更が出る  2. ここで直しても相手の変更が残る  3. 変わっていなければ読み直さない・変われば全部読み直す
    4. 読み直せないときは前の設定のまま（既定へ戻さない・騒がない）  5. 読み直している最中に保存した値を、古い答えで戻さない
   ============================================================ */
'use strict';
const {run,seedRecord}=require('./lib/harness.js');
const EQ='テスト設備A',T='report:'+EQ;
run('test_masternews: ほかの PC が直したマスタが届く（§9.930）', async ({page,rec,B,W,idle})=>{
 const LAYOUT='**/api/column-layout-master?target=report*';
 const other=(path,body)=>fetch(B+path,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(body)}).then(r=>r.json());
 const server=()=>fetch(B+'/api/column-layout-master?target='+encodeURIComponent(T)).then(r=>r.json()).then(j=>j.hidden||[]);
 const beat=()=>page.evaluate(()=>WL.heartbeat());
 const has=k=>page.evaluate(k=>!!document.querySelector(`#reportContent [data-rp-block="${k}"]`),k);
 const open=async()=>{await page.evaluate(()=>WL.records.openRecordsSafe('編集中'));await W.openRecordReport(page,{has:'MN1'});await W.paper(page)};
 const hide=k=>page.evaluate(async([T,k])=>{const l=WL.columnLayout.saved(T);
  await WL.columnLayout.patch(T,{order:l.order,hidden:[...new Set([...l.hidden,k])]})},[T,k]);
 await seedRecord({lotNo:'MN1'});
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});
 await page.evaluate(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
 await page.reload({waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 await beat();await open();
 const order=await page.evaluate(()=>[...document.querySelectorAll('#reportContent [data-rp-block]')].map(e=>e.dataset.rpBlock));
 rec('0. 前提: 紙に「コース情報」と「登録状態」が出ている',await has('コース情報')&&await has('登録状態'),order.join('・'));

 await other('/api/column-layout-master',{target:T,order,hidden:['コース情報']});
 await beat();await open();
 rec('1. ほかの PC が外したブロックが、開き直した紙から消える',!await has('コース情報'));
 await hide('登録状態');
 const both=await server();
 rec('2. ここで別のブロックを外しても、ほかの PC が外した分は残る',both.includes('コース情報')&&both.includes('登録状態'),JSON.stringify(both));

 /* 読んだ口を数える。画面の道は関数で通す（どの画面も同じ口を使う）。 */
 let asked=[];
 page.on('request',r=>{if(r.method()==='GET'&&r.url().includes('/api/'))asked.push(new URL(r.url()).pathname)});
 const WANT=['/api/column-layout-master','/api/display-rule-master','/api/equipment-master','/api/operation-form','/api/schedule/row-style-master'];
 const use=async()=>{asked=[];
  await page.evaluate(async T=>{await WL.columnLayout.load(T);await WL.displayRules.load();await WL.records.loadEquipmentMaster();await WL.opData.refresh()},T);
  await page.evaluate(()=>document.querySelector('#openSchedule').click());await idle();
  return WANT.filter(p=>asked.includes(p))};
 await beat();await use();
 const calm=await use();
 rec('3. 変わっていなければ、覚えた設定を読み直さない',!calm.length,calm.join('・')||'0本');
 await other('/api/equipment-master',{name:'ほかのPCが足した設備',reuseExisting:true});
 await beat();
 const news=await use();
 rec('3. 変わったら、次に使うときに全部読み直す',news.length===WANT.length,'読み直さない: '+(WANT.filter(p=>!news.includes(p)).join('・')||'0本'));
 rec('3. ほかの PC が足した設備が、この画面の顔ぶれに入る',
  await page.evaluate(()=>WL.records.equipmentMasterState.items.some(x=>x.name==='ほかのPCが足した設備')));

 await other('/api/column-layout-master',{target:T,order,hidden:['コース情報','登録状態','作業時間']});
 await beat();
 await page.route(LAYOUT,r=>r.fulfill({status:500,contentType:'application/json',body:'{"error":"試し: 読めません"}'}));
 await open();
 const kept={コース情報:await has('コース情報'),登録状態:await has('登録状態'),hint:await page.evaluate(()=>!!document.getElementById('rpUnreadHint'))};
 rec('4. 読み直せないときは、前に読めた配置のまま出す',!kept.コース情報&&!kept.登録状態&&!kept.hint,JSON.stringify(kept));
 await page.unroute(LAYOUT);
 await open();
 rec('4. 読めるようになったら、次に開いたとき届く',!await has('作業時間'));

 /* 読み直しの答えを止めておき、そのあいだにここで保存する。 */
 await other('/api/column-layout-master',{target:T,order,hidden:['コース情報']});
 await beat();
 let go,old;const gate=new Promise(r=>{go=r}),fetched=new Promise(r=>{old=r});
 await page.route(LAYOUT,async r=>{const x=await r.fetch();old();await gate;await r.fulfill({response:x})});
 const reading=page.evaluate(T=>WL.columnLayout.load(T).then(()=>{}),T);
 await Promise.race([fetched,reading]);   // 読み直さなければ、止める答えも無い
 await page.evaluate(([T,order])=>WL.columnLayout.patch(T,{order,hidden:['丈別データ']}),[T,order]);
 go();await reading;await page.unroute(LAYOUT);
 const now=await page.evaluate(T=>WL.columnLayout.saved(T).hidden,T);
 rec('5. 読み直している最中に保存した値を、古い答えで戻さない',JSON.stringify(now)==='["丈別データ"]',JSON.stringify(now));
},{viewport:{width:1728,height:1152}});
