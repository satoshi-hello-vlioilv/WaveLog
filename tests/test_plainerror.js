/* test_plainerror.js: SQLite の英語の理由を、画面では起きたことと次の一手の日本語で言う（§9.913）。
   ① 英語の字が言い直され、どのファイル・列かは残る ② 一覧・マスタの画面・保存で、英語の理由がそのまま出ない
   ③ 生の字は報告に残る ④ ふつうの日本語の断りは1字も変えない */
'use strict';
const {run}=require('./lib/harness.js');
const OPEN='unable to open database file: C:\\db\\master.sqlite3',EN=/unable to|is locked|constraint failed|disk I\/O|malformed|Error code/i;
run('test_plainerror: 英語の理由を日本語で言い直す（§9.913）',async({page,rec,B,W,idle,setMode})=>{
 await setMode('edit');
 await page.addInitScript(()=>localStorage.setItem('AccessMeasurementUserId','tester'));
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 const say=t=>page.evaluate(x=>WL.base.plainError(x),t);
 for(const [raw,want] of [
  ['設備マスタ読込失敗: '+OPEN,/^設備マスタ読込失敗: ファイルを開けません.*C:\\db\\master\.sqlite3$/],
  ['保存失敗: database is locked',/^保存失敗: ほかの処理が書いている最中/],
  ['database schema is locked: main',/^ほかの処理が書いている最中/],
  ['Error code 14: Unable to open the database file',/^ファイルを開けません/],
  ['disk I/O error',/^読み書きの途中で失敗しました/],
  ['database or disk is full',/^空き容量が足りません/],
  ['attempt to write a readonly database',/^書き込みを許されていない/],
  ['database disk image is malformed',/^ファイルが壊れています/],
  ['UNIQUE constraint failed: 刃マスタ.設備名, 刃マスタ.刃厚',/^同じ内容がもう登録されています（設備名・刃厚）$/],
  ['NOT NULL constraint failed: 設備マスタ.設備名',/^空欄にできない項目が空です（設備名）$/],
  ['no such table: 刃マスタ',/^表「刃マスタ」がありません$/],
 ])rec('言い直す: '+raw.slice(0,46),want.test(await say(raw))&&!EN.test(await say(raw)),await say(raw));
 const plain='同じ寸法の刃がもう登録されています（設備: テスト設備A）。';
 rec('ふつうの断りは変えない',await say(plain)===plain,await say(plain));

 const refuse=r=>r.fulfill({status:500,contentType:'application/json',body:JSON.stringify({error:'読めません: '+OPEN})});
 const text=()=>page.evaluate(()=>document.body.innerText);
 await page.route('**/api/table?**',refuse);
 await page.evaluate(()=>WL.list.selectDb('SIKALOTDEF').then(()=>0,()=>1));await idle();
 const list=await text();
 rec('一覧: 読めない理由を日本語で言う',/ファイルを開けません/.test(list)&&!EN.test(list),(list.match(/.*(開けません|unable).*/)||[''])[0].slice(0,160));
 await page.unroute('**/api/table?**',refuse);
 await page.route('**/api/roll-master**',refuse);
 await page.evaluate(()=>window.openMasterMaint('roll'));
 await W.until(page,()=>/開けません|unable/.test(document.body.innerText),null,{ms:10000,what:'マスタの画面の断り'});
 const mm=await text();
 rec('マスタの画面: 読めない理由を日本語で言う',/ファイルを開けません/.test(mm)&&!EN.test(mm),(mm.match(/.*(開けません|unable).*/)||[''])[0].slice(0,160));
 const rep=await page.evaluate(async()=>{
  const e=await fetch('/').then(()=>api('/api/roll-master',{method:'POST',headers:{'Content-Type':'application/json'},body:'{}'})).catch(x=>x);
  return {msg:e.message,why:WL.feedback.note('試験: ロールの保存',e).why};
 });
 rec('報告には元の字も残る',!EN.test(rep.msg)&&/元の字: .*unable to open database file/.test(rep.why),JSON.stringify(rep));
},{viewport:{width:1728,height:1152}});
