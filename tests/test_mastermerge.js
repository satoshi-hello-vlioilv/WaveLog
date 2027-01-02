/* test_mastermerge.js: 開いてから保存するまでに、ほかの PC が直した欄を消さない（§9.932）
   ============================================================
   更新の口は行の全部の欄を書く。画面が開いたときの行をそのまま送ると、ほかの PC が直した別の欄まで前の値へ戻っていた。
   「ほかの PC」は、画面を通さずに口へ直に書く。固定すること:
    1. 別の欄を直したなら両方が残る（右の詳細・使い分けの表・操業データ項目の右クリックと設定窓）
    2. 同じ欄を直したときは、両方の値を見せて聞く。戻れば書かず、打った値も消えない
    3. 消された行へは書かず、そう言う
    4. 共有の最新を確かめられなければ書かない
   ============================================================ */
'use strict';
const {run}=require('./lib/harness.js');
const B='http://127.0.0.1:5029',EQ='テスト設備A';
const post=async(p,b)=>{const r=await fetch(B+p,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(b)});if(!r.ok)throw new Error(`${p} ${r.status} ${await r.text()}`);return r.json()};
const items=p=>fetch(B+p).then(r=>r.json()).then(r=>r.items);

run('test_mastermerge: ほかの PC が直した欄を消さずに保存する（§9.932）',async({page,rec,W,idle,setMode,errs})=>{
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await setMode('edit');
 await page.evaluate(()=>localStorage.setItem('AccessMeasurementUserId','tester'));
 await page.reload({waitUntil:'domcontentloaded'});await W.booted(page);
 await page.click('#openMasterMaint');await W.until(page,()=>document.body.classList.contains('mm-mode'),null,{ms:20000,what:'マスタ管理'});await idle();
 const nav=async k=>{await page.click(`#masterMaintNav [data-master="${k}"]`);await idle()};
 const eq=async()=>(await items('/api/equipment-master')).find(x=>x.name===EQ);
 const other=async b=>{const x=await eq();return post('/api/equipment-master/update',{id:x.id,name:x.name,kind:x.kind,maxStrips:x.maxStrips,standardMinutes:x.standardMinutes,maxLineSpeed:x.maxLineSpeed,user_id:'PC-B',...b})};
 const open=async()=>{const id=(await eq()).id;await page.click(`#masterMaintList .mm-row[data-mm-id="${id}"]`);await idle();
  await W.until(page,()=>/記録者/.test(document.getElementById('maintEditorHint').textContent),null,{ms:8000,what:'詳細の足元'})};
 const type=async(k,v)=>{await page.fill(`#maintEditorForm [data-field="${k}"]`,v)};
 const save=async()=>{await page.click('#maintEditorSave');await idle()};
 const ask=()=>page.evaluate(()=>{const m=document.getElementById('appConfirmModal');return m&&!m.hidden?m.textContent.replace(/\s+/g,' '):''});

 /* ---- 1) 右の詳細 ---- */
 await nav('equipment');await open();
 await other({standardMinutes:'45'});
 await type('maxStrips','20');await save();
 let x=await eq();
 rec('別の欄を直したなら、両方の直しが残る（右の詳細）',Number(x.standardMinutes)===45&&Number(x.maxStrips)===20,JSON.stringify({標準:x.standardMinutes,条数:x.maxStrips}));
 rec('別の欄なら聞かない',!await ask(),await ask());

 /* ---- 2) 同じ欄 ---- */
 await nav('equipment');await open();
 await other({maxStrips:'12'});
 await type('maxStrips','30');await save();
 const q=await ask();
 rec('同じ欄を直したときは、両方の値を見せて聞く',/12/.test(q)&&/30/.test(q)&&/PC-B/.test(q)&&/最大条数/.test(q),q.slice(0,200));
 if(process.env.WAVELOG_SHOT)await page.screenshot({path:process.env.WAVELOG_SHOT+'/merge.png'});
 if(q)await page.click('#appConfirmCancel');
 await idle();
 x=await eq();
 const kept=await page.evaluate(()=>{const e=document.querySelector('#maintEditorForm [data-field="maxStrips"]');return e&&e.value});
 rec('戻ったら書かず、打った値も消えない',Number(x.maxStrips)===12&&kept==='30',JSON.stringify({書かれた:x.maxStrips,欄:kept}));
 if(kept){await save();if(await ask())await page.click('#appConfirmOk');await idle()}
 x=await eq();
 rec('「この画面の値で保存する」で、その値になる',Number(x.maxStrips)===30&&Number(x.standardMinutes)===45,JSON.stringify({条数:x.maxStrips,標準:x.standardMinutes}));

 /* ---- 1の続き) 使い分けの表 ---- */
 await nav('equipment');
 await page.evaluate(()=>[...document.querySelectorAll('#masterMaintPanel button')].find(b=>/使い分け/.test(b.textContent)&&b.offsetWidth).click());
 await page.waitForSelector(`[data-eu-kind="f"]`);
 await other({standardMinutes:'50'});
 await page.evaluate(id=>document.querySelector(`[data-eu-kind="f"][data-eu-id="${id}"]`).click(),x.id);await idle();
 x=await eq();
 rec('別の欄を直したなら、両方の直しが残る（使い分けの表）',Number(x.standardMinutes)===50&&x.disabledFeatures.length===1,JSON.stringify({標準:x.standardMinutes,外した:x.disabledFeatures}));

 /* ---- 1の続き) 操業データ項目 ---- */
 const OP='/api/operation-item-master',op=async id=>(await items(OP)).find(i=>String(i.id)===id);
 const pick=()=>page.evaluate(()=>[...document.querySelectorAll('.op-tile[data-op-id]')].find(e=>e.offsetWidth&&!e.classList.contains('is-pad')).dataset.opId);
 await nav('opItem');
 const id=await pick(),otherOp=async b=>post(OP+'/update',{...await op(id),user_id:'PC-B',...b});
 await otherOp({note:'B の備考'});
 await page.click(`.op-tile[data-op-id="${id}"]`,{button:'right'});await page.click('.op-menu [data-opm-span="6"]');await idle();
 let o=await op(id);
 rec('別の欄を直したなら、両方の直しが残る（右クリックで幅）',o.note==='B の備考'&&o.span===6,JSON.stringify({備考:o.note,幅:o.span}));
 await page.click(`.op-tile[data-op-id="${id}"]`);await page.waitForSelector('#opItemModal:not([hidden]) #opModalForm [data-op-span]');await idle();
 await otherOp({note:'B の備考2',span:3});
 const was=o.required;
 await page.evaluate(()=>{const e=document.getElementById('opdRequired');e.click()});await idle();
 await page.click('#opdSave');await idle();
 const oq=await ask();if(oq)await page.click('#appConfirmCancel');
 o=await op(id);
 rec('別の欄を直したなら、両方の直しが残る（設定窓）',!oq&&o.note==='B の備考2'&&o.span===3&&o.required!==was,JSON.stringify({聞いた:oq.slice(0,120),備考:o.note,幅:o.span,必須:o.required}));

 /* ---- 4) 確かめられない ---- */
 await nav('equipment');await page.evaluate(()=>{const t=[...document.querySelectorAll('#masterMaintPanel button')].find(b=>/一覧/.test(b.textContent)&&b.offsetWidth);if(t)t.click()});await idle();
 const FRESH='**/api/masters/fresh';
 await page.route(FRESH,r=>r.fulfill({status:503,contentType:'application/json',body:'{"error":"共有のマスタの最新を確かめられません（試験）"}'}));
 await open();await type('maxStrips','7');await save();
 const say=await page.evaluate(()=>document.body.innerText);
 x=await eq();
 rec('共有の最新を確かめられなければ、書かずに言う',Number(x.maxStrips)===30&&/最新を確かめられません/.test(say),JSON.stringify({条数:x.maxStrips}));
 await page.unroute(FRESH);

 /* ---- 3) 消された行 ---- */
 const LIST='**/api/equipment-master';
 await page.route(LIST,async r=>{if(r.request().method()!=='GET')return r.continue();const a=await r.fetch(),j=await a.json();return r.fulfill({response:a,json:{...j,items:j.items.filter(i=>i.name!==EQ)}})});
 await save();
 const gone=await page.evaluate(()=>document.body.innerText);
 x=await eq();
 rec('消された行へは書かず、そう言う',Number(x.maxStrips)===30&&/ほかの PC がこの行を消しています/.test(gone),JSON.stringify({条数:x.maxStrips}));
 await page.unroute(LIST);

 rec('画面の例外が出ていない',errs.length===0,errs.join(' / '));
});
