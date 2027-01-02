/* test_reckeepview.js: 別の PC の記録と入れ替わった記録を、控えと見比べて、どちらを残すかを決められる（§9.868）。
   物差し: 控えの在る記録に気づけるか（一覧の印・帯のボタン・いまの記録が消えていても）、違う所を数え落とさないか、
     入れ替えても・そのままにしても、どちらの中身も置き場に残るか、決めたら知らせが止むか */
'use strict';
const {run,HOME}=require('./lib/harness.js');
const path=require('path'),{DatabaseSync}=require('node:sqlite');
const EQ='テスト設備A',FILE=path.join(HOME,'db/records.sqlite3');
run('test_reckeepview: 控えと見比べて、どちらを残すかを決める（§9.868）',async({page,rec,B,W,idle})=>{
 const db=f=>{const c=new DatabaseSync(FILE);try{return f(c)}finally{c.close()}};
 const post=(p,b)=>fetch(B+p,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(b)}).then(r=>r.json());
 await page.addInitScript(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 /* 1件を保存し、その行を`pc`が書いたことにする。 */
 const put=async(id,lot,o)=>{
  const m=await page.evaluate(([id,lot,o,EQ])=>{const m=WL.measureView.ensureMeasureShape({id,status:o.status,updatedAt:o.at,createdAt:o.at,registeredEquipment:EQ,basic:{lotNo:lot},
    settings:{registeredEquipment:EQ,horizontalCount:30,verticalCount:1,operator:o.by,opData:o.op||{}}});
   for(const [k,i,j,v] of o.vals)m.measurements[k][i][j]=v;m.workTime={startAt:o.at,endAt:''};return m},[id,lot,o,EQ]);
  await post('/api/measurement/backup',{id,equipment:EQ,lotNo:lot,status:o.status,codec:'json-full-v32',payload:JSON.stringify(m),created_at:o.at,updated_at_iso:o.at,base_updated_at:'知らない版',user_id:o.by});
  db(c=>c.prepare('UPDATE [Web測定バックアップ] SET [更新端末名]=?,[更新者ID]=? WHERE [記録ID]=?').run(o.pc,o.by,id));
 };
 const wide=(i,n,v)=>Array.from({length:n},(_,j)=>['width',i,j,v]);
 const A={status:'完了',at:'2026-03-01T05:20:00.000Z',pc:'SLIT2-PC',by:'田中',op:{品質メモ:'尾に傷'},vals:[...wide(0,30,'50.00'),...wide(1,30,'50.02')]};
 const N={status:'編集中',at:'2026-03-01T05:35:00.000Z',pc:'SLIT1-PC',by:'山田',vals:[...wide(0,30,'50.0').map(x=>x[2]===4?['width',0,4,'50.09']:x),['burr',0,0,'0.02']]};
 await put('k1','見本A',A);await put('k1','見本A',N);
 await put('k2','見本B',A);await put('k2','見本B',N);
 await put('k3','見本C',A);await put('k3','見本C',N);await post('/api/measurement/backup/delete',{ids:['k3']});
 const kept=id=>db(c=>c.prepare('SELECT * FROM [Web測定の控え] WHERE [記録ID]=?').all(id));
 const live=id=>db(c=>c.prepare('SELECT * FROM [Web測定バックアップ] WHERE [記録ID]=?').get(id));
 const widthOf=r=>{const m=JSON.parse(r['ペイロード']).measurements.width;return m[1][0]||'空'};

 await page.evaluate(()=>WL.records.openRecordsSafe('編集中'));await idle();
 const chips=()=>page.evaluate(()=>[...document.querySelectorAll('#recordList .record-list-row')].filter(r=>/入れ替わり/.test(r.innerText)).map(r=>r.dataset.recId).sort());
 rec('一覧の行に「入れ替わり」の印が出る',JSON.stringify(await chips())==='["k1","k2"]',JSON.stringify(await chips()));
 const entry=()=>page.evaluate(()=>{const b=document.getElementById('recordKeptBtn');return b&&!b.hidden?b.innerText:''});
 rec('上の入口は、いまの記録が削除された物も数える',/3ロット/.test(await entry()),await entry());
 /* 控えの一覧を読めなかったとき（§9.918） */
 await page.route('**/api/measurement/backup/kept',r=>r.fulfill({status:500,contentType:'application/json',body:JSON.stringify({error:'試験: 控えを読めません'})}));
 const miss=()=>page.evaluate(()=>{const t=document.querySelector('#recordList .record-mode-notice');return t?t.textContent:''});
 await page.evaluate(()=>WL.records.refreshRecordList());await idle();
 rec('控えを読めないとき、前に読めた「入れ替わり」の印を消さずに、確かめられなかったと言う',JSON.stringify(await chips())==='["k1","k2"]'&&/確かめられませんでした.*試験: 控えを読めません/.test(await miss()),await miss());
 await page.unroute('**/api/measurement/backup/kept');await page.evaluate(()=>WL.records.refreshRecordList());await idle();
 rec('読めたら、その知らせは消える',await miss()==='',await miss());
 await page.click('.record-list-row[data-rec-id="k1"]');
 const bar=await page.evaluate(()=>[...document.querySelectorAll('#recordActionBar button')].map(b=>[b.textContent,getComputedStyle(b).backgroundColor]));
 const filled=bar.filter(([,c])=>c===bar.find(([t])=>t==='控えと比べる')?.[1]).map(([t])=>t);
 rec('まだ見比べていない記録では、「再開」より「控えと比べる」を勧める（塗りは1つ）',filled.length===1&&filled[0]==='控えと比べる',JSON.stringify(bar));

 await page.click('#recordActionBar .rec-kept');
 const shown=()=>W.until(page,()=>{const m=document.getElementById('recordKeptModal');return !!m&&!m.hidden},null,{ms:8000,what:'見比べる窓が開く'});
 await shown();
 const see=()=>page.evaluate(()=>{const w=document.getElementById('recordKeptModal'),q=s=>[...w.querySelectorAll(s)];
  return {題:w.querySelector('h2').innerText,結論:w.querySelector('.kp-verdict').innerText,だけ:w.querySelector('.kp-lead p+p')?.innerText||'',塗り:q('.kp-foot .is-main').length,升:q('.kp-grid td').length,違う:q('td.kp-diff').length,控えだけ:q('td.kp-kept').length,いまだけ:q('td.kp-now').length,
   ほか:q('.kp-rest tbody tr').map(r=>r.innerText.replace(/\s+/g,' ').trim()),PC:q('.kp-ver:not(.kp-vhead)').map(r=>r.innerText.replace(/\s+/g,' ')),
   はみ出し:q('.kp-body,.kp-grid td,.kp-vers').filter(e=>e.scrollWidth>e.clientWidth+1).length}});
 const one=await see();
 rec('違う値・片方にだけある値を、30条の全部で数え落とさない',one.違う===2&&one.控えだけ===30&&one.いまだけ===1,JSON.stringify(one));
 rec('結論は、控えだけの数といまだけの数を言う（測った値＋操業データ）',/控えにだけ 31か所/.test(one.結論)&&/いまの記録にだけ 1か所/.test(one.結論),one.結論);
 rec('いまの記録にだけある値は、中身まで言う（入れ替えると、いまの記録から無くなる）',/入れ替えると、いまの記録から バリ「0\.02」 が外れます/.test(one.だけ),one.だけ);
 rec('どちらにも片方だけの値があるときは、どちらのボタンも塗って勧めない',one.塗り===0,String(one.塗り));
 rec('数の書き方だけの違い（50.00 と 50.0）は、違うと言わない',one.違う===2,'');
 rec('測定値のほか（オペレータ・品質メモ）の違いも出る',one.ほか.some(t=>/オペレータ.*山田.*田中/.test(t))&&one.ほか.some(t=>/品質メモ.*空.*尾に傷/.test(t)),JSON.stringify(one.ほか));
 rec('どの PC の・誰の記録かが、いまの記録と控えの両方で読める',/SLIT1-PC.*山田/.test(one.PC[0])&&/SLIT2-PC.*田中/.test(one.PC[1]),JSON.stringify(one.PC));
 rec('窓の中に、切れる字・横へはみ出す物が無い',one.はみ出し===0,String(one.はみ出し));

 /* 入れ替える */
 await page.click('#recordKeptModal .kp-swap');
 await W.until(page,()=>document.getElementById('recordKeptModal').hidden,null,{ms:8000,what:'入れ替えて窓が閉じる'});await idle();
 const k1=kept('k1');
 rec('入れ替えると、控えがいまの記録になり、いまの記録は控えに残る',widthOf(live('k1'))==='50.02'&&live('k1')['状態']==='完了'&&k1.length===1&&widthOf(k1[0])==='空',JSON.stringify([widthOf(live('k1')),k1.map(widthOf)]));
 const mine=await page.evaluate(()=>WL.records.reliableGet('k1'));
 rec('この PC の手元の記録も、同じ版になる（次に開いて古い版で上書きしない）',mine?.measurements.width[1][0]==='50.02'&&mine.updatedAt===live('k1')['更新時刻ISO']&&mine.sharedAt===mine.updatedAt,JSON.stringify([mine?.updatedAt,live('k1')['更新時刻ISO'],mine?.sharedAt]));
 rec('決めた記録の印は消え、残りだけを知らせる',JSON.stringify(await chips())==='["k2"]'&&/2ロット/.test(await entry()),JSON.stringify([await chips(),await entry()]));

 /* そのままにする */
 await page.evaluate(()=>WL.recordKept.open('k2'));await shown();
 await page.keyboard.press('Escape');
 rec('閉じただけでは決めたことにしない',(await page.evaluate(()=>document.getElementById('recordKeptModal').hidden))&&kept('k2').every(k=>!k['確かめた日時']),'');
 const before=live('k2')['更新時刻ISO'];
 await page.evaluate(()=>WL.recordKept.open('k2'));await shown();
 await page.click('#recordKeptModal .kp-stay');
 await W.until(page,()=>document.getElementById('recordKeptModal').hidden,null,{ms:8000,what:'そのままにして窓が閉じる'});await idle();
 rec('「いまの記録のままにする」は、記録も控えも変えずに印だけを消す',live('k2')['更新時刻ISO']===before&&kept('k2').length===1&&widthOf(kept('k2')[0])==='50.02'&&(await chips()).length===0,JSON.stringify(await chips()));
 await page.click('.record-list-row[data-rec-id="k2"]');
 rec('決めたあとも、帯の「控えと比べる」から見られる',await page.evaluate(()=>!!document.querySelector('#recordActionBar .rec-kept')&&!document.querySelector('#recordActionBar.has-kept')),'');

 /* いまの記録が削除されている */
 await page.click('#recordKeptBtn');await shown();
 const gone=await see();
 rec('いまの記録が削除された物は「控えだけが残っています」と言う',/見本C/.test(gone.題)&&/控えだけ/.test(gone.題)&&/削除されています.*戻せます/.test(gone.結論),JSON.stringify([gone.題,gone.結論]));
 await page.click('#recordKeptModal .kp-swap');
 await W.until(page,()=>document.getElementById('recordKeptModal').hidden,null,{ms:8000,what:'戻して窓が閉じる'});await idle();
 rec('控えから戻せて、入口の知らせも消える',widthOf(live('k3')||{ペイロード:'{"measurements":{"width":[[],[]]}}'})==='50.02'&&await entry()==='',await entry());

 /* 一覧に行の無いロットへ戻る道（§9.869） */
 await put('k4','見本D',A);await put('k4','見本D',N);
 await post('/api/measurement/backup/delete',{ids:['k4']});
 await page.evaluate(()=>WL.records.refreshRecordList());await idle();
 await page.click('.record-list-row[data-rec-id="k2"]');
 const find=async q=>{await page.fill('#recordSearch',q);await W.until(page,q=>WL.records.recordListState.query===q,q,{ms:5000,what:'検索が効く'});await idle()};
 await find('どこにも無い');
 const none=await page.evaluate(()=>({行:document.querySelectorAll('.record-list-row').length,帯:document.getElementById('recordActionBar').innerText,控え:document.querySelectorAll('.kp-unlisted').length}));
 rec('検索が0件なら、前に選んだ記録の操作を下の帯に残さない',none.行===0&&!/見本B/.test(none.帯),JSON.stringify(none));
 rec('検索が0件でも、上の入口は出たまま',/1ロット/.test(await entry()),await entry());
 rec('控えの無い字で探したときは、控えのことを言わない',none.控え===0,'');
 await page.evaluate(()=>WL.recordKept.open('k4'));await shown();await page.click('#recordKeptModal .kp-stay');
 await W.until(page,()=>document.getElementById('recordKeptModal').hidden,null,{ms:8000,what:'削除したままにして窓が閉じる'});await idle();
 rec('「削除したまま」と決めたら、上の入口は消える',await entry()==='',await entry());
 await find('見本D');
 rec('決めたあとも、ロット番号で探せば控えが在ると言う',await page.evaluate(()=>/見本D[\s\S]*控えを見る/.test(document.querySelector('.kp-unlisted')?.innerText||'')),await page.evaluate(()=>document.querySelector('#recordList').innerText.slice(0,200)));
 await find('見本');
 rec('ほかの行が当たるときも、行の下で言う',await page.evaluate(()=>document.querySelectorAll('.record-list-row').length>0&&document.querySelectorAll('.kp-unlisted').length===1),'');
 rec('控えの知らせは行の下に埋もれない（見出しより上）',await page.evaluate(()=>document.querySelector('.kp-unlisted').getBoundingClientRect().bottom<=document.querySelector('.record-list-head').getBoundingClientRect().top),'');
 rec('全部読めていれば「削除されています」と言う',await page.evaluate(()=>/削除されています/.test(document.querySelector('.kp-unlisted').innerText)),'');
 rec('読めていない設備があるあいだは「削除」と言い切らない',await page.evaluate(()=>{const st=WL.records.recordListState,b=st.unread;st.unread=[{name:'x'}];const h=WL.recordKept.unlistedHtml('見本D');st.unread=b;return !/削除/.test(h)&&/この一覧にありません/.test(h)}),'');
 await page.click('.kp-unlisted [data-kp-open="k4"]');await shown();
 await page.click('#recordKeptModal .kp-swap');
 await W.until(page,()=>document.getElementById('recordKeptModal').hidden,null,{ms:8000,what:'戻して窓が閉じる'});await idle();
 rec('そこから戻せる',!!live('k4')&&await page.evaluate(()=>WL.records.recordListState.items.some(x=>x.id==='k4')&&!document.querySelector('.kp-unlisted')),'');

 /* 帯が1段のまま（§9.870）: 知らせのボタンが出ても、フル HD・125% の窓で一覧の上端を動かさない */
 await page.setViewportSize({width:1536,height:864});
 await put('k6','見本F',A);await put('k6','見本F',N);await put('k7','見本F2',A);await put('k7','見本F2'+'0'.repeat(12),N);
 await page.evaluate(()=>WL.records.refreshRecordList());await find('');
 const tops=await page.evaluate(()=>{const b=document.getElementById('recordKeptBtn'),top=()=>document.getElementById('recordList').getBoundingClientRect().top,on=[!b.hidden,top()];b.hidden=true;const off=top();b.hidden=false;return {on,off}});
 rec('知らせのボタンが出ても、フル HD・125% で一覧の上端が動かない',tops.on[0]&&Math.abs(tops.on[1]-tops.off)<1,JSON.stringify(tops));
 await post('/api/measurement/backup/delete',{ids:['k6','k7']});await page.evaluate(()=>WL.records.refreshRecordList());await find('見本F');
 const lefts=await page.evaluate(()=>[...document.querySelectorAll('.kp-unlisted button')].map(b=>Math.round(b.getBoundingClientRect().left)));
 rec('控えが何ロット並んでも、ボタンの左端がそろう',lefts.length===2&&lefts[0]===lefts[1],JSON.stringify(lefts));

 /* 入れ替わりの無い記録を、間違えて消した（§9.880）。中身は「削除」の跡に残っているので、同じ道で戻せる。 */
 await put('k8','見本G',{...A,status:'編集中'});await page.evaluate(async()=>{await WL.records.latestRecordById('k8');await WL.records.refreshRecordList()});await find('見本G');
 await page.click('.record-list-row[data-rec-id="k8"]');
 await page.evaluate(()=>{document.querySelector('#recordActionBar .rec-more, #recordActionBar [aria-haspopup]')?.click()});
 await W.until(page,()=>!!document.querySelector('.rrm-item'),null,{ms:5000,what:'⋯の中の削除が出る'});
 await page.click('.rrm-item');
 await W.until(page,()=>!document.getElementById('appConfirmModal').hidden,null,{ms:5000,what:'削除の確認の窓'});
 const ask=await page.evaluate(()=>document.getElementById('appConfirmModal').innerText);
 await page.click('#appConfirmOk');await W.poll(()=>live('k8'),r=>!r,8000);await idle();
 rec('削除の確認の窓は、戻し方を言う',/戻/.test(ask)&&/ロット番号/.test(ask),ask.replace(/\s+/g,' ').slice(-160));
 const lost=await page.evaluate(()=>({知らせ:WL.recordKept.isPending('k8'),字:document.querySelector('.kp-unlisted')?.innerText||''}));
 rec('自分で消した記録を「入れ替わり」と知らせない',lost.知らせ===false,JSON.stringify(lost));
 rec('ロット番号で探せば、いつ・どの端末で消したかと、控えが在ることを言う',/見本G[\s\S]*削除されています[\s\S]*控えを見る/.test(lost.字)&&/に削除/.test(lost.字),lost.字);
 await find('見本');
 rec('字の一部で探して行が在るときは、消しただけの記録を並べない（入れ替わりの控えだけ言う）',await page.evaluate(()=>document.querySelectorAll('.record-list-row').length>0&&!/見本G/.test(document.querySelector('.kp-unlisted')?.innerText||'')),'');
 await find('見本G');
 if(process.env.WAVELOG_SHOT)await page.screenshot({path:process.env.WAVELOG_SHOT.replace('.png','l.png')});
 if(lost.字){
  await page.click('.kp-unlisted [data-kp-open="k8"]');await shown();
  const g=await see(),foot=await page.evaluate(()=>document.querySelector('#recordKeptModal .kp-foot').innerText);
  rec('窓は、いつ・誰が消したかと中身を出し、切れる字が無い',/削除済み/.test(g.PC[0])&&/\d\d:\d\d/.test(g.PC[0])&&g.升>=60&&g.はみ出し===0,JSON.stringify([g.PC,g.升,g.はみ出し]));
  rec('知らせの無い記録に「知らせが消えます」と言わない',!/知らせが消えます/.test(foot),foot.replace(/\s+/g,' '));
  if(process.env.WAVELOG_SHOT)await page.screenshot({path:process.env.WAVELOG_SHOT});
  await page.click('#recordKeptModal .kp-swap');
  await W.until(page,()=>document.getElementById('recordKeptModal').hidden,null,{ms:8000,what:'戻して窓が閉じる'});await idle();
  const back=live('k8');
  rec('消した記録を、中身も状態もそのまま戻せる',!!back&&widthOf(back)==='50.02'&&back['状態']==='編集中'&&await page.evaluate(()=>!document.querySelector('.kp-unlisted')&&!!document.querySelector('.record-list-row[data-rec-id="k8"]')),JSON.stringify(back&&[widthOf(back),back['状態']]));
  rec('戻したら、消した跡も無くなる（ほかの PC が片付けない）',db(c=>c.prepare("SELECT count(*) n FROM [Web測定の削除] WHERE [記録ID]='k8'").get().n)===0,'');
 }
 await find('');

 /* 見比べているあいだに、別の控えが増えた */
 await put('k5','見本E',A);await put('k5','見本E',N);
 await page.evaluate(()=>WL.recordKept.open('k5'));await shown();
 db(c=>c.prepare("INSERT INTO [Web測定の控え] SELECT * FROM [Web測定の控え] WHERE [記録ID]='k5'").run());
 db(c=>c.prepare("UPDATE [Web測定の控え] SET [更新端末名]='SLIT3-PC',[更新時刻ISO]='2026-03-01T06:00:00.000Z' WHERE [記録ID]='k5' AND rowid=(SELECT max(rowid) FROM [Web測定の控え])").run());
 await page.click('#recordKeptModal .kp-stay');
 await W.until(page,()=>document.getElementById('recordKeptModal').hidden,null,{ms:8000,what:'そのままにして窓が閉じる'});await idle();
 rec('見比べているあいだに増えた控えは、まだ見ていないので知らせ続ける',await page.evaluate(()=>WL.recordKept.isPending('k5')),JSON.stringify(kept('k5').map(k=>[k['更新端末名'],!!k['確かめた日時']])));

 /* 閲覧モード: 見るだけ */
 await post('/api/access-mode',{mode:'view'});
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 await page.evaluate(()=>WL.recordKept.open('k1'));await shown();
 const view=await page.evaluate(()=>{const f=document.querySelector('#recordKeptModal .kp-foot');return {字:f.innerText,押せる:[...f.querySelectorAll('button')].filter(b=>b.offsetWidth).length}});
 rec('閲覧モードでは見るだけで、入れ替えられない理由を言う',view.押せる===0&&/編集モード/.test(view.字),JSON.stringify(view));
},{mode:'edit',viewport:{width:1536,height:864}});
