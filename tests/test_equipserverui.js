/* test_equipserverui.js: 設備ごとのサーバーを画面で使う（§9.839）——サーバー役の PC を2台（5029＝網のサーバー・5031＝この網が立てる）本物で立て、
   受け持つ設備を画面で決め、ブラウザで設備を選んで行き来する。
   物差し: 設備を選ぶ1回で、その設備のサーバーの画面の**同じ段**に着く（申し込み直さない・表示の設定も運ぶ）／受け持つ PC が止まっていれば見るだけ
   （直す道具が無く、訳と次の一手を言う）／動き出したら自動で移る／届かなくなっても本文は動かず、1押しで見続けられる／
   断られる口（403）を1回も呼ばない。撮るとき: WAVELOG_SHOT=<置き場>・WAVELOG_SHOT_SIZE={"width":..,"height":..}。 */
'use strict';
const {run,HOME}=require('./lib/harness.js');
const fs=require('fs'),path=require('path'),{spawn}=require('child_process'),{DatabaseSync}=require('node:sqlite');
const [EA,EB]=['テスト設備A','テスト設備B'],EQ_KEY='AccessMeasurementConfiguredEquipment';
const HOME2=HOME+'2',B2='http://127.0.0.1:5031',[PA,PB]=[5177,5178];
const json=(u,o)=>fetch(u,o).then(async r=>({code:r.status,v:await r.json().catch(()=>({}))}));
const post=(base,u,b)=>json(base+u,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(b)});

