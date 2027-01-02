/* test_dashsave.js: ダッシュボードの保存が失敗しても、止まらず・日本語の理由を言い・押し直せば書ける（§9.920）。
   物差し: 届かない／断られた／書けた後の読み直しだけ失敗した、の3通りで、
     ①「保存しています…」で止まらない ②理由が日本語で出る ③直した組みが残り、もう一度押すと書ける */
'use strict';
const {run}=require('./lib/harness.js');
run('test_dashsave: ダッシュボードの保存の失敗を言い、押し直せる（§9.920）',async({page,rec,B,W,idle})=>{
 let how='';
 await page.route(/\/api\/(dashboards|table\/export-xlsx)/,r=>{
  const write=r.request().method()!=='GET';
  if(how==='届かない'&&write)return r.abort();
  if(how==='断られる'&&write||how==='読み直しだけ'&&!write)return r.fulfill({status:500,contentType:'application/json',body:JSON.stringify({error:'database is locked'})});
  return r.continue();
 });
 await page.addInitScript(()=>{localStorage.setItem('AccessMeasurementConfiguredEquipment','テスト設備A');localStorage.setItem('AccessMeasurementUserId','tester')});
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await W.nav(page,'#openDashboard');await idle();
 const look=()=>page.evaluate(()=>{const b=document.querySelector('#dashBar [data-db-save]');
  return {ボタン:b?b.textContent:'',押せる:!!b&&!b.disabled,知らせ:document.querySelector('#dashBar .dash-msg').textContent,枚:document.querySelectorAll('#dashGrid .dash-p').length}});
 const saved=()=>fetch(B+'/api/dashboards').then(r=>r.json()).then(j=>j.items.filter(x=>!x.builtin).map(x=>x.body.panels.length));
 const drop=async()=>{const n=(await look()).枚;
  for(let i=0;i<2;i++)await page.evaluate(()=>document.querySelector('#dashGrid .dash-p [data-db-del]').click());
  await W.until(page,n=>document.querySelectorAll('#dashGrid .dash-p').length<n,n,{ms:8000,what:'パネルが1枚減る'})};
 const save=async()=>{await page.evaluate(()=>document.querySelector('#dashBar [data-db-save]').click());
  await W.until(page,()=>!/保存しています/.test(document.querySelector('#dashBar .dash-msg').textContent),null,{ms:8000,what:'保存の結果が出る'});await idle();return look()};
 await page.click('#dashBar [data-db-editmode]');await idle();await drop();
 const n=(await look()).枚,japanese=t=>t.startsWith('✕')&&!/locked|TypeError/.test(t);
 for(const [h,word] of [['届かない',/アプリと話せません.*開き直して/],['断られる',/番が空きませんでした/]]){
  how=h;const a=await save();
  rec(`${h}: 止まらずに日本語の理由を言い、押し直せる`,a.ボタン==='保存'&&a.押せる&&word.test(a.知らせ)&&japanese(a.知らせ),JSON.stringify(a));
  rec(`${h}: 直した組みは残っている`,a.枚===n&&!(await saved()).length,JSON.stringify(a.枚));
 }
 how='読み直しだけ';const b=await save();
 rec('書けた後の一覧の読み直しだけ失敗したとき、書けたと言う',/入れ替えました|保存しました/.test(b.知らせ)&&JSON.stringify(await saved())===JSON.stringify([n]),JSON.stringify([b,await saved()]));
 how='';await drop();const c=await save();
 rec('続けて直して保存できる（「ほかの PC が先に直しました」にならない・2つに増えない）',/保存しました/.test(c.知らせ)&&JSON.stringify(await saved())===JSON.stringify([n-1]),JSON.stringify([c,await saved()]));

 /* 受け忘れた「届かない」も、受け皿が言う（§9.917） */
 how='届かない';
 const said=await page.evaluate(()=>WL.base.reach('/api/table/export-xlsx',{method:'POST'}).then(()=>'',e=>e.message));
 rec('共通の問い合わせは「Failed to fetch」だけを理由にしない',/^アプリと話せません/.test(said),said);
 await page.evaluate(()=>{WL.base.reach('/api/table/export-xlsx',{method:'POST'})});
 await W.until(page,()=>/操作を終えられませんでした/.test(document.getElementById('toastArea').textContent),null,{ms:8000,what:'受け皿の知らせ'});
 rec('届かなかったのに誰も受けなかった失敗も、知らせる',true,'');
},{mode:'edit',viewport:{width:1536,height:864}});
