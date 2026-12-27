/* test_oplimit.js: 設備マスタの最大ライン速度と、数の決まりのマスタ連携（§9.231）
   ============================================================
   利用者の指示:
     ①「設備マスタに最大ライン速度を追加」
     ②「操業データ項目の『数の決まり』の部分で、MIN-MAXなどの入力値を
        決めるところで、マスタからのデータともリンクできるようにして
        ください。特に設備マスタの追加する最大ライン速度や最大条数は
        リンクをさせたい部分です」

   ここで固定すること:
    - 設備マスタに`[最大ライン速度]`があり、画面から入れて一覧に単位つきで出る
    - 設定窓の「上下限の出どころ」で**マスタを選ぶと手打ちの欄が使えなくなる**
      （押せるのに効かない欄を残さない・§CLAUDE 4）
    - **いまの値・単位・設備名を文字で出す**（§CLAUDE 6）
    - 出どころは**保存で消えない**（`item_upsert`は全列を書く・§9.212 ②）
    - **値の入っていない設備では上限が掛からない**（引けない値を0にしない）
    - 測定画面の案内は`ruleText()`の1本なので、**出どころの呼び名まで出る**
   ============================================================ */
'use strict';
const {run}=require('./lib/harness.js');
const B='http://127.0.0.1:5029';
const TAG='lim-'+Date.now().toString(36);
const post=(p,x)=>fetch(B+p,{method:'POST',headers:{'Content-Type':'application/json'},
  body:JSON.stringify(x)}).then(async r=>({st:r.status,body:await r.json().catch(()=>({}))}));
const get=p=>fetch(B+p).then(r=>r.json());
const EQ='テスト設備A',EQ2='テスト設備B';
const SRC='equipment.maxLineSpeed';

