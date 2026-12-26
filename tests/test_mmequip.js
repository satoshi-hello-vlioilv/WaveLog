/* test_mmequip.js: マスタの盤で設備（表）を替えるとき、前の設備の中身を新しい設備の物として見せない・保存しない（§9.853）。
   物差し: 1つ目の設備の答えだけを遅らせて、すぐ次の設備を選ぶ。
     ① 札が言う設備と、盤の中身の設備が同じ（操業データ項目・記録した値・帳票レイアウト・換算係数・テーブル生データ）
     ② 替えているあいだは盤に触れない（覆い）——中身が届くまでは、まだ前の設備の盤だから
   中身がどの設備の物かは、答えの名前の頭に網が設備名を付けて見分ける。 */
'use strict';
const {run}=require('./lib/harness.js');
const [A,Z]=['テスト設備A','テスト設備B'];
const later=ms=>new Promise(f=>setTimeout(f,ms));

run('test_mmequip: 設備を替えるとき、前の設備の中身を出さない（§9.853）',async({page,rec,B,W,idle,errs})=>{
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 await page.evaluate(()=>document.getElementById('openMasterManager')?.click());
 if(!await page.$('[data-master="opItem"]'))await page.evaluate(()=>[...document.querySelectorAll('aside button')].find(b=>/マスタ管理/.test(b.textContent)).click());
 await page.waitForSelector('[data-master="opItem"]');await idle();
 let slow='',table='';
 await page.route('**/api/**',async r=>{
  const u=new URL(r.request().url()),q=u.searchParams,eq=q.get('equipment')||'';
  if(r.request().method()!=='GET')return r.continue();
  const late=(slow&&eq===slow)||(table&&q.get('table')===table);
  const send=o=>r.fulfill({contentType:'application/json',body:JSON.stringify(o)}).catch(()=>{});
  if(u.pathname==='/api/operation-item-master'){
   const x=await (await r.fetch()).json();(x.items||[]).forEach(i=>{i.name=`${eq||'共通'}｜${i.name}`});if(late)await later(1500);return send(x);
  }
  if(late)await later(1500);
  /* 1つ目の設備だけ違う画面になる答え（検証用の置き場には完了の実績が無く、中身で見分けられない）。 */
  if(u.pathname==='/api/schedule/load-factors'&&slow)return send({configured:eq!==A,points:[]});
  await r.continue().catch(()=>{});
 });
 const go=async k=>{await page.evaluate(k=>document.querySelector(`[data-master="${k}"]`).click(),k);await idle()};
 const chip=n=>page.evaluate(n=>document.querySelector(`.mm-scopebar [data-mm-scope="${n}"]`).click(),n);
 const pick=(id,n)=>page.evaluate(([id,n])=>{const s=document.getElementById(id);s.value=n;s.dispatchEvent(new Event('change',{bubbles:true}))},[id,n]);
 const covered=()=>page.evaluate(()=>{const e=document.querySelector('#masterMaintList .mm-scopebar,#masterMaintList .rl-edit'),b=e.getBoundingClientRect();
  return !!document.elementFromPoint(b.left+60,b.top+b.height/2)?.closest('.mm-loading')});
 const seen=()=>page.evaluate(([a,z])=>{const t=document.getElementById('masterMaintList').textContent,n=e=>t.split(e+'｜').length-1;
  return {前の設備:n(a),選んだ設備:n(z),札:document.querySelector('#masterMaintList .mm-scopebar .is-on')?.dataset.mmScope||document.getElementById('rlEqPick')?.value,
   覆い:!!document.querySelector('#masterMaintPanel .mm-loading:not([hidden])')}},[A,Z]);
 const fine=s=>s.前の設備===0&&s.選んだ設備>0&&s.札===Z&&!s.覆い;

 for(const [key,label,set] of [['opItem','操業データ項目',chip],['recordLayout','記録した値',n=>pick('rlEqPick',n)],['reportLayout','帳票レイアウト',chip]]){
  await go(key);
  if(key==='reportLayout')await page.evaluate(()=>{const f=WL.reportLayout.info;       // この盤は列の設定と塊の2つから組むので、答えの出口で名前と遅れを付ける
   WL.reportLayout.info=async e=>{const x=await f(e);if(e===window.__slow)await new Promise(r=>setTimeout(r,1500));
    return {...x,blocks:(x.blocks||[]).map(b=>({...b,label:`${e}｜${b.label||b.key}`,name:`${e}｜${b.name||b.key}`}))}}});
  slow=A;await page.evaluate(a=>{window.__slow=a},A);
  await set(A);await later(250);
  const c=await covered();
  await set(Z);await idle(500,9000);await W.until(page,()=>!document.querySelector('#masterMaintPanel .mm-loading:not([hidden])'),null,{ms:6000,what:'覆いが外れる'});
  await later(1600);                                    // 遅らせた答え（1.5秒）が届き切ってから見る
  slow='';const s=await seen();
  rec(`${label}: 中身は後から選んだ設備の物`,fine(s),JSON.stringify(s));
  rec(`${label}: 替えているあいだは盤に触れない`,c,String(c));
 }

 await go('loadFactor');
 const text=()=>page.evaluate(()=>document.getElementById('masterMaintList').textContent.replace(/\s+/g,' ').trim());
 await chip(Z);await idle();const want=await text();await chip('テスト設備C');await idle();
 slow=A;await chip(A);await later(200);await chip(Z);await idle(500,9000);const got=await text();slow='';
 rec('換算係数: 中身は後から選んだ設備の物',got===want,got.slice(0,90));

 await go('rawTable');
 const names=await page.evaluate(()=>[...document.querySelectorAll('#rawTableSelect option')].map(o=>o.value));
 const head=()=>page.evaluate(()=>[...document.querySelectorAll('#masterMaintList th')].map(e=>e.textContent.trim()).join());
 const [x,y]=['設備マスタ','ロールマスタ'].map((n,i)=>names.find(m=>m===n)||names[i+1]);
 await pick('rawTableSelect',x);await idle();const hx=await head();await pick('rawTableSelect',y);await idle();const hy=await head();
 await pick('rawTableSelect',names.find(n=>n!==x&&n!==y));await idle();
 table=x;await pick('rawTableSelect',x);await later(200);await pick('rawTableSelect',y);await idle(500,9000);table='';
 rec('テーブル生データ: 中身は後から選んだ表の物',hx!==hy&&await head()===hy,`${x}→${y}`);
 rec('エラーが出ない',!errs.length,errs.join(' / '));
});
