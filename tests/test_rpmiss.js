/* test_rpmiss.js: 紙の配置を読めないとき、黙って既定の配置で出さない・刷らない（§9.929）
   ============================================================
   測定帳票の紙は設備ごとの配置（列レイアウトマスタ）と自作の塊（帳票ブロックマスタ）で組む。1回読めないだけで既定の配置に
   変わり、外したブロックが載り、足したブロックが抜ける。前は7秒で消える知らせだけで、読めるようになっても戻らず、
   「印刷」も「選択した帳票を印刷」も何も言わずに既定の配置で刷っていた。

   物差し: 配置の口／塊の口をそれぞれ断り、
    1. 画面が言い続ける（題のとなり）  2. 刷る前に聞く・やめれば刷らない  3. 進めれば刷れる（1枚・まとめて）
    4. 読めるようになったら自分でいつもの配置に戻り、言うのをやめ、聞かずに刷れる
   ============================================================ */
'use strict';
const {run,seedRecord}=require('./lib/harness.js');
const EQ='テスト設備A',OFF='基本情報';
run('test_rpmiss: 紙の配置を読めないとき、黙って刷らない（§9.929）', async ({page,rec,B,W,idle})=>{
 const id=await seedRecord({lotNo:'RM1'});
 const PATHS=[['配置','**/api/column-layout-master?target=report*'],['自作の塊','**/api/report-block-master?equipment=*']];
 const refuse=r=>r.fulfill({status:500,contentType:'application/json',body:'{"error":"試し: 読めません"}'});
 const see=()=>page.evaluate(OFF=>{const el=document.getElementById('rpUnreadHint');
  return {word:el?el.textContent:'',off:!!document.querySelector(`#reportContent [data-rp-block="${OFF}"]`)}},OFF);
 const ask=()=>page.evaluate(()=>{const m=document.getElementById('appConfirmModal');
  return !!m&&!m.hidden&&m.innerText.includes('いつもの配置で刷れません')?m.innerText.replace(/\s+/g,' '):''});
 const open=async()=>{
  await page.reload({waitUntil:'domcontentloaded'});await W.booted(page);await idle();
  /* 刷る書類の`print()`を受けて、載っている塊を控える（本物の窓は出さない）。 */
  await page.evaluate(()=>{window.__sheets=[];
   setInterval(()=>{const f=document.getElementById('rpPrintFrame'),w=f&&f.contentWindow;if(!w||w.__seen)return;
    w.__seen=true;w.print=()=>window.__sheets.push([...w.document.querySelectorAll('[data-rp-block]')].map(b=>b.dataset.rpBlock))},10)});
  await page.evaluate(()=>WL.records.openRecordsSafe('編集中'));
  await W.openRecordReport(page,{has:'RM1'});await W.paper(page);
 };
 const printed=()=>W.until(page,()=>window.__sheets.length>0,null,{ms:15000,what:'刷る書類が組み上がる'});
 /* 刷ろうとした結果＝聞く窓が出るか、刷る書類が組み上がるか。 */
 const tried=()=>W.until(page,()=>{const m=document.getElementById('appConfirmModal');
  return (!!m&&!m.hidden)||window.__sheets.length>0},null,{ms:15000,what:'聞く窓か、刷る書類が出る'});
 const clear=()=>page.evaluate(()=>{window.__sheets=[]});
 try{
  await page.goto(B+'/',{waitUntil:'domcontentloaded'});
  await page.evaluate(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
  await open();
  await page.evaluate(async([EQ,OFF])=>{const t='report:'+EQ,l=await WL.columnLayout.load(t);
   await WL.columnLayout.save(t,{...l,hidden:[OFF]})},[EQ,OFF]);
  await open();
  const usual=await see();
  rec('0. 前提: 読めているときは、外したブロックが紙に無く、何も言わない',!usual.off&&!usual.word,JSON.stringify(usual));

  for(const [name,path] of PATHS){
   await page.route(path,refuse);
   await open();
   const bad=await see();
   rec(`1. ${name}を読めないことを、題のとなりで言い続ける`,/いつもの配置ではありません/.test(bad.word),JSON.stringify(bad));
   await page.click('#reportPrint');await tried();
   const said=await ask();
   rec(`2. ${name}を読めないまま刷ろうとすると、設備を言って聞く`,said.includes(EQ),said.slice(0,120)||'聞かずに刷った');
   if(said){await page.click('#appConfirmCancel');await W.settle(page)}
   rec(`2. ${name}: やめれば刷らない`,await page.evaluate(()=>!window.__sheets.length));
   if(name==='配置'){
    await clear();await page.click('#reportPrint');await tried();
    if(await ask())await page.click('#appConfirmOk');
    await printed();
    rec('3. 進めれば1枚刷れる',await page.evaluate(()=>window.__sheets[0].length>0));
    await clear();await page.evaluate(id=>{WL.report.bulkPrint([id])},id);await tried();
    const bulk=await ask();
    rec('3. 「選択した帳票を印刷」も刷る前に聞く',bulk.includes(EQ),bulk.slice(0,80)||'聞かずに刷った');
    if(bulk)await page.click('#appConfirmOk');
    await printed();
    rec('3. 進めればまとめて刷れる',await page.evaluate(()=>window.__sheets[0].length>0));
    /* まとめて刷る道は帳票を開き直すので、紙を出し直してから続ける。 */
    await page.evaluate(id=>window.openReportForRecord(id),id);await W.paper(page);
   }
   const asked=await see();
   await page.unroute(path);
   await W.until(page,OFF=>!document.getElementById('rpUnreadHint')&&!!document.querySelector('#reportContent:not([aria-busy]) .rp-blocks')
    &&!document.querySelector(`#reportContent [data-rp-block="${OFF}"]`),OFF,{ms:45000,what:'自分で読み直して、いつもの配置に戻る'});
   const back=await see();
   rec(`4. ${name}を読めるようになったら、触らなくてもいつもの配置に戻り、言うのをやめる`,!!asked.word&&!back.off&&!back.word,JSON.stringify(back));
   await clear();await page.click('#reportPrint');await tried();
   const again=await ask();if(!again)await printed();
   rec(`4. ${name}: 戻ったあとは聞かずに、いつもの配置で刷る`,!again&&await page.evaluate(OFF=>!window.__sheets[0].includes(OFF),OFF));
  }
 }finally{
  for(const [,path] of PATHS)await page.unroute(path).catch(()=>{});
 }
},{viewport:{width:1728,height:1152}});
