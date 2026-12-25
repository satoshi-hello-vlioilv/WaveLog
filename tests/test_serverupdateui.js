/* test_serverupdateui.js: 動いているサーバーを、ブラウザから更新する画面（§9.843）——版の ZIP を置く→配る→頼む までを、本物の受け口のブラウザで通す
   物差し: ブラウザの画面が断られる口（403）を1回も呼ばない／頼んだ PC の様子（待つ訳・残り秒・「今回は更新しない」）が、頼んだ人の表に出る／
   サーバー役の PC では、待つあいだは札1つ（本文が動かない）・秒読みは帯で、焦点を取らない／配れない区分には、押す物を出さない。
   開き直しそのもの（窓の仕事）はここでは起きない。撮るとき: WAVELOG_SHOT=<置き場>。 */
'use strict';
const {run,HOME}=require('./lib/harness.js');
const fs=require('fs'),path=require('path'),zlib=require('zlib'),{DatabaseSync}=require('node:sqlite');
const EQ='テスト設備A',EQ_KEY='AccessMeasurementConfiguredEquipment',NEW='99.0.0';
/* 縮めない ZIP（GitHub の「Download ZIP」と同じ、頭に1段のフォルダ）。 */
function zip(files){
 const local=[],central=[];let at=0;
 for(const [name,text] of files){
  const n=Buffer.from('WaveLog-main/'+name),b=Buffer.from(text),h=Buffer.alloc(30),c=Buffer.alloc(46),crc=zlib.crc32(b);
  h.writeUInt32LE(0x04034b50,0);h.writeUInt16LE(20,4);h.writeUInt32LE(crc,14);h.writeUInt32LE(b.length,18);h.writeUInt32LE(b.length,22);h.writeUInt16LE(n.length,26);
  c.writeUInt32LE(0x02014b50,0);c.writeUInt16LE(20,4);c.writeUInt16LE(20,6);c.writeUInt32LE(crc,16);c.writeUInt32LE(b.length,20);c.writeUInt32LE(b.length,24);c.writeUInt16LE(n.length,28);c.writeUInt32LE(at,42);
  local.push(h,n,b);central.push(c,n);at+=30+n.length+b.length;
 }
 const dir=Buffer.concat(central),end=Buffer.alloc(22);
 end.writeUInt32LE(0x06054b50,0);end.writeUInt16LE(files.length,8);end.writeUInt16LE(files.length,10);end.writeUInt32LE(dir.length,12);end.writeUInt32LE(at,16);
 return Buffer.concat([...local,dir,end]);
}