run('test_oplimit: 設備マスタの最大ライン速度と、数の決まりのマスタ連携（§9.231）', async ({page,rec,B,W,idle,paint,errs,browser})=>{
 /* 後始末のための控え。**設備マスタの更新は全置換**なので、1つだけ送ると
    区分・最大条数・標準時間が消える——丸ごと控えて丸ごと戻す。 */
 let eqBackup=null,itemId=null;
 try{
  await post('/api/access-mode',{mode:'edit'});
  const eqs=await get('/api/equipment-master');
  const row=(eqs.items||[]).find(x=>x.name===EQ);
  if(!row)throw new Error('検証用の設備が見つかりません: '+EQ);
  eqBackup={id:row.id,name:row.name,kind:row.kind,maxStrips:row.maxStrips,
            standardMinutes:row.standardMinutes,maxLineSpeed:row.maxLineSpeed};
  rec('前提: 最大ライン速度は未設定から始める（設定してあると「入れられた」が確かめられない）',
      String(row.maxLineSpeed||'')==='',JSON.stringify(row.maxLineSpeed));

  await page.goto(B+'/',{waitUntil:'domcontentloaded'});
  await page.waitForSelector('#openMasterMaint',{timeout:30000});
  await page.waitForFunction(()=>!document.getElementById('appBoot'),null,{timeout:30000});
  await page.click('#openMasterMaint');
  await page.waitForSelector('#masterMaintNav [data-master]',{timeout:20000});
  await page.evaluate(v=>{try{localStorage.setItem('AccessMeasurementUserId',v)}catch(e){}},'tests');

  /* ==========================================================
     ① 設備マスタ 最大ライン速度（利用者の指示）
     ========================================================== */
  await page.click('#masterMaintNav [data-master="equipment"]');
  await page.waitForFunction(()=>document.querySelectorAll('#masterMaintList .mm-row:not(.head)').length>0,
    null,{timeout:20000});
  const heads=await page.$$eval('#masterMaintList .mm-row.head .mm-th,#masterMaintList .mm-row.head span',
    es=>es.map(s=>s.textContent.trim()));
  rec('一覧に最大ライン速度の列がある（詳細の欄と同じ呼び名・§9.598 1i）',heads.some(h=>/最大ライン速度/.test(h)),heads.join('/'));
  const cellOf=n=>page.evaluate(name=>{
   const hs=[...document.querySelectorAll('#masterMaintList .mm-row.head .mm-th,#masterMaintList .mm-row.head span')]
     .map(s=>s.textContent.trim());
   const i=hs.findIndex(h=>/最大ライン速度/.test(h));
   const r=[...document.querySelectorAll('#masterMaintList .mm-row:not(.head)')]
     .find(x=>x.children[0]?.textContent.trim()===name);
   return (r&&i>=0)?r.children[i]?.textContent.trim():null;
  },n);
  rec('未設定の設備は「未設定」と出る（空欄で黙らない・§CLAUDE 4）',
      (await cellOf(EQ))==='未設定',String(await cellOf(EQ)));
  /* 画面から入れる。**行を押すと編集の窓が開く**（§9.250 ⑦、利用者の指示
     「設備マスタは文字が多くUIの幅も無駄に長いのでもっとコンパクトに
      するために、表をメインに、修正は他と同じようにモーダルで」）。
     ここは以前「上のフォームで直接入れる形のまま」を固定していたが、
     **網は新しい約束へ書き直す**（§9.200）。 */
  await page.evaluate(n=>{const r=[...document.querySelectorAll('#masterMaintList .mm-row:not(.head)')]
    .find(x=>x.children[0]?.textContent.trim()===n);if(r)r.click()},EQ);
  await page.waitForFunction(n=>document.querySelector('#maintEditorForm [data-field="name"]')?.value===n,
    EQ,{timeout:10000});
  rec('行を押すと編集の窓が開き、最大ライン速度の欄がその中にある',
      await page.evaluate(()=>!!document.querySelector('#maintEditorForm [data-field="maxLineSpeed"]')));
  await page.fill('#maintEditorForm [data-field="maxLineSpeed"]','350');
  await page.click('#maintEditorSave');
  await page.waitForFunction(()=>{const m=document.getElementById('maintEditorModal');return !m||m.hidden},
    null,{timeout:10000}).catch(()=>{});
  await page.waitForFunction(n=>{
   const hs=[...document.querySelectorAll('#masterMaintList .mm-row.head .mm-th,#masterMaintList .mm-row.head span')]
     .map(s=>s.textContent.trim());
   const i=hs.findIndex(h=>/最大ライン速度/.test(h));
   const r=[...document.querySelectorAll('#masterMaintList .mm-row:not(.head)')]
     .find(x=>x.children[0]?.textContent.trim()===n);
   return !!r&&i>=0&&/350/.test(r.children[i]?.textContent||'');
  },EQ,{timeout:15000});
  rec('画面から入れると一覧に単位つきで出る（350 m/min）',
      /^350\s*m\/min$/.test(await cellOf(EQ)),String(await cellOf(EQ)));
  const after=(await get('/api/equipment-master')).items.find(x=>x.name===EQ);
  rec('マスタへ保存されている',Number(after&&after.maxLineSpeed)===350,JSON.stringify(after&&after.maxLineSpeed));

  /* ==========================================================
     ② 数の決まりの出どころ
     ========================================================== */
  const made=await post('/api/operation-item-master',{user_id:'tests',equipment:EQ,
    group:'ライン'+TAG,name:'ライン速度'+TAG,type:'正の数',decimals:1,max:99,
    place:'準備',span:4,unit:'m/min'});
  itemId=made.body&&made.body.id;
  if(!itemId){
   const all=await get('/api/operation-item-master?equipment='+encodeURIComponent(EQ));
   const hit=(all.items||[]).find(x=>x.name==='ライン速度'+TAG);
   itemId=hit&&hit.id;
  }
  rec('前提: 数の項目を1つ作れた',!!itemId,String(itemId));

  await page.click('#masterMaintNav [data-master="opItem"]');
  await page.waitForSelector('.op-board',{timeout:20000});
  /* 盤は設備で絞れる。**この設備を選ぶ**——選ばないと「いまの値」が
     引けず、案内の文が変わる（そこも下で確かめる）。 */
  await page.click(`#masterMaintList .mm-scopebar [data-mm-scope="${EQ}"]`).catch(()=>{});   // 対象の札（§9.602。前は #opEqPick）
  await page.waitForFunction(id=>!!document.querySelector(`.op-tile[data-op-id="${id}"]`),
    String(itemId),{timeout:20000});
  const openModal=async()=>{
   await page.evaluate(id=>{const t=document.querySelector(`.op-tile[data-op-id="${id}"]`);if(t)t.click()},
     String(itemId));
   await page.waitForFunction(()=>{const m=document.getElementById('opItemModal');return !!m&&!m.hidden},
     null,{timeout:10000});
   await page.waitForSelector('#opModalForm .op-form-sec[data-op-sec="data"]',{timeout:8000});
   /* 「細かい設定」の畳みを開く（§9.587）。開け閉めは窓が覚えるので、1回でよい。 */
   await page.evaluate(()=>document.querySelectorAll('#opItemModal details[data-op-more]:not([open])').forEach(d=>{d.open=true}));
   await page.waitForSelector('#opdMaxFrom',{timeout:10000});
  };
  await openModal();
  const before=await page.evaluate(()=>({
   ある:!!document.getElementById('opdMaxFrom')&&!!document.getElementById('opdMinFrom'),
   既定:document.getElementById('opdMaxFrom').value,
   打てる:!document.getElementById('opdMax').disabled,
   案内:(document.querySelector('#opdMaxFrom')?.closest('label')?.querySelector('.op-form-note')?.textContent||'').trim(),
   候補:[...document.getElementById('opdMaxFrom').options].map(o=>o.textContent.trim())}));
  rec('「上下限の出どころ」の欄が最小・最大の両方にある',before.ある);
  rec('既定は「自分で決める」（今までの設定を勝手に変えない）',
      before.既定===''&&/この行に書いた数/.test(before.案内),JSON.stringify(before));
  rec('既定では最大の欄を手で打てる',before.打てる);
  rec('候補は設備マスタの2つ（語彙はサーバーが答える）',
      before.候補.some(t=>/最大ライン速度/.test(t))&&before.候補.some(t=>/最大条数/.test(t)),
      before.候補.join('/'));

  await page.selectOption('#opdMaxFrom',SRC);
  await page.waitForFunction(()=>document.getElementById('opdMax')?.disabled===true,null,{timeout:10000});
  const picked=await page.evaluate(()=>({
   打てる:!document.getElementById('opdMax').disabled,
   案内:(document.querySelector('#opdMaxFrom')?.closest('label')?.querySelector('.op-form-note')?.textContent||'').trim(),
   見本全体:(document.getElementById('opModalPreview')?.textContent||'')}));
  rec('マスタを選ぶと手打ちの欄は使えなくなる（効かない欄を残さない・§CLAUDE 4）',!picked.打てる);
  rec('案内に出どころ・設備名・いまの値・単位が出る（§CLAUDE 6）',
      /設備マスタ 最大ライン速度/.test(picked.案内)&&picked.案内.includes(EQ)
      &&/350/.test(picked.案内)&&/m\/min/.test(picked.案内),picked.案内);
  /* 決まり書きは**`?`の浮き出しへ畳んだ**（§9.288 ④、利用者の指示「左側の
     エリアは死にエリアになっています。左側で有益なのは実際の見た目の
     プレビューくらい」）。**消したのではなく畳んだ**（§9.234 ①）ので、
     網も畳んだ先を開いて見る——「見本の帯に文字がある」を見る網に戻すと、
     ④で決めた「1回読めば足りる説明は広い場所を占めない」が守れない。 */
  const quick=await page.evaluate(()=>{const b=document.getElementById('opPrevInfoBtn');b.click();const shown=!!document.getElementById('opPrevInfoPop');
   document.body.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true,cancelable:true}));
   const left=!!document.getElementById('opPrevInfoPop');if(left)b.click();return {shown,left,still:!!document.getElementById('opPrevInfoBtn')?.offsetWidth}});
  rec('見本の素性は、開いた直後の Esc でも閉じる（設定窓は開いたまま・§9.866）',quick.shown&&!quick.left&&quick.still,JSON.stringify(quick));
  const facts=await page.evaluate(async()=>{
   document.getElementById('opPrevInfoBtn')?.click();
   await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));
   const pop=document.getElementById('opPrevInfoPop');
   const t=pop?pop.textContent:'';
   document.getElementById('opPrevInfoBtn')?.click();      /* 畳んでおく */
   return {ある:!!pop,文:t};
  });
  rec('見本の素性は`?`で開ける（消さずに畳んである・§9.234 ①）',facts.ある,
      picked.見本全体.slice(0,120));
  rec('見本の決まり書きにも出どころつきで出る（測定画面と同じ1本を通る）',
      /350 以下（設備マスタ 最大ライン速度）/.test(facts.文),
      facts.文.slice(0,160));

  await page.click('#opdSave');
  await page.waitForFunction(()=>{const m=document.getElementById('opItemModal');return !m||m.hidden},
    null,{timeout:15000});
  const saved=(await get('/api/operation-item-master?equipment='+encodeURIComponent(EQ)))
    .items.find(x=>String(x.id)===String(itemId));
  rec('保存すると出どころがマスタへ入る',saved&&saved.maxFrom===SRC,JSON.stringify(saved&&saved.maxFrom));

  /* **開き直しても残ること**——`item_upsert`は全列を書くので、送り漏れが
     あると「保存した瞬間は効いているのに次に開くと消えている」になる
     （§9.113／§9.212 ②で3回踏んでいる形）。ここでは**出どころに触らず
     別の欄だけ**保存して、巻き添えで消えないことを見る。 */
  await openModal();
  const reopened=await page.evaluate(()=>({
   出どころ:document.getElementById('opdMaxFrom').value,
   打てる:!document.getElementById('opdMax').disabled}));
  rec('開き直しても出どころが選ばれたまま',reopened.出どころ===SRC&&!reopened.打てる,
      JSON.stringify(reopened));
  /* 覚え書きは①の末尾（§9.299。段は廃止した）。 */
  await page.waitForSelector('#opdNote',{timeout:10000});
  await page.fill('#opdNote','出どころの巻き添えを見るためのメモ');
  await page.click('#opdSave');
  await page.waitForFunction(()=>{const m=document.getElementById('opItemModal');return !m||m.hidden},
    null,{timeout:15000});
  const kept=(await get('/api/operation-item-master?equipment='+encodeURIComponent(EQ)))
    .items.find(x=>String(x.id)===String(itemId));
  rec('別の欄を保存しても出どころは消えない（全列書き込みの巻き添えにしない）',
      kept&&kept.maxFrom===SRC,JSON.stringify(kept&&kept.maxFrom));

  /* ---- 測定画面が読む形（`form_for_equipment`） ---- */
  const form=await get('/api/operation-form?equipment='+encodeURIComponent(EQ));
  const fr=(form.items||[]).find(x=>String(x.id)===String(itemId));
  rec('測定画面へは引き直した値が届く（項目に書いた99ではなく350）',
      fr&&Number(fr.max)===350,JSON.stringify(fr&&{max:fr.max,label:fr.maxFromLabel}));
  rec('出どころの呼び名も届く（画面が推測しない）',
      fr&&fr.maxFromLabel==='設備マスタ 最大ライン速度',JSON.stringify(fr&&fr.maxFromLabel));

  /* ---- 値の入っていない設備 ---- */
  await post('/api/operation-item-master/update',{user_id:'tests',id:itemId,
    equipment:'*',group:'ライン'+TAG,name:'ライン速度'+TAG,type:'正の数',decimals:1,max:99,
    place:'準備',span:4,unit:'m/min',maxFrom:SRC});
  const form2=await get('/api/operation-form?equipment='+encodeURIComponent(EQ2));
  const fr2=(form2.items||[]).find(x=>String(x.id)===String(itemId));
  rec('前提: 値の入っていない設備でもその項目は出る',!!fr2,String(!!fr2));
  rec('値の入っていない設備では上限が掛からない（引けない値を0にしない）',
      fr2&&(fr2.max===null||fr2.max===undefined),JSON.stringify(fr2&&fr2.max));
  rec('引けなかったことは名前で言う（画面が理由を書けるように）',
      fr2&&fr2.maxFromMissing===true,JSON.stringify(fr2&&fr2.maxFromMissing));

  /* ---- 自分で決めるへ戻す ---- */
  await page.click('#masterMaintNav [data-master="opItem"]');
  await page.waitForSelector('.op-board',{timeout:20000});
  await page.click(`#masterMaintList .mm-scopebar [data-mm-scope="${EQ}"]`).catch(()=>{});   // 対象の札（§9.602。前は #opEqPick）
  await page.waitForFunction(id=>!!document.querySelector(`.op-tile[data-op-id="${id}"]`),
    String(itemId),{timeout:20000});
  await openModal();
  await page.selectOption('#opdMaxFrom','');
  await page.waitForFunction(()=>document.getElementById('opdMax')?.disabled===false,null,{timeout:10000});
  const back=await page.evaluate(()=>({
   打てる:!document.getElementById('opdMax').disabled,
   案内:(document.querySelector('#opdMaxFrom')?.closest('label')?.querySelector('.op-form-note')?.textContent||'').trim()}));
  rec('「自分で決める」へ戻すと手打ちの欄が戻る',
      back.打てる&&/この行に書いた数/.test(back.案内),JSON.stringify(back));
 }catch(e){
  rec('FATAL',false,String(e&&e.message||e));
 }finally{
  /* 後始末（§9.121）。**落ちても消す**——残った項目は次の実行の盤に
     並び、`test_msteps`の「記録した値」の分母を変える。 */
  try{if(itemId)await post('/api/operation-item-master/delete',{user_id:'tests',id:itemId})}catch(e){}
  try{if(eqBackup)await post('/api/equipment-master/update',{user_id:'tests',...eqBackup})}catch(e){}
 }
}, {viewport:{width:1920,height:1080}});
