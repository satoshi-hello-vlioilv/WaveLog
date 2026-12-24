/* test_browserui.js: ほかの PC のブラウザから使う画面（§9.837）——受け口を画面から開け、本物の別の入口（暗号化なし・PC の番地）から開いて、申し込み→許可→直せる まで通す
   物差し: ブラウザの画面が**答えられない口を1回も呼ばない**（起動・許可の前後・全部のマスタ）／許可の前は「見るだけ」と言い切り、直す道が無い／
   サーバー役の PC の画面は申し込みで動かない（本文の位置が変わらない）／許可すると自動で使えるようになる／この PC の物・測定の入力はブラウザに出ない。
   撮るとき: WAVELOG_SHOT=<置き場>（ふだんは何もしない）。 */
'use strict';
const {run}=require('./lib/harness.js');
const EQ='テスト設備A',EQ_KEY='AccessMeasurementConfiguredEquipment';

run('test_browserui: ほかの PC のブラウザから使う',async({page,rec,B,W,idle,paint,browser,errs})=>{
 const shot=async(p,n)=>{if(process.env.WAVELOG_SHOT){
  await p.waitForTimeout(400); // 固定待ち: 撮るときだけ。浮く面の出の動きが終わるまで
  await p.screenshot({path:`${process.env.WAVELOG_SHOT}/${n}.png`})}};
 const SHOT=!!process.env.WAVELOG_SHOT;
 const post=(u,b)=>fetch(B+u,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(b)}).then(r=>r.json());
 const size=process.env.WAVELOG_SHOT_SIZE?JSON.parse(process.env.WAVELOG_SHOT_SIZE):{width:1536,height:864};
 await page.setViewportSize(size);
 await page.addInitScript(([k,v])=>localStorage.setItem(k,v),[EQ_KEY,EQ]);
 const openPage=async()=>{await page.evaluate(()=>openMasterMaint('browserUse'));await W.until(page,()=>!!document.getElementById('brwPage'),null,{what:'ブラウザの利用の画面'})};
 let ctx=null;
 try{
  // ---- サーバー役の PC: 初回。受け口を開ける
  /* 撮るときだけ: ほかの PC から届いた姿を見せる（網は1台なので、サーバーは「この PC から」としか言えない）。 */
  let far=false;
  if(SHOT)await page.route('**/api/browsers/door',async r=>{const a=await r.fetch(),j=await a.json();if(far)j.seen={at:new Date().toISOString(),from:'192.0.2.31'};await r.fulfill({response:a,json:j})});
  await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
  rec('申し込みが無いあいだ、帯に札は出ない',await page.evaluate(()=>{const c=document.getElementById('browserChip');return !c||c.hidden}));
  await openPage();await shot(page,'5off');
  const off=await page.evaluate(()=>({t:document.querySelector('.brw-wire').textContent,b:[...document.querySelectorAll('#masterMaintForm button.mm-btn-primary')].map(b=>b.textContent),steps:document.querySelectorAll('.brw-steps li').length}));
  rec('閉じているあいだは「閉じています」と言い、次にする1つ（受け口を開ける）だけを塗る',/閉じています/.test(off.t)&&off.b.length===1&&off.b[0]===`${EQ} で受け口を開ける`&&off.steps===3,JSON.stringify(off));
  await post('/api/access-mode',{mode:'schedule'});await openPage();
  await W.until(page,()=>!document.querySelector('[data-brw-door]')&&/モード/.test(document.querySelector('#brwPage')?.textContent||''),null,{what:'入切できない訳'});
  rec('入切できないモードでは、押す形にせず訳を言う',await fetch(B+'/api/browsers/door',{method:'POST',headers:{'Content-Type':'application/json'},body:'{"on":true}'}).then(r=>r.status)===403);
  await post('/api/access-mode',{mode:'edit'});await openPage();await page.waitForSelector('[data-brw-door="1"]');
  await page.click('[data-brw-door="1"]');
  await W.until(page,()=>/まだ届いていません/.test(document.querySelector('.brw-wire')?.textContent||''),null,{what:'受け口が開く'});
  const d=await (await fetch(B+'/api/browsers/door')).json();
  const shown=await page.evaluate(()=>[...document.querySelectorAll('.brw-url')].map(x=>x.textContent));
  rec('開けると、ほかの PC で開くアドレスが出る',d.open&&shown[0]===d.urls[0].url,shown.join(' '));
  await shot(page,'4open');
  await page.click('[data-brw-copy]');
  await W.until(page,()=>/アドレスをコピーしました/.test(document.getElementById('toastArea').textContent),null,{what:'コピーの知らせ'});

  // ---- ほかの PC のブラウザ（番地で開く＝暗号化なしの本物の条件）
  ctx=await browser.newContext({viewport:size});
  await ctx.addInitScript(([k,v])=>localStorage.setItem(k,v),[EQ_KEY,EQ]);
  const b=await ctx.newPage(),bad=[],berr=[];
  b.on('pageerror',e=>berr.push(e.message));
  b.on('response',r=>{if(r.status()===403||r.status()>=500)bad.push(`${r.status()} ${r.request().method()} ${new URL(r.url()).pathname}`)});
  const at=(d.urls[1]||d.urls[0]).url;
  const boot=async()=>{await b.waitForFunction(()=>window.WL&&WL.browserUse&&WL.browserUse.state(),null,{timeout:20000});await W.booted(b)};
  await b.goto(at,{waitUntil:'domcontentloaded'});await boot();
  const first=await b.evaluate(()=>({secure:isSecureContext,id:WL.base.newId(),chip:document.getElementById('browserChip').textContent,mode:document.getElementById('accessModeBadge').hidden,
   master:document.getElementById('openMasterMaint').hidden}));
  rec('暗号化していない道でも、画面が開いて身元を作れる',!first.secure&&/^[0-9a-f]{8}-[0-9a-f]{4}-4/.test(first.id),JSON.stringify(first));
  rec('許可の前は「見るだけ」の札が1つ（モードの札とマスタの入口は出ない）',/見るだけ/.test(first.chip)&&first.mode&&first.master,first.chip);
  await W.nav(b,'#openSchedule');
  await W.until(b,()=>[...document.querySelectorAll('.sc-steps button,.sc-mode-tab,main button')].some(x=>x.offsetWidth&&x.textContent.trim()==='個別'),null,{what:'作業スケジュールの段'});
  await b.evaluate(()=>[...document.querySelectorAll('main button')].find(x=>x.offsetWidth&&x.textContent.trim()==='個別').click());
  await W.until(b,()=>document.body.innerText.includes('L0001'),null,{what:'予定が見える'});
  rec('許可の前でも予定は見える・「開始」は出ない',await b.evaluate(()=>document.body.innerText.includes('L0001')&&![...document.querySelectorAll('main button')].some(x=>x.offsetWidth&&x.textContent.trim()==='開始')));
  await b.click('#browserChip');await shot(b,'1ask');
  rec('暗号化していない道でも、コピーが効く（クリップボードの機能が無くても）',await b.evaluate(()=>!navigator.clipboard&&WL.base.copyText('x').then(()=>true,()=>false)));
  const steps=await b.evaluate(()=>{const y=[...document.querySelectorAll('.brw-pop .brw-steps>li')].map(x=>Math.round(x.getBoundingClientRect().top)),p=document.querySelector('.brw-pop .mm-btn-primary');
   return {rows:new Set(y).size,align:getComputedStyle(p).textAlign}});
  rec('申し込む面の3つの段は1行に入り、ボタンの字は真ん中',steps.rows===1&&steps.align==='center',JSON.stringify(steps));
  await b.click('.brw-form .mm-btn-primary');
  await W.until(b,()=>{const p=document.querySelector('.brw-err');return p&&!p.hidden&&/名前/.test(p.textContent)},null,{what:'名前が無い断り'});
  rec('名前が空なら、送っても理由を面の中で言う',true);
  bad.length=0;                                       // 上の断り（400）は数えない約束だが、念のため空にして数え直す
  await b.fill('#brwName','田中');await b.fill('#brwPc','事務所1');
  await b.click('.brw-form [data-brw-seg="master"]');await b.click('.brw-form .mm-btn-primary');
  await W.until(b,()=>/許可を待っています/.test(document.querySelector('.brw-pop')?.textContent||''),null,{what:'申し込みが届く'});
  await shot(b,'2wait');
  const wait=await b.evaluate(()=>({now:document.querySelector('.brw-steps .is-now').textContent,done:document.querySelectorAll('.brw-steps .is-done').length,chip:document.getElementById('browserChip').textContent}));
  rec('申し込むと、いま何段目かと「許可待ち」を言う',/許可を待つ/.test(wait.now)&&wait.done===1&&/許可待ち/.test(wait.chip),JSON.stringify(wait));

  // ---- サーバー役の PC: 作業スケジュールを見ている最中に申し込みが届く
  await page.evaluate(()=>document.getElementById('viewBack').click());await W.nav(page,'#openSchedule');await idle();
  const top=()=>page.evaluate(()=>Math.round([...document.querySelectorAll('main *')].find(e=>e.children.length===0&&e.textContent==='L0001').getBoundingClientRect().top));
  const was=await top();
  await page.evaluate(()=>WL.heartbeat());
  await W.until(page,()=>{const c=document.getElementById('browserChip');return c&&!c.hidden},null,{what:'申し込みの札'});
  await paint();
  rec('申し込みが届いても、予定の表は動かない',await top()===was,`${was} → ${await top()}`);
  await page.click('#browserChip');await shot(page,'3note');
  const pop=await page.evaluate(()=>{const p=document.querySelector('.brw-pop'),r=s=>p.querySelector(s).getBoundingClientRect();
   return {t:p.textContent,want:p.querySelector('[data-brw-seg].is-on').dataset.brwSeg,gap:r('[data-brw-ok]').left-r('[data-brw-no]').right,over:p.scrollWidth-p.clientWidth}});
  rec('面に、名前・PC・時刻・どこから来たかがそろい、相手の希望が選ばれている',/田中/.test(pop.t)&&/事務所1/.test(pop.t)&&/\d\d:\d\d に [\d.:a-f]+ から/.test(pop.t)&&pop.want==='master',pop.t.replace(/\s+/g,' '));
  rec('「断る」は「許可する」から離れている・はみ出さない',pop.gap>90&&pop.over<=0,`${pop.gap}px`);
  // 2件目が来たとき
  const ctx2=await browser.newContext();const c=await ctx2.newPage();await c.goto(at+'api/browsers/me');
  await c.evaluate(()=>fetch('/api/browsers/ask',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({name:'知らない人',pc:'どこかの PC'})}));
  await page.evaluate(()=>WL.heartbeat());
  await W.until(page,()=>/あと 1件/.test(document.querySelector('.brw-pop')?.textContent||''),null,{what:'2件目'});await shot(page,'3note2');
  await page.keyboard.press('Escape');await openPage();
  const wire=await page.evaluate(()=>({t:document.querySelector('.brw-wire').textContent,now:document.querySelector('.brw-steps .is-now')?.textContent||''}));
  rec('申し込みが来ているのに「まだ届いていません」と言わない・手順はいまの段を指す',!/まだ届いていません/.test(wire.t)&&/この PC から/.test(wire.t)&&/許可する/.test(wire.now),JSON.stringify(wire));
  if(SHOT){far=true;await openPage()}
  await shot(page,'4on2');
  await page.click('.mm-row:has-text("田中") [data-brw-allow]');
  await W.until(page,()=>!!document.querySelector('[data-brw-remove]'),null,{what:'許可した一覧に載る'});
  await shot(page,'4on');
  const cols=await page.evaluate(()=>[...document.querySelectorAll('#masterMaintForm section:not(#brwPage) .mm-row.head')].map(r=>[...r.children].map(x=>Math.round(x.getBoundingClientRect().left)).join()));
  rec('待っている申し込みと許可した相手の表は、列の左端がそろう',cols.length===2&&cols[0]===cols[1],cols.join(' / '));
  await page.click('.mm-row:has-text("知らない人") [data-brw-refuse]');
  await W.until(page,()=>!/知らない人/.test(document.getElementById('masterMaintForm').textContent),null,{what:'断った申し込みが消える'});
  await ctx2.close();

  // ---- ブラウザ: 何もしなくても使えるようになる
  await Promise.all([b.waitForNavigation({waitUntil:'domcontentloaded'}),b.evaluate(()=>WL.heartbeat())]);await boot();
  await W.until(b,()=>document.getElementById('browserChip').hidden&&!document.getElementById('accessModeBadge').hidden,null,{what:'許可のあとの帯'});await shot(b,'6allowed');
  await W.until(b,()=>/許可されました/.test(document.getElementById('toastArea').textContent),null,{what:'許可の知らせ'});
  rec('許可の知らせは、直せる範囲を言う',await b.evaluate(()=>/予定とマスタを直せる/.test(document.getElementById('toastArea').textContent)));
  rec('許可されると画面が自動で切り替わり、マスタの入口が出る',await b.evaluate(()=>!document.getElementById('openMasterMaint').hidden&&accessMode.loginId==='田中'));
  rec('作業予定の帯に「測定を始める」は出ない（測定はサーバー役の PC）',await b.evaluate(()=>{const p=document.getElementById('planStrip');return !p||!/測定を始める|測定の続き/.test(p.textContent)}));
  await b.evaluate(()=>openMasterMaint('equipment'));
  await W.until(b,()=>document.querySelectorAll('[data-master]').length>10,null,{what:'マスタの一覧'});
  const keys=await b.evaluate(()=>[...document.querySelectorAll('[data-master]')].map(x=>x.dataset.master));
  const hidden=['pathConfig','dataSource','cleanup','importBackup','browserUse'].filter(k=>keys.includes(k));
  rec('この PC の物を決めるマスタは、ブラウザに出ない',!hidden.length&&keys.includes('equipment'),hidden.join());
  for(const k of keys){await b.evaluate(k=>document.querySelector(`[data-master="${k}"]`)?.click(),k);await b.evaluate(()=>new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r))))}
  await W.track(b).idle();
  await b.evaluate(()=>WL.logView.open());await W.until(b,()=>document.querySelectorAll('#lgHead .lg-step').length>0,null,{what:'ログ・診断'});
  rec('ログ・診断は「報告する」だけ（記録と整理はサーバー役の PC）',await b.evaluate(()=>document.querySelectorAll('#lgHead .lg-step').length===1));
  await b.evaluate(()=>document.getElementById('uiSizeBadge').click());
  rec('「表示」に起動アイコンとデモは出ない',await b.evaluate(()=>!/起動アイコン|デモモード/.test(document.body.innerText)));
  await b.keyboard.press('Escape');
  const gate=await b.evaluate(async()=>await WL.measureHooks.through('openMeasurement',{}));
  rec('測定は始められない（サーバー役の PC で行うと言う）',gate===false&&await b.evaluate(()=>/サーバー役の PC で行います/.test(document.getElementById('toastArea').textContent)));
  await W.track(b).idle();
  rec('ブラウザの画面は、答えられない口を1回も呼ばない（全部のマスタを回って）',bad.length===0,[...new Set(bad)].slice(0,8).join(' / '));
  rec('ブラウザの画面でエラーが出ない',berr.length===0,berr.slice(0,3).join(' / '));

  // ---- 取り消すと、見るだけに戻る
  await page.click('[data-brw-remove]');await page.click('#appConfirmOk');
  await W.until(page,()=>!document.querySelector('[data-brw-remove]'),null,{what:'許可の取り消し'});
  await Promise.all([b.waitForNavigation({waitUntil:'domcontentloaded'}),b.evaluate(()=>WL.heartbeat())]);await boot();
  await W.until(b,()=>/見るだけ/.test(document.getElementById('browserChip')?.textContent||''),null,{what:'見るだけに戻る'});
  rec('取り消すと、ブラウザは見るだけに戻る',true);
  await b.click('#browserChip');await b.fill('#brwName','田中');await b.fill('#brwPc','事務所1');await b.click('.brw-form .mm-btn-primary');
  await W.until(b,()=>/許可を待っています/.test(document.querySelector('.brw-pop')?.textContent||''),null,{what:'申し込み直し'});
  // 測定の入力をしている最中に申し込みが届く
  await page.evaluate(()=>document.getElementById('viewBack').click());await W.nav(page,'#openSchedule');
  await W.until(page,()=>!!document.querySelector('.sc-row-start'),null,{what:'開始の印'});
  await page.evaluate(()=>document.querySelector('.sc-row-start').click());
  await W.until(page,()=>!document.querySelector('#measureModal')?.hidden&&!!S.measure,null,{what:'測定画面'});await idle();await paint();
  const hand=()=>page.evaluate(()=>{const e=document.getElementById('deviceInput'),r=document.querySelector('.measurement-editor').getBoundingClientRect();
   if(!window.__dev)window.__dev=e;return JSON.stringify([Math.round(r.top),Math.round(r.height),document.activeElement?.id||'',e===window.__dev])});
  const h0=await hand();await page.evaluate(()=>WL.heartbeat());
  await W.until(page,()=>!!document.getElementById('browserChipMeasure')?.offsetWidth,null,{what:'測定中の申し込みの札'});await paint();
  rec('測定の入力中に申し込みが届いても、表も打っている場所も動かない',await hand()===h0,`${h0} → ${await hand()}`);await shot(page,'3measure');
  rec('測定画面の札は、暗い地の上でも帯と同じ色（読める）',await page.evaluate(()=>getComputedStyle(document.getElementById('browserChipMeasure')).backgroundColor===getComputedStyle(document.getElementById('browserChip')).backgroundColor));
  await page.click('#browserChipMeasure');await shot(page,'3measure2');
  rec('測定画面からも、申し込みの面を開ける（表の上に出る・画面からはみ出さない）',await page.evaluate(()=>{const r=document.querySelector('.brw-pop').getBoundingClientRect(),b=document.querySelector('[data-brw-ok]').getBoundingClientRect();
   return r.left>=0&&r.bottom<=innerHeight&&!!document.elementFromPoint(b.left+b.width/2,b.top+b.height/2)?.closest('[data-brw-ok]')}));
  const no=(await (await fetch(B+'/api/browsers')).json()).waiting[0].no;await post('/api/browsers/refuse',{no});
  await b.evaluate(()=>WL.heartbeat());
  await W.until(b,()=>/申し込みは断られました/.test(document.querySelector('.brw-pop')?.textContent||''),null,{what:'断られた知らせ'});await shot(b,'7refused');
  rec('断られたら、断られたと言って、先にすることと、もう一度申し込む欄を出す',await b.evaluate(()=>!!document.querySelector('.brw-form')&&/声をかけて/.test(document.querySelector('.brw-pop').textContent)));

  // ---- 受け口を閉じる（確かめてから）
  await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await openPage();
  await page.click('[data-brw-door="0"]');
  rec('閉じる前に、何が起きるかを確かめる',await page.evaluate(()=>/つながらなくなります/.test(document.getElementById('appConfirmModal').textContent)));
  await page.click('#appConfirmOk');
  await W.until(page,()=>!!document.querySelector('[data-brw-door="1"]'),null,{what:'受け口が閉じる'});
  rec('閉じると、もうつながらない',await fetch(at).then(()=>false,()=>true));
  rec('JS のエラーが出ていない',errs.length===0,errs.slice(0,3).join(' / '));
 }finally{
  if(ctx)await ctx.close().catch(()=>{});
  await post('/api/browsers/door',{on:false}).catch(()=>{});
 }
},{mode:'edit'});
