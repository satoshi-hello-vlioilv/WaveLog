/* test_ctxfail.js: 参照データが読めなくても測定は始められる（§9.317）

   ============================================================
   利用者の指示
   ------------------------------------------------------------
   「書き込み権限がないところにある品質ファイルを読んでいるので開き方に
     問題があるのでしょうか？…いずれにしても**編集モードでの測定作業に
     影響がないように**してほしいです。」

   以前は `WL.records.loadMeasurementContext()` が例外を投げており、
   `WL.records.openMeasurementCore()` の続き——**記録の初回保存（reliablePut）と
   共有への登録**——が丸ごと走らなかった。つまり共有の品質データが一瞬
   読めないだけで、**測定そのものが始められなかった**。

   ここで固定すること
    1. `/api/measurement/context` が500でも**測定画面は開き、記録が作られる**
    2. 黙って続けない——品質情報の札が「異常なし」ではなく「読めません」に
       なり、**理由が文字で読める**（§3・§4）
    3. **品質だけ読めなかった**応答（200＋diagnostics.quality_error）でも同じ
    4. **エラー文を記録へ入れない**——`WL.measureView.collect()`は`#qualityInfo`の中身を
       そのまま保存するので、そこへ書くと品質情報として残り帳票にも刷られる
    5. 読み直して成功したら注記は消える

   **応答を差し替えて確かめる**——実機のWinError 5はここでは作れないし、
   画面が見ているのは「読めなかったこと」だけなので、理由は問わない。
   ============================================================ */
'use strict';
const {run}=require('./lib/harness.js');
const API='http://127.0.0.1:5029';
const EQ='テスト設備A';
const CTX=/\/api\/measurement\/context\?/;

