/* test_demoui.js: デモモードの帯と「表示」の入口（§9.738）
   物差し: デモ中は全幅の帯が出て画面を押し出さない（帯の下端＝本体の上端・本体の下端が窓の中）／デモでなければ帯は無い／
   「表示」に入口が出る条件（入れる端末か、デモ中）／帯のボタンは POST /api/demo {on:false}。
   サーバーの答え（GET /api/demo）は差し替えて、役割に依らず見え方だけを見る。 */
'use strict';
const {run}=require('./lib/harness.js');

async function boot(page,B,W,idle,state){
 const posts=[];
 await page.route('**/api/demo',async route=>{
  const rq=route.request();
  if(rq.method()==='POST'){posts.push(JSON.parse(rq.postData()||'{}'));return route.fulfill({json:{...state,active:false,restartNeeded:true}})}
  return route.fulfill({json:state});
 });
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});
 await W.booted(page);await idle();
 await W.until(page,()=>WL.demoMode&&WL.demoMode.state()!==null,null,{ms:10000,what:'デモの状態が届く'});
 return posts;
}

run('test_demoui: デモモードの帯と入口',async({page,rec,B,W,idle})=>{
 let posts=await boot(page,B,W,idle,{active:true,canUse:false,role:'一般ユーザー'});
 const g=await page.evaluate(()=>{
  const b=document.getElementById('demoBanner'),r=b.getBoundingClientRect(),l=document.querySelector('.layout').getBoundingClientRect();
  return {shown:!b.hidden&&r.height>0,isDemo:document.body.classList.contains('is-demo'),w:r.width,vw:innerWidth,bottom:r.bottom,layoutTop:l.top,layoutBottom:l.bottom,vh:innerHeight,
   text:b.textContent,chip:!!document.getElementById('demoChip')};
 });
 rec('デモ中は帯が出る（全幅）',g.shown&&g.isDemo&&Math.abs(g.w-g.vw)<2,`幅${g.w}/${g.vw}`);
 rec('帯は文字で言い切る（色だけにしない）',/デモモード/.test(g.text)&&/書き込みません/.test(g.text)&&/実データに戻る/.test(g.text));
 rec('帯は本体を覆わない（本体の上端＝帯の下端）',Math.abs(g.layoutTop-g.bottom)<2,`帯下端${g.bottom} 本体上端${g.layoutTop}`);
 rec('本体の下端は窓の中（帯のぶん押し出して切れない）',g.layoutBottom<=g.vh+1,`${g.layoutBottom}/${g.vh}`);
 rec('同じ情報を2箇所に出さない（チップを持たない）',g.chip===false);
 /* 表示の入口: デモ中は一般ユーザーでも「終わる」が見える */
 await page.click('#uiSizeBadge');
 await page.waitForSelector('#uiSizeMenu [data-demo-leave]',{timeout:8000});
 rec('「表示」にデモを終わる入口がある',true);
 await page.keyboard.press('Escape');
 await page.click('#demoBanner [data-demo-leave]');
 await W.poll(async()=>posts.length,n=>n>=1,8000);
 rec('帯のボタンは POST /api/demo {on:false}',posts.length>=1&&posts[0].on===false,JSON.stringify(posts));
},{mode:'edit',start:'dashboard',viewport:{width:1728,height:1152}});

run('test_demoui: デモでなければ帯は無い・入れる端末だけ入口',async({page,rec,B,W,idle})=>{
 const posts=await boot(page,B,W,idle,{active:false,canUse:true,role:'開発者'});
 rec('デモでなければ帯は出ない',await page.evaluate(()=>{const b=document.getElementById('demoBanner');return b.hidden||b.getBoundingClientRect().height===0}));
 await page.click('#uiSizeBadge');
 await page.waitForSelector('#uiSizeMenu [data-demo-enter]',{timeout:8000});
 rec('入れる端末は「表示」から入れる',true);
 /* 実データの写しで入る（§9.760）: 実データのほうが先（おすすめ）・仮データも残る・押すと source:'real' で POST */
 const order=await page.evaluate(()=>{const a=[...document.querySelectorAll('#uiSizeMenu .demo-actions .demo-btn')].map(b=>b.dataset.demoEnterReal!==undefined?'real':b.dataset.demoEnter!==undefined?'sample':'?');return a.join(',')});
 rec('入口は「実データを取り込んで入る」が先・仮データでも入れる',order==='real,sample',order);
 await page.click('#uiSizeMenu [data-demo-enter-real]');
 await W.poll(async()=>posts.length,n=>n>=1,8000);
 rec('実データで入る押下は POST /api/demo {on:true, source:"real"}',posts[0].on===true&&posts[0].source==='real',JSON.stringify(posts));
 await page.keyboard.press('Escape');
 await page.unroute('**/api/demo');
 await page.route('**/api/demo',r=>r.fulfill({json:{active:false,canUse:false,role:'一般ユーザー'}}));
 await page.reload({waitUntil:'domcontentloaded'});
 await W.booted(page);await idle();
 await W.until(page,()=>WL.demoMode&&WL.demoMode.state()!==null,null,{ms:10000,what:'状態が届く'});
 await page.click('#uiSizeBadge');
 await page.waitForSelector('#uiSizeMenu',{timeout:8000});
 rec('入れない端末には入口が出ない',await page.evaluate(()=>!document.querySelector('#uiSizeMenu [data-demo-enter]')&&!/デモモード/.test(document.getElementById('uiSizeMenu').textContent)));
},{mode:'edit',start:'dashboard',viewport:{width:1728,height:1152}});
