/* test_listmiss.js: 一覧の読み直しに失敗したら、そう言う（§9.914）。
   前は、検索・条件・ページ送りで読めなくても何も言わず前の行が残り、条件に合う行だと読まれた。
   ① 理由ともう一度読む手を表の場所に出し、前の行は残さない ② 押すと、いまの条件で読める
   ③ 人が頼んでいない読み直し（元データが新しくなった）の失敗では、出ている行を消さない */
'use strict';
const {run}=require('./lib/harness.js');
run('test_listmiss: 一覧の読み直しの失敗（§9.914）',async({page,rec,B,W,idle})=>{
 const errors=[];page.on('pageerror',e=>errors.push(e.message));
 await page.addInitScript(()=>{localStorage.setItem('AccessMeasurementConfiguredEquipment','テスト設備A');localStorage.setItem('AccessMeasurementUserId','tester')});
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 const now=()=>page.evaluate(()=>({rows:document.querySelectorAll('#grid tbody tr').length,err:document.querySelector('#grid .load-error')?.textContent||'',bar:document.querySelector('#listToolbar').innerText.replace(/\s+/g,' ')}));
 const failed=what=>W.until(page,()=>!!document.querySelector('#grid .load-error'),null,{ms:10000,what});
 const read=what=>W.until(page,()=>!document.querySelector('#grid .load-error')&&document.querySelectorAll('#grid tbody tr').length>0,null,{ms:10000,what});
 const type=t=>page.fill('#search',t);
 const no=r=>r.fulfill({status:500,contentType:'application/json',body:JSON.stringify({error:'試験: 読めません: database is locked'})});
 const a=await now();
 rec('前提: 一覧が出ている',a.rows>1&&!a.err,`${a.rows}行`);

 await page.route('**/api/table?**',no);
 await type('L0003');await failed('検索の失敗');
 const b=await now();
 rec('検索で読めなければ、理由と次の一手を言い、前の行も前の件数も残さない',b.rows===0&&!/2,003|1,000/.test(b.bar)&&/一覧を読めませんでした/.test(b.err)&&/番が空きませんでした/.test(b.err)&&/もう一度読む/.test(b.err),JSON.stringify(b));
 if(process.env.WAVELOG_SHOT)await page.screenshot({path:process.env.WAVELOG_SHOT+'/listmiss.png'});
 await page.unroute('**/api/table?**',no);
 await page.click('#grid [data-list-again]');await read('もう一度読む');await idle();
 const c=await now();
 rec('「もう一度読む」で、いまの検索のまま読める',c.rows>0&&c.rows<a.rows&&!c.err,`${a.rows}→${c.rows}行`);

 await type('');await idle();await read('検索を外した');
 await page.route('**/api/table?**',no);
 await page.click('#next');await failed('次のページの失敗');
 rec('次のページを読めないときも言う',/一覧を読めませんでした/.test((await now()).err),'');
 await page.unroute('**/api/table?**',no);
 await page.click('#grid [data-list-again]');await read('次のページ');await idle();
 rec('「もう一度読む」で、次のページが出る',/1,001/.test((await now()).bar),(await now()).bar.slice(-60));

 /* 元データが新しくなったと聞いた周回（20秒ごと）で読めなくても、出ている行は残す。 */
 await page.route('**/api/table?**',no);
 let asked=0;
 await page.route('**/api/db-mirror/source?**',async r=>{const x=await r.fetch(),j=await x.json();asked++;if(j.source)j.source.copiedAt='2099-01-01 00:00:00';return r.fulfill({response:x,json:j})});
 const shown=await now();
 const tried=page.waitForResponse(r=>/\/api\/table\?/.test(r.url())&&r.status()===500,{timeout:45000}).then(()=>true,()=>false);
 const did=await tried;await idle();
 const d=await now();
 rec('頼んでいない読み直しの失敗では、出ている行を消さない',did&&asked>0&&d.rows===shown.rows&&!d.err,JSON.stringify({did,asked,rows:d.rows,err:d.err}));
 rec('受け取られない失敗（pageerror）を残さない',!errors.length,errors.slice(0,2).join(' / '));
},{viewport:{width:1728,height:1152}});
