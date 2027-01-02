/* test_mmloadfail.js: マスタを読めなかったときに行き止まりにしない（§9.927）。
   物差し: 設備マスタのほかの読み込みを全部失敗させて、マスタ管理の画面を1つずつ開く。
     ① どの画面も、何を読めなかったか（画面の名前）・理由・「もう一度読む」を1か所で言う
     ② 読めるようになってから「もう一度読む」を押すと、その画面が出る
     ③ 設備ごとの盤は、どの設備を読めなかったかを札が言い、ほかの設備へ移れる */
'use strict';
const {run}=require('./lib/harness.js');
const [A,Z]=['テスト設備A','テスト設備B'];
const WHY='試験: いまは読めません';

run('test_mmloadfail: 読めなかったマスタから、もう一度読める（§9.927）',async({page,rec,B,W,idle,errs})=>{
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 await page.evaluate(()=>document.getElementById('openMasterManager')?.click());
 if(!await page.$('[data-master="opItem"]'))await page.evaluate(()=>[...document.querySelectorAll('aside button')].find(b=>/マスタ管理/.test(b.textContent)).click());
 await page.waitForSelector('[data-master="opItem"]');await idle();
 /* 読めなくても盤が出る物（設備マスタは選択欄の材料）と、裏で回っている問い合わせは失敗させない。 */
 const OTHER=/equipment-master|access-mode|heartbeat|news|mirror|build|progress/;
 let bad='',hit=0;
 await page.route('**/api/**',r=>{
  const u=decodeURIComponent(r.request().url());
  if(bad&&r.request().method()==='GET'&&u.includes(bad)&&!OTHER.test(u)){hit++;return r.fulfill({status:500,contentType:'application/json',body:JSON.stringify({error:WHY})}).catch(()=>{})}
  return r.continue().catch(()=>{});
 });
 const go=k=>page.evaluate(k=>document.querySelector(`[data-master="${k}"]`).click(),k);
 const look=()=>page.evaluate(()=>{const p=document.getElementById('masterMaintPanel'),t=[...p.querySelectorAll('.mm-empty.error')];
  return {字:t.map(e=>e.textContent.replace(/\s+/g,' ').trim()).join('｜'),数:p.querySelectorAll('[data-mm-again]').length,
   札:[...p.querySelectorAll('.mm-scopebar [data-mm-scope]')].map(b=>(b.classList.contains('is-on')?'◆':'')+b.dataset.mmScope).join()}});
 const again=()=>page.click('#masterMaintPanel [data-mm-again]');
 const back=ms=>W.until(page,()=>!document.querySelector('#masterMaintPanel .mm-empty.error')&&[...document.querySelectorAll('#masterMaintList,#masterMaintForm')].some(e=>e.textContent.trim())&&!document.querySelector('#masterMaintPanel .mm-loading:not([hidden])'),null,{ms,what:'読み直した画面が出る'});
 const keys=await page.evaluate(()=>[...document.querySelectorAll('[data-master]')].map(b=>({key:b.dataset.master,name:WL.mm.MASTER_DEFS.find(d=>d.key===b.dataset.master).label})));

 const dumb=[],stuck=[];let n=0;
 for(const {key,name} of keys){
  bad='/api/';hit=0;await go(key);await idle();
  if(!hit)continue;                                   // 設備マスタは失敗させていない
  n++;
  const s=await look();
  /* 帳票レイアウトは紙の側の断り（組み換えない理由）をそのまま言う。 */
  if(!((s.字.includes(WHY)||key==='reportLayout'&&/読めないため/.test(s.字))&&s.字.includes(name)&&s.数===1))dumb.push(`${key}: ${JSON.stringify(s)}`);
  bad='';
  if(s.数){await again();await idle();await back(8000);if((await look()).数)stuck.push(key)}else stuck.push(key);
 }
 rec(`どの画面も、画面の名前・理由・「もう一度読む」を1か所で言う（${n}画面）`,n>=25&&!dumb.length,dumb.slice(0,4).join(' / '));
 rec('「もう一度読む」を押すと、その画面が出る',!stuck.length,stuck.join());

 const lost=[],held=[],left=[];
 for(const key of ['opItem','recordLayout','loadFactor','bladesetStandard','bladesetBlade','bladesetSpacer','bladesetRing','bladesetFinger','bladesetHold','bladesetPick']){
  await go(key);await idle();
  const sel=key==='recordLayout';
  const pick=v=>sel?page.selectOption('#rlEqPick',v):page.click(`#masterMaintList [data-mm-scope="${v}"]`);
  await pick(A);await idle();
  bad='equipment='+Z;await pick(Z);await idle();
  const s=await look();
  const head=await page.evaluate(()=>[...document.querySelectorAll('#masterMaintActs button,#masterMaintState:not([hidden])')].map(e=>e.textContent.trim()).join());
  if(head)left.push(`${key}: ${head}`);
  if(!(s.札.includes('◆'+Z)&&s.札.includes(A)))lost.push(`${key}: ${s.札||'札なし'}`);
  else{
   await page.click(`#masterMaintList [data-mm-scope="${A}"]`);await idle();await back(8000);
   const now=await page.evaluate(()=>document.querySelector('#masterMaintList .mm-scopebar .is-on')?.dataset.mmScope||document.getElementById('rlEqPick')?.value);
   if(now!==A)held.push(`${key}: ${now}`);
  }
  bad='';
 }
 rec('設備ごとの盤は、読めなかった設備を札が言う',!lost.length,lost.join(' / '));
 rec('読めなかった設備から、ほかの設備へ移れる',!lost.length&&!held.length,held.join(' / '));
 rec('読めていない設備の頭に、前の設備の状態と「＋ 追加」を残さない',!left.length,left.join(' / '));
 if(process.env.WAVELOG_SHOT){bad='equipment='+Z;await go('opItem');await idle();await page.click(`#masterMaintList [data-mm-scope="${Z}"]`);await idle();await page.screenshot({path:process.env.WAVELOG_SHOT});bad=''}
 rec('エラーが出ない',!errs.length,errs.join(' / '));
});