run('test_equipserverui: 設備ごとのサーバーを行き来する',async({page,rec,B,W,idle,browser,errs})=>{
 const size=process.env.WAVELOG_SHOT_SIZE?JSON.parse(process.env.WAVELOG_SHOT_SIZE):{width:1536,height:864};
 const shot=async(p,n)=>{if(process.env.WAVELOG_SHOT){
  await p.waitForTimeout(400); // 固定待ち: 撮るときだけ。浮く面の出の動きが終わるまで
  await p.screenshot({path:`${process.env.WAVELOG_SHOT}/${n}.png`})}};
 /* 2台目のサーバー役の PC。置き場は1台目の写し（共有の予定は同じ物を指す）。 */
 let second=null;
 const start2=async()=>{
  const serve=path.resolve(__dirname,'../desktop/target/debug/wavelog-serve');
  second=spawn(serve,['--port','5031','--static',path.join(HOME2,'static')],{env:{...process.env,LOCALAPPDATA:path.join(HOME2,'local')},stdio:'ignore'});
  await W.poll(()=>fetch(B2+'/__core/ping').catch(()=>null),r=>r&&r.ok,30000);
 };
 const stop2=async()=>{
  if(!second)return;
  const end=new Promise(r=>second.once('exit',r));
  await post(B2,'/api/shutdown',{}).catch(()=>{});                     // 窓を閉じたときと同じ片付け（目印へ「止まっている」と書く）
  const kill=setTimeout(()=>second.kill(),8000);await end;clearTimeout(kill);second=null;
 };
 /* 実際の2台はマスタを共有している（許可したブラウザの行は1つ）。ここでは PC の名前を分けるためにマスタを分けたので、その行だけ写す。 */
 const shareAllowed=()=>{const [from,to]=[HOME,HOME2].map(h=>new DatabaseSync(path.join(h,'db/master.sqlite3')));
  for(const T of ['アクセス権限マスタ','ブラウザ端末マスタ']){const r=from.prepare(`SELECT * FROM [${T}] ORDER BY rowid DESC LIMIT 1`).get(),k=Object.keys(r).filter(x=>x!=='ID');
   to.exec(from.prepare('SELECT sql FROM sqlite_master WHERE name=?').get(T).sql.replace(/^CREATE TABLE(?! IF)/i,'CREATE TABLE IF NOT EXISTS'));
   to.prepare(`INSERT INTO [${T}] (${k.map(x=>`[${x}]`)}) VALUES (${k.map(()=>'?')})`).run(...k.map(x=>r[x]))}
  from.close();to.close()};
 const open=async p=>{await p.evaluate(()=>openMasterMaint('browserUse'));await W.until(p,()=>!!document.getElementById('brwPage'),null,{what:'ブラウザの利用の画面'})};
 const row=(p,eq)=>p.evaluate(eq=>{const r=[...document.querySelectorAll('#brwPage .mm-row:not(.head)')].find(x=>x.children[0].textContent===eq);
  return r?{t:r.textContent.replace(/\s+/g,' '),me:r.classList.contains('is-me'),line:r.querySelector('.eqs-line').className,b:[...r.querySelectorAll('[data-brw-door]')].map(x=>x.textContent)}:null},eq);
 fs.rmSync(HOME2,{recursive:true,force:true});
 let ctx=null;
 try{
  fs.cpSync(HOME,HOME2,{recursive:true,verbatimSymlinks:true,filter:f=>!/\/(keep|local|server\.log)(\/|$)/.test(f.slice(HOME.length))});
  await start2();await post(B2,'/api/access-mode',{mode:'edit'});
  await post(B2,'/api/path-config-master',{pc_name:'SLIT2-PC'});await post(B,'/api/path-config-master',{pc_name:'SLIT1-PC'});
  // ---- サーバー役の PC: 使用設備を受け持つ
  await page.setViewportSize(size);
  await page.goto(B+'/',{waitUntil:'domcontentloaded'});await page.evaluate(([k,v])=>localStorage.setItem(k,v),[EQ_KEY,EA]);
  await page.reload({waitUntil:'domcontentloaded'});await W.booted(page);await idle();
  const got=await post(B2,'/api/browsers/door',{on:true,port:PB,equipment:EB});
  await post(B,'/api/browsers/door',{on:false});                        // ほかの PC の目印を読み直させる
  await open(page);await W.until(page,()=>/SLIT2-PC/.test(document.getElementById('brwPage').textContent),null,{what:'2台目の受け持ち'});
  await shot(page,'d1admin');
  await page.evaluate(v=>WL.equipment.set(v),EB);await open(page);await W.until(page,()=>/この PC の使用設備/.test(document.getElementById('brwPage').textContent),null,{what:'使用設備の印'});await shot(page,'d5taken');
  rec('使用設備を別の PC が受け持っていれば、することは無いと言い、ほかの設備を塗りで勧めない',await page.evaluate(()=>/することはありません/.test(document.getElementById('brwPage').textContent)&&!document.querySelector('#masterMaintForm .mm-btn-primary')));
  await page.evaluate(v=>WL.equipment.set(v),EA);await open(page);await W.until(page,()=>!!document.querySelector('#brwPage .is-me'),null,{what:'この PC の行'});
  const [a0,b0]=[await row(page,EA),await row(page,EB)];
  rec('開ける前: この PC の使用設備の行にだけ、塗りのボタンが1つ',a0.me&&a0.b[0]===`${EA} で受け口を開ける`&&await page.evaluate(()=>document.querySelectorAll('#masterMaintForm .mm-btn-primary').length===1),JSON.stringify(a0));
  rec('ほかの PC が受け持つ設備は、PC の名前・動いているか・アドレスを言い、押す物を出さない',got.code===200&&/SLIT2-PC/.test(b0.t)&&/動いています/.test(b0.t)&&/http:/.test(b0.t)&&!b0.b.length&&/is-ok/.test(b0.line),JSON.stringify(b0));
  const overs=()=>page.evaluate(()=>{const w=document.querySelector('#brwPage .mm-row').getBoundingClientRect();
   return [...document.querySelectorAll('#brwPage .mm-row>span')].filter(s=>{const r=s.getBoundingClientRect();return r.right>w.right+1||s.scrollWidth>s.clientWidth+1}).map(s=>s.textContent)});
  const over=await overs();
  rec('表の字は切れない・はみ出さない',!over.length,over.join(' / '));
  await page.click(`[data-brw-eq="${EA}"]`);
  await W.until(page,()=>/まだ届いていません/.test(document.getElementById('brwPage').textContent),null,{what:'受け口が開く'});
  /* この網は1台の中なので、受け口の番号だけを決め直す（画面は番号を聞かない）。 */
  await post(B,'/api/browsers/door',{on:true,port:PA,equipment:EA});await open(page);await shot(page,'d2open');
  const a1=await row(page,EA);
  rec('開けると、この PC の行がアドレスと「受け口を閉じる…」を持つ',a1.me&&/SLIT1-PC:5177/.test(a1.t)&&a1.b[0]==='受け口を閉じる…',JSON.stringify(a1));

  // ---- 事務所の PC のブラウザ
  const urls=(await json(B+'/api/browsers/door')).v.urls,at=urls[urls.length-1].url;
  ctx=await browser.newContext({viewport:size});const b=await ctx.newPage(),bad=[],berr=[];
  b.on('pageerror',e=>berr.push(e.message));b.on('response',r=>{if(r.status()===403||r.status()>=500)bad.push(`${r.status()} ${r.request().method()} ${r.url()}`)});
  const up=async()=>{await b.waitForFunction(()=>window.WL&&WL.equipServer&&WL.equipServer.list()&&accessMode.loginId,null,{timeout:20000});await W.booted(b)};
  await b.goto(at+'api/browsers/me');
  await b.evaluate(()=>fetch('/api/browsers/ask',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({name:'田中',pc:'事務所1'})}));
  await post(B,'/api/browsers/allow',{no:(await json(B+'/api/browsers')).v.waiting[0].no,level:'plan'});
  shareAllowed();
  await b.goto(at,{waitUntil:'domcontentloaded'});await up();
  await b.evaluate(()=>localStorage.setItem('MeasurementUiSizeV1','sm'));
  await b.evaluate(()=>fetch('/api/access-mode',{method:'POST',headers:{'Content-Type':'application/json'},body:'{"mode":"schedule"}'}).then(refreshAccessMode));
  await W.until(b,eq=>WL.equipment.get()===eq,EA,{what:'最初の設備'});
  rec('初めて開いたブラウザは、このサーバーが受け持つ設備から見せる',true);
  const plan=async(eq,watch)=>{await W.until(b,([eq,watch])=>document.body.classList.contains('sc-mode')&&WL.scheduleView.mode()==='single'&&WL.scheduleView.equipment()===eq
    &&document.getElementById('scServerChip').classList.contains('is-watch')===watch&&/L0\d\d\d/.test(document.getElementById('scTimeline').textContent),[eq,watch],{what:`${eq} の予定（${watch?'見るだけ':'直せる'}）`});await W.track(b).idle()};
  const tools=()=>b.evaluate(()=>['scStopModalBtn','scCommentBtn','scFrameBtn'].filter(i=>document.getElementById(i)?.offsetWidth).length+(document.querySelector('.plan-action-button')?.offsetWidth?10:0));
  await b.evaluate(()=>openScheduleView({mode:'single'}));await plan(EA,false);
  rec('受け持つ設備は直せる（追加の道具が出る・設備の札は普通の色）',await tools()%10===3,String(await tools()));
  rec('左メニューの印は「作業スケジュール」のまま（隣に仕掛の一覧を読んでも動かない）',await b.evaluate(()=>/作業スケジュール/.test(document.querySelector('aside .active')?.textContent||'')),await b.evaluate(()=>document.querySelector('aside .active')?.textContent));
  await b.click('#scServerChip');await W.until(b,()=>document.querySelectorAll('.eqs-row').length>=4,null,{what:'設備の面'});await shot(b,'a1pick');
  const pop=await b.evaluate(()=>{const p=document.querySelector('.eqs-pop'),r=p.getBoundingClientRect();
   return {rows:[...p.querySelectorAll('.eqs-row')].map(x=>x.textContent.replace(/\s+/g,' ')),cut:[...p.querySelectorAll('.eqs-row>*')].filter(x=>x.scrollWidth>x.clientWidth+1).length,in:r.right<=innerWidth&&r.bottom<=innerHeight}});
  rec('面は、設備ごとにサーバー役の PC とできることを言う（切れない・はみ出さない）',pop.rows.some(t=>/テスト設備B.*SLIT2-PC.*直せます/.test(t))&&pop.rows.some(t=>/サーバー未定.*直せます/.test(t))&&!pop.cut&&pop.in,JSON.stringify(pop));
  await Promise.all([b.waitForURL(u=>u.port===String(PB)&&u.pathname==='/',{timeout:20000}),b.click(`[data-eqs="${EB}"]`)]);await up();await plan(EB,false);
  rec('設備を選ぶ1回で、その設備のサーバーの同じ段（個別の予定）に着き、申し込み直さずに直せる',await tools()%10===3&&await b.evaluate(()=>accessMode.loginId==='田中'));
  rec('この端末の見え方の設定も運ばれる',await b.evaluate(()=>localStorage.getItem('MeasurementUiSizeV1')==='sm'&&!localStorage.getItem('WaveLogArrive')));
  await b.click('#scServerChip');await b.waitForSelector('.eqs-row');
  await Promise.all([b.waitForURL(u=>u.port===String(PA)&&u.pathname==='/',{timeout:20000}),b.click(`[data-eqs="${EA}"]`)]);await up();await plan(EA,false);
  rec('戻るのも同じ1回',true);

  // ---- 受け持つ PC が止まっている
  await stop2();
  await b.click('#scServerChip');await b.waitForSelector('.eqs-row');await b.click(`[data-eqs="${EB}"]`);await plan(EB,true);
  const was=await b.evaluate(()=>location.port);
  rec('止まっている設備は、ここで見るだけになる（予定は見える・直す道具は出ない・上の帯は出ない）',was===String(PA)&&await tools()===0&&await b.evaluate(()=>document.getElementById('connectionLost').hidden&&/見るだけ/.test(document.getElementById('scServerChip').textContent)));
  await b.click('#scServerChip');await b.waitForSelector('.eqs-why');await shot(b,'b1stop');
  rec('札を押すと、どの PC を開けば直せるかと、ほかの設備を言う',await b.evaluate(()=>/SLIT2-PC が止まっています/.test(document.querySelector('.eqs-why').textContent)&&/WaveLog を開く/.test(document.querySelector('.eqs-why').textContent)&&document.querySelectorAll('.eqs-row').length>=4));
  await b.keyboard.press('Escape');
  await W.until(b,()=>!document.querySelector('.eqs-pop'),null,{what:'Esc で面が閉じる'}); // 開いたままだと、手が空いていないと数えて移らない（§9.866）
  await start2();
  await W.poll(()=>json(B2+'/api/browsers/door'),r=>r.v.mine.serving,30000);
  await post(B,'/api/browsers/door',{on:true,port:PA,equipment:EA});       // 目印を読み直させる（ふだんは30秒ごと）
  /* 手が空いていないあいだと、作業スケジュールを見ていないあいだは移らない（§9.849）。移ろうとした回数を、口の手前で数える。 */
  let went=0;await b.route('**/api/servers/go',r=>{went++;return r.fulfill({json:{ok:true,here:true}})});
  const tries=async(on,off)=>{went=0;await b.evaluate(on);
   await b.evaluate(async()=>{const now=Date.now;Date.now=()=>now()+61000;document.activeElement?.blur();await WL.heartbeat();await new Promise(r=>setTimeout(r,300))}); // 前に試してから1分たったことにする
   const n=went;await b.evaluate(off);return n};
  const stay={
   '共通設定の窓':await tries(()=>{document.getElementById('appSettingsModal').hidden=false},()=>{document.getElementById('appSettingsModal').hidden=true}),
   '確かめの窓':await tries(()=>{confirmModal({title:'確かめ',body:'網'})},()=>document.getElementById('closeAppConfirm').click()),
   '開いているメニュー':await tries(()=>document.getElementById('uiSizeBadge').click(),()=>document.getElementById('uiSizeBadge').click()),
   '保存していない物':await tries(()=>WL.closeGuard.hold('test',()=>'書きかけ'),()=>WL.closeGuard.release('test')),
   'ダッシュボード':await tries(()=>document.getElementById('openDashboard').click(),()=>openScheduleView({mode:'single'}))};
  rec('手が空いていないあいだと、作業スケジュールを見ていないあいだは、勝手に移らない',!Object.values(stay).some(Boolean),JSON.stringify(stay));
  await plan(EB,true);
  went=0;await b.evaluate(async()=>{const now=Date.now;Date.now=()=>now()+61000;await openScheduleView({mode:'single'})});
  await W.poll(async()=>went,n=>n>0,5000);
  rec('作業スケジュールを開けば、次の合図を待たずに移ろうとする',went>0,String(went));
  await b.evaluate(()=>{const now=Date.now;Date.now=()=>now()+61000});await b.unroute('**/api/servers/go');
  await Promise.all([b.waitForURL(u=>u.port===String(PB)&&u.pathname==='/',{timeout:20000}),b.evaluate(()=>{document.activeElement?.blur();WL.heartbeat()})]);await up();await plan(EB,false);
  rec('受け持つ PC が動き出すと、何もしなくてもそちらへ移って直せる',await tools()%10===3);

  // ---- いまのサーバーに急に届かなくなる
  const top=()=>b.evaluate(()=>Math.round(document.getElementById('scTimeline').getBoundingClientRect().top));
  const t0=await top();await stop2();
  await b.evaluate(async()=>{await WL.heartbeat();await WL.heartbeat()});
  await W.until(b,()=>document.getElementById('scServerKeep').offsetWidth>0,null,{what:'届かない札'});await shot(b,'c1lost');
  const lost=await b.evaluate(()=>{const r=i=>document.getElementById(i).getBoundingClientRect(),n=document.querySelector('.sc-head-right').getBoundingClientRect();
   return {chip:document.getElementById('scServerChip').textContent,bar:document.getElementById('connectionLost').hidden,gap:Math.round(n.left-r('scServerKeep').right),pop:!!document.querySelector('.eqs-pop')}});
  rec('届かなくなっても、本文は動かず面も開かない。札が「届きません」、隣に「見るだけ続ける」',await top()===t0&&/届きません/.test(lost.chip)&&lost.bar&&!lost.pop&&lost.gap>=0&&await tools()===0,JSON.stringify(lost));
  await b.click('#scServerChip');await b.waitForSelector('.eqs-why');await shot(b,'c2lost');await b.keyboard.press('Escape');
  await Promise.all([b.waitForURL(u=>u.port===String(PA),{timeout:20000}),b.click('#scServerKeep')]);await up();await plan(EB,true);
  rec('1回押すと、動いているほかのサーバーで同じ設備の予定を見続けられる（番地に名前を残さない）',await b.evaluate(()=>location.search===''));
  rec('断られる口を1回も呼ばない',!bad.length,[...new Set(bad)].slice(0,5).join(' / '));
  rec('ブラウザの画面でエラーが出ない',!berr.length,berr.slice(0,3).join(' / '));

  // ---- サーバー役の PC: 止まった PC の設備を引き継ぐ
  await open(page);await W.until(page,()=>/止まっています/.test(document.getElementById('brwPage').textContent),null,{what:'止まった PC の行'});await shot(page,'d3stopped');
  {const o=await overs();rec('受け口を開けた行でも、字は切れない',!o.length,o.join(' / '))}
  await page.click(`[data-brw-eq="${EB}"]`);
  rec('引き継ぐ前に、替わったあとに何が起きるかを確かめる',await page.evaluate(()=>/テスト設備A.*この PC.*サーバー未定/.test(document.getElementById('appConfirmModal').textContent)&&/SLIT2-PC（止まっています）.*この PC/.test(document.getElementById('appConfirmModal').textContent)));
  await shot(page,'d4swap');await page.click('#appConfirmOk');
  await W.until(page,eq=>[...document.querySelectorAll('#brwPage .is-me')].some(r=>r.children[0].textContent===eq),EB,{what:'引き継ぎ'});
  await b.evaluate(()=>WL.heartbeat());await plan(EB,false);
  rec('引き継ぐと、見るだけだったブラウザも、開き直さずに直せるようになる',await tools()%10===3);
  rec('JS のエラーが出ていない',errs.length===0,errs.slice(0,3).join(' / '));
 }finally{
  if(ctx)await ctx.close().catch(()=>{});
  await stop2().catch(()=>{});
  await post(B,'/api/browsers/door',{on:false}).catch(()=>{});
  fs.rmSync(HOME2,{recursive:true,force:true});
 }
},{mode:'edit'});