run('test_serverupdateui: 動いているサーバーをブラウザから更新する',async({page,rec,B,W,idle,browser})=>{
 const post=(u,b)=>fetch(B+u,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(b)}).then(r=>r.json());
 const shot=async(p,n)=>{if(process.env.WAVELOG_SHOT){
  await p.waitForTimeout(400); // 固定待ち: 撮るときだけ。浮く面の出の動きが終わるまで
  await p.screenshot({path:`${process.env.WAVELOG_SHOT}/${n}.png`})}};
 const size={width:1536,height:864},places=path.join(HOME,'updates');
 await page.setViewportSize(size);
 const set=c=>c.addInitScript(([k,v])=>localStorage.setItem(k,v),[EQ_KEY,EQ]);
 await set(page);let ctx=null;
 /* 網の置き場は作業ツリーへのリンクでできている（開発の作業ツリーは更新の対象外と答える）。この網のあいだだけ、配った PC と同じ形にする。 */
 const git=path.join(HOME,'.git'),off=path.join(HOME,'git-off');fs.renameSync(git,off);
 try{
  await post('/api/path-config-master',{update_dir:places});
  const door=await post('/api/browsers/door',{on:true,equipment:EQ});
  await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
  ctx=await browser.newContext({viewport:size});await set(ctx);
  const b=await ctx.newPage(),bad=[],berr=[];
  b.on('pageerror',e=>berr.push(e.message));b.on('response',r=>{if(r.status()===403||r.status()>=500)bad.push(`${r.status()} ${new URL(r.url()).pathname}`)});
  const up=async()=>{await b.waitForFunction(()=>window.WL&&WL.browserUse&&WL.browserUse.state(),null,{timeout:20000});await W.booted(b)};
  await b.goto((door.urls[1]||door.urls[0]).url,{waitUntil:'domcontentloaded'});await up();
  await b.evaluate(()=>fetch('/api/browsers/ask',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({name:'高橋',pc:'事務所PC'})}));
  const no=(await (await fetch(B+'/api/browsers')).json()).waiting[0].no;
  await post('/api/browsers/allow',{no,level:'master'});
  const openUpdate=async()=>{await b.evaluate(()=>openMasterMaint('appUpdate'));await W.until(b,()=>!!document.querySelector('#appUpdate .au-rows'),null,{what:'アプリの更新'})};
  const reopen=async()=>{await b.reload({waitUntil:'domcontentloaded'});await up();await b.evaluate(()=>fetch('/api/access-mode',{method:'POST',headers:{'Content-Type':'application/json'},body:'{"mode":"edit"}'}));await b.reload({waitUntil:'domcontentloaded'});await up();await openUpdate()};

  // ---- 配れない区分
  await reopen();
  const low=await b.evaluate(()=>({t:document.getElementById('appUpdate').textContent,b:[...document.querySelectorAll('#appUpdate button,#auZip')].filter(x=>!x.matches('.mm-tip,[data-tip],[data-au-copy]')&&!x.disabled).map(x=>x.id||x.textContent)}));
  rec('配れない区分には、押す物を出さず、あなたの区分と、できる人を言う',/開発者・メンテナンス者だけです（あなたは「/.test(low.t)&&!low.b.length,JSON.stringify(low.b));

  // ---- 置く → 配る
  const db=new DatabaseSync(path.join(HOME,'db/master.sqlite3'));db.exec("UPDATE [アクセス権限マスタ] SET [権限区分]='メンテナンス者' WHERE [ログインID]='高橋'");db.close();
  await reopen();bad.length=0;
  rec('サーバーは「止める・開き直す」相手として、表に1台出る',await b.evaluate(()=>document.querySelectorAll('.svu-table tbody tr').length===1&&/このサーバー/.test(document.querySelector('.svu-table').textContent)));
  const log=JSON.stringify([{version:NEW,notes:[]}]);
  await b.setInputFiles('#auZip',{name:'WaveLog-main.zip',mimeType:'application/zip',buffer:zip([['backend/changelog.json',log],['static/a.js','//'],['templates/index.html','<html></html>'],['program/WaveLog.exe','MZ'],['program/WaveLog.build.json','{}'],['README.md','#']])});
  await b.click(`[data-au-release="${NEW}"]`,{timeout:20000});await b.click('#appConfirmOk');
  await W.until(b,()=>/新しい PC へ渡すもの/.test(document.getElementById('appConfirmTitle')?.textContent||''),null,{what:'渡すものの注意'});await b.click('#appConfirmOk');   // 網の置き場はマスタを共有していない
  await b.waitForSelector('[data-svu-ask]',{timeout:20000});
  rec('ブラウザから ZIP を置いて、配る版に選べる',fs.existsSync(path.join(places,'release.json'))&&JSON.parse(fs.readFileSync(path.join(places,'release.json'),'utf8')).version===NEW);
  await shot(b,'1old');

  /* 頼みが届いてから、窓の在席の合図を1回打つ（ふだんは15秒ごと）。 */
  const ask=async()=>{await b.click('[data-svu-ask]');await b.waitForSelector('[data-svu-cancel]',{timeout:15000});await page.evaluate(()=>WL.heartbeat())};

  // ---- 頼む → 待つ（サーバー役の PC で何かしている）
  const y=()=>page.evaluate(()=>Math.round(document.querySelector('#grid').getBoundingClientRect().top));
  const top=await y();
  await page.evaluate(()=>{WL.closeGuard.hold('net',()=>'保存していない変更があります。閉じると消えます。');window.__going=0;WL.restartNow=async()=>{window.__going++}});
  await ask();
  await page.waitForSelector('#serverAskChip:not([hidden])',{timeout:10000});
  await W.until(b,()=>/保存していない変更があります/.test(document.querySelector('.svu-table').textContent),null,{what:'待つ訳'});
  const road=await b.evaluate(()=>{const r=document.querySelector('.svu-road'),d=[...r.querySelectorAll('i')].map(x=>x.getBoundingClientRect().left),h=[...document.querySelectorAll('.svu-table th')].slice(1,5).map(x=>x.getBoundingClientRect().left+12);
   return {at:r.style.getPropertyValue('--at'),off:Math.max(...d.map((x,i)=>Math.abs(x-h[i]))),cut:[...document.querySelectorAll('.svu-table td,.svu-table th')].filter(x=>x.scrollHeight>x.clientHeight+1).length}});
  rec('待っているあいだ、頼んだ人の表に訳が出る（段の印は見出しの真下・切れない）',road.at==='1'&&road.off<=2&&!road.cut,JSON.stringify(road));
  rec('サーバー役の PC では、札1つで言い、本文は動かない（帯は出ない）',await y()===top&&await page.evaluate(()=>!document.getElementById('serverUpdateBar')||document.getElementById('serverUpdateBar').hidden));
  await page.click('#serverAskChip');
  rec('札を押すと、誰の頼みで・何が済むのを待っているかを言う',await page.evaluate(()=>/高橋さんが、更新を待っています/.test(document.querySelector('.update-pop').textContent)&&/保存していない変更があります/.test(document.querySelector('.update-pop').textContent)));
  await shot(page,'2busy');await shot(b,'2busyb');await page.keyboard.press('Escape');

  // ---- 手が空く → 秒読み → あとで
  await page.click('.lt-search input:visible');await page.evaluate(()=>{WL.closeGuard.release('net')});
  const focus=()=>page.evaluate(()=>document.activeElement&&(document.activeElement.id||document.activeElement.className||document.activeElement.tagName));
  const was=await focus();
  await page.waitForSelector('#serverUpdateBar:not([hidden])',{timeout:10000});
  rec('手が空くと、帯が残りの秒と頼んだ人を言う。焦点は取らない（測定器の Enter で押されない）',await focus()===was&&await page.evaluate(()=>/^\d+秒後に/.test(document.querySelector('#serverUpdateBar b').textContent)&&/高橋さん/.test(document.querySelector('#serverUpdateBar small').textContent)));
  const room=await page.evaluate(()=>{const bar=document.getElementById('serverUpdateBar').getBoundingClientRect();
   return{bar:[bar.top,bar.bottom],body:document.querySelector('.layout').getBoundingClientRect().bottom,h:innerHeight}});
  rec('秒読みの帯は下に席を取り、一覧も左のメニューも覆わない',room.bar[1]===room.h&&room.body<=room.bar[0]+.5&&room.bar[0]>room.h-80,JSON.stringify(room));
  await W.until(b,()=>/あと \d+秒で開き直します/.test(document.querySelector('.svu-table').textContent),null,{what:'残り秒'});await shot(page,'3count');await shot(b,'3countb');
  await page.click('[data-upd="hold"]');
  await W.until(b,()=>/「今回は更新しない」を選びました/.test(document.querySelector('.svu-table').textContent),null,{what:'あとで'});
  rec('「今回は更新しない」は頼んだ人に伝わり、もう一度頼める',await b.evaluate(()=>/もう一度頼む/.test(document.querySelector('[data-svu-ask]').textContent))&&await page.evaluate(()=>document.getElementById('serverUpdateBar').hidden&&!window.__going));

  // ---- もう一度 → いま更新
  await ask();
  await page.waitForSelector('#serverUpdateBar:not([hidden])',{timeout:10000});await page.click('[data-upd="now"]');
  await W.until(page,()=>window.__going===1,null,{what:'開き直し'});
  await W.until(b,()=>/開き直しています/.test(document.querySelector('.svu-table').textContent),null,{what:'開き直しています'});
  rec('「いま更新」で、窓が1回だけ開き直す',await page.evaluate(()=>window.__going===1));

  // ---- 替わったあと（窓が新しい版で答えた姿）
  await b.route('**/api/heartbeat**',async r=>{const a=await r.fetch(),j=await a.json();j.version=NEW;await r.fulfill({response:a,json:j})});
  await b.evaluate(()=>{window.__old=1;document.activeElement?.blur()});
  await b.evaluate(()=>{WL.heartbeat()});
  await W.until(b,()=>!window.__old&&document.readyState==='complete',null,{what:'読み直し'});
  rec('サーバーの版が替わると、ブラウザの画面も読み直される',true);
  rec('断られる口を1回も呼ばない',!bad.length,[...new Set(bad)].slice(0,5).join(' / '));
  rec('ブラウザの画面でエラーが出ない',!berr.length,berr.slice(0,3).join(' / '));
 }finally{fs.renameSync(off,git);fs.rmSync(places,{recursive:true,force:true});if(ctx)await ctx.close();await post('/api/browsers/door',{on:false}).catch(()=>{})}
});