run('test_ctxfail: 参照データが読めなくても測定は始められる（§9.317）', async ({page,rec,B,W,idle,paint,errs,browser})=>{

 const qi=()=>page.evaluate(()=>({
  札:document.getElementById('qualityInfoBadge')?.textContent||'',
  読めません:!!document.getElementById('qualityInfoBadge')?.classList.contains('qi-warn'),
  注記:document.getElementById('qualityInfoNote')?.hidden===false
    ?(document.getElementById('qualityInfoNote').textContent||''):'',
  本文:document.getElementById('qualityInfo')?.value||'',
 }));

 try{
  await fetch(API+'/api/access-mode',{method:'POST',headers:{'Content-Type':'application/json'},
    body:JSON.stringify({mode:'edit'})});
  await page.goto(API+'/',{waitUntil:'domcontentloaded'});
  await page.waitForSelector('#openSchedule',{timeout:25000});
  await page.evaluate(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
  await page.reload({waitUntil:'domcontentloaded'});
  await page.waitForSelector('#openSchedule',{timeout:25000});
  await page.waitForFunction(()=>!document.getElementById('appBoot'),null,{timeout:25000});

  // ---- 1. 参照データが500でも測定は始まる ----
  await page.route(CTX,r=>r.fulfill({status:500,contentType:'application/json',
    body:JSON.stringify({error:"[WinError 5] アクセスが拒否されました。: 'SIKADEF.sqlite3'"})}));
  await page.click('#openSchedule');
  await page.waitForSelector('.sc-row-line',{timeout:25000});
  const started=await page.evaluate(()=>{
   const r=[...document.querySelectorAll('.sc-row-line')].find(x=>x.querySelector('.sc-row-start'));
   if(r){r.querySelector('.sc-row-start').click();return true}return false;
  });
  if(!started)throw Error('開始できる行が無い');
  await page.waitForFunction(()=>!document.querySelector('#measureModal')?.hidden,null,{timeout:25000});
  await page.waitForFunction(()=>typeof S!=='undefined'&&!!S.measure,null,{timeout:25000});
  await page.waitForFunction(()=>document.querySelector('#saveOverlay')?.hidden!==false,null,{timeout:30000}).catch(()=>{});
  /* 初回保存（端末内の控え）まで待つ。控えは取得ではないので idle では見えない——
     判定と同じ問い（その記録が端末内に在るか）で聞き直す。 */
  await idle();
  await W.poll(()=>page.evaluate(async()=>{const id=S.measure&&S.measure.id;if(!id)return false;
    return (await WL.records.reliableAll()).some(x=>x.id===id)}).catch(()=>false),v=>v,10000);

  const open=await page.evaluate(()=>({
   出ている:!document.getElementById('measureModal').hidden,
   ロット:(S.measure&&S.measure.basic&&S.measure.basic.lotNo)||'',
  }));
  rec('参照データが読めなくても測定画面は開く',open.出ている,open.ロット);

  /* **記録が作られること**まで見る（§9.317）。画面が出ただけでは足りない
     ——以前はここで例外が飛び、`WL.records.reliablePut()`が走らなかった。 */
  const saved=await page.evaluate(async()=>{
   const id=S.measure&&S.measure.id;if(!id)return {有:false};
   const all=await WL.records.reliableAll();
   return {有:all.some(x=>x.id===id),件数:all.length};
  });
  rec('記録の初回保存まで進む（測定を始められる）',saved.有,JSON.stringify(saved));

  // ---- 2. 黙って続けない ----
  const a=await qi();
  rec('品質情報の札が「異常なし」にならない（画面が嘘をつかない）',
      a.読めません&&/読めません/.test(a.札),JSON.stringify(a).slice(0,110));
  rec('理由が文字で読める（測定は続けられる、と書く）',
      /読み込めません/.test(a.注記)&&/続けられます/.test(a.注記),a.注記.slice(0,90));
  // ---- 4. エラー文を記録へ入れない ----
  rec('エラー文を品質情報として記録しない',
      !/読み込めません|WinError/.test(a.本文)
      && await page.evaluate(()=>!/読み込めません|WinError/.test(String(WL.measureView.collect().qualityInfo||''))),
      a.本文.slice(0,40));

  // ---- 3. 品質だけ読めなかった応答でも同じ ----
  await page.unroute(CTX);
  await page.route(CTX,async r=>{
   const res=await r.fetch();let j={};
   try{j=await res.json()}catch(e){j={}}
   j.quality=[];j.diagnostics=Object.assign({},j.diagnostics,
     {quality_error:"[WinError 5] アクセスが拒否されました。",quality_path:'\\\\srv\\Read\\SIKADEF.sqlite3'});
   r.fulfill({status:200,contentType:'application/json',body:JSON.stringify(j)});
  });
  await page.evaluate(()=>WL.records.loadMeasurementContext(true));
  await idle();
  const c=await qi();
  rec('品質だけ読めなかったときも札と注記が出る',
      c.読めません&&/品質情報を読み込めません/.test(c.注記),JSON.stringify(c).slice(0,110));

  // ---- 5. 読み直して成功したら消える ----
  await page.unroute(CTX);
  await page.evaluate(()=>WL.records.loadMeasurementContext(true));
  await idle();
  const d=await qi();
  rec('読み直して成功したら注記は消える',!d.読めません&&!d.注記,JSON.stringify(d).slice(0,110));

  // ---- 6. 品質情報はロット番号と鋳造番号の両方で引く（§9.830） ----
  let asked='',rows=[{'発生設備':'E1','異常内容':'別のコイルのキズ'}],other=0;
  await page.route(CTX,async r=>{
   asked=r.request().url();const res=await r.fetch(),j=await res.json();
   j.quality=rows;j.diagnostics.quality_other_casting=other;
   await r.fulfill({response:res,json:j});
  });
  await page.evaluate(()=>{S.measure.basic.castingNo='CAST-7'});
  await page.evaluate(()=>WL.records.loadMeasurementContext(true));
  rec('測定画面はロットの鋳造番号も渡す',new URL(asked).searchParams.get('casting')==='CAST-7',asked);
  rows=[];other=2;
  await page.evaluate(()=>WL.records.loadMeasurementContext(true));
  const e6=await qi(),tip=await page.getAttribute('#qualityInfoBadge','title');
  rec('鋳造番号が違うと分かったら、前に出ていた別のコイルの異常は消える',e6.札==='異常なし'&&!/別のコイル/.test(e6.本文),JSON.stringify(e6));
  rec('除いた件数と理由を札の説明が言う',/鋳造番号の違う2件/.test(tip),tip);
  await page.unroute(CTX);

  // ---- 7. 確かめていないことを「異常情報なし」と書かない（§9.845）。札・記録・紙の3か所で見る ----
  let answer=null;
  await page.route(CTX,async r=>{
   if(answer==='down')return r.fulfill({status:500,contentType:'application/json',body:'{"error":"[WinError 5] 断られました"}'});
   const res=await r.fetch(),j=await res.json();
   delete j.diagnostics.quality_error;delete j.diagnostics.quality_waiting;delete j.diagnostics.quality_other_casting;
   j.quality=answer.rows||[];Object.assign(j.diagnostics,answer.diag);
   await r.fulfill({response:res,json:j});
  });
  /* まっさらな記録で開いた形にして、その答えで材料を読む → 札・記録に入る字・紙に出る字 */
  const openWith=async a=>{
   answer=a;
   await page.evaluate(async()=>{
    const m=S.measure;m.qualityInfo=WL.measureView.blankMeasure(m.source||{}).qualityInfo;delete m.snapshot;
    await WL.records.loadMeasurementContext(true);
   });
   return page.evaluate(()=>{
    const m=structuredClone(WL.measureView.collect());
    return {札:document.getElementById('qualityInfoBadge').textContent,注記:document.getElementById('qualityInfoNote').textContent,
     記録:m.qualityInfo};
   });
  };
  const none=s=>/異常情報なし|異常なし/.test(s);
  const bad=[];
  for(const [name,a] of [['写し待ち',{diag:{quality_waiting:'まだ手元へ写せていません'}}],['品質だけ読めない',{diag:{quality_error:'断られました'}}],
    ['材料が全部読めない','down'],['理由の無い0件（前の版の写し待ち）',{diag:{}}]]){
   const s=await openWith(a);
   rec(`${name}: 札も、記録に入る字も「異常なし」と言わない`,!none(s.札)&&/未確認/.test(s.記録)&&!none(s.記録),JSON.stringify(s));
   bad.push(await page.evaluate(()=>WL.measureView.collect().qualityInfo));
  }
  const ok0=await openWith({diag:{quality_other_casting:0}});
  rec('読めて0件なら、今までどおり「異常情報なし」',ok0.札==='異常なし'&&ok0.記録==='異常情報なし',JSON.stringify(ok0));

  // 写し終えたら、押さなくても出る。遅れて届いた異常は知らせる
  const w=await openWith({diag:{quality_waiting:'まだ手元へ写せていません'}});
  rec('写し待ちは「写し終えたら自動で出る」と言う',w.札==='確かめています'&&/自動/.test(w.注記)&&/続けられます/.test(w.注記),JSON.stringify(w));
  await page.evaluate(()=>{                       // 受信欄は②の、測定値の表の面にだけ見えている
   const el=document.getElementById('measureType');el.value='板厚・板幅';el.dispatchEvent(new Event('change',{bubbles:true}));
   WL.measureSteps.go('2');
  });
  await W.paint(page);
  await page.focus('#deviceInput');
  const held=await page.evaluate(()=>document.activeElement?.id);
  answer={rows:[{'発生設備':'E1','異常内容':'遅れて届いたキズ'}],diag:{quality_other_casting:0}};
  await W.until(page,()=>/遅れて届いたキズ/.test(document.getElementById('qualityInfo').value),null,{ms:15000,what:'品質情報が自動で出る'});
  const late=await qi();
  rec('写し終えたら、押さなくても異常が出る',late.札==='異常 1件'&&!late.注記,JSON.stringify(late));
  rec('遅れて届いた異常は知らせる（もう次の作業に移っている）',await page.evaluate(()=>/異常 1件/.test(document.body.innerText)&&/品質情報が届きました/.test(document.body.innerText)),'');
  const now=await page.evaluate(()=>document.activeElement?.id||'');
  rec('届いても受信欄のカーソルを奪わない',held==='deviceInput'&&now===held,`前 ${held} → 後 ${now}`);

  // 読めないまま保存した記録は、開き直すと取り直す
  await openWith({diag:{}});
  await page.evaluate(()=>{S.measure.qualityInfo='異常情報なし'});   // 前の版が残した形
  answer={rows:[{'異常内容':'開き直して見つかったキズ'}],diag:{quality_other_casting:0}};
  await page.evaluate(()=>WL.records.loadMeasurementContext(false));
  await W.until(page,()=>/開き直して見つかったキズ/.test(document.getElementById('qualityInfo').value),null,{ms:8000,what:'開き直しで取り直す'});
  rec('確かめられていない記録を開き直すと、品質情報を取り直す',/開き直して見つかったキズ/.test((await qi()).本文),'');
  // 前に出ていた異常は、次の読み込みが失敗しても消さない
  answer={diag:{quality_error:'断られました'}};
  await page.evaluate(()=>WL.records.loadMeasurementContext(true));
  rec('前に出ていた異常は、読み直しに失敗しても消さない',/開き直して見つかったキズ/.test(await page.evaluate(()=>WL.measureView.collect().qualityInfo)),'');
  await page.unroute(CTX);

  // 紙: 確かめていない記録を刷っても「異常情報なし」と刷らない
  const pid='CTXPAPER-'+Date.now().toString(36);
  await page.evaluate(async([id,q])=>{
   await WL.records.reliablePut(WL.measureView.ensureMeasureShape({id,status:'完了',updatedAt:new Date().toISOString(),registeredEquipment:'テスト設備A',
    basic:{lotNo:id},settings:{registeredEquipment:'テスト設備A'},measurements:{},qualityInfo:q,syncState:{status:'synced'}}));
   await WL.records.closeMeasureModal();
  },[pid,bad[0]]);
  await page.evaluate(id=>window.openReportForRecord(id),pid);
  await page.waitForSelector('#reportContent .rp-report-head-meta',{timeout:25000});await idle();
  const paper=await page.evaluate(()=>document.querySelector('#reportContent').textContent);
  rec('紙も「異常情報なし」と刷らず、未確認と書く',!none(paper)&&/未確認/.test(paper),(paper.match(/品質情報.{0,40}/)||[''])[0]);
  await page.evaluate(id=>WL.records.reliableDelete(id),pid).catch(()=>{});

  // 後片付け: この検証で作った記録を消す（§9.121）。
  await page.evaluate(async()=>{
   const id=S.measure&&S.measure.id;if(!id)return;
   try{await WL.records.deleteBackupRows([id])}catch(e){}
   try{await WL.records.reliableDelete(id)}catch(e){}
  });
 }catch(e){
  rec('FATAL',false,String(e&&e.message||e));
 }

}, {viewport:{width:1920,height:1080}});
