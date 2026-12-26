/* test_splitread.js: 子ロットを読めなかったのを「仕掛に無い」と残さない・親の幅で条を判定しない（§9.860）。
   物差し: 分割ありのロット（親 1000・子 500 と 480）を、子ロットの読み取りを失敗させて開き、
     ① 条の幅の基準に、親の幅（1000）が出ない ② 読めなかったことと次の読み直しを字で言う ③ 記録に「無い」と残さない
     ④ 読めるように戻れば、子ロットの基準になる ⑤ 前の版が「無い」と残した記録は、開くと当て直して測定済みの条も判定し直す
     ⑥ 本当に仕掛に無い子ロットは「仕掛に無し」と言い、親の幅で判定しない ⑦ 予定へ入れるときも「無い」と「読めない」を分ける
     ⑧ 刃組で決めた条の並びを読めないとき、既定の並びを当てない（§9.862） */
'use strict';
const {run}=require('./lib/harness.js');
const API='http://127.0.0.1:5029',EQ='テスト設備A',LOT='L9000';
/* 子ロットの基準（製造板幅・製造公差）。親は分割前の幅。 */
const SPEC={
 L9000:{w:1000,p:1,m:0,n:2},
 L90001:{w:500,p:0.2,m:0,n:1},
 L90002:{w:480,p:0.2,m:0,n:1},
};
const addSpec=row=>{
 const s=SPEC[String(row&&row['ロット番号']||'')];if(!s)return row;
 return Object.assign(row,{'製造板幅':s.w,'板幅公差_製造_ﾌﾟﾗｽ':s.p,'板幅公差_製造_ﾏｲﾅｽ':s.m,
  '製造板厚':1.0,'板厚公差_製造_ﾌﾟﾗｽ':0.05,'板厚公差_製造_ﾏｲﾅｽ':0.05,'BOX設計_横割数':s.n});
};

run('test_splitread: 子ロットを読めなかったとき（§9.860）', async ({page,rec,W,idle})=>{
 let bad=false,gone='';
 await page.route('**/api/table?*',async route=>{
  const u=decodeURIComponent(route.request().url());
  if(bad&&/"op":"(starts|eq)"/.test(u)&&/L9000/.test(u)&&!/include_hidden/.test(u))return route.fulfill({status:500,contentType:'application/json',body:'{"error":"試験: 仕掛を読めない"}'});
  const res=await route.fetch();let j;
  try{j=await res.json()}catch(e){return route.fulfill({response:res})}
  if(Array.isArray(j.rows)){if(gone)j.rows=j.rows.filter(r=>String(r['ロット番号']||'')!==gone);j.rows.forEach(addSpec)}
  if(Array.isArray(j.columns))['製造板幅','板幅公差_製造_ﾌﾟﾗｽ','板幅公差_製造_ﾏｲﾅｽ','製造板厚','板厚公差_製造_ﾌﾟﾗｽ','板厚公差_製造_ﾏｲﾅｽ']
   .forEach(c=>{if(!j.columns.includes(c))j.columns.push(c)});
  return route.fulfill({response:res,json:j});
 });
 await page.addInitScript(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
 const boot=async()=>{await page.goto(API+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await page.waitForSelector('#grid td[data-col]',{timeout:25000});await idle()};
 const rowOf=()=>page.evaluate(async lot=>((await (await fetch('/api/table?'+new URLSearchParams({db:'SIKALOTNOW',table:'仕掛',page:1,page_size:5,include_hidden:1,
  filters:JSON.stringify([{column:'ロット番号',op:'eq',value:lot}])}))).json()).rows||[])[0],LOT);
 const open=async()=>{
  const row=await rowOf();
  await page.evaluate(r=>{window.zzOpen=WL.records.openMeasurement(r).catch(e=>console.log('開けない: '+e.message))},row);
  await idle();
  /* 「子ロットが仕掛に見つかりません」の窓が出たら、そのまま続ける */
  await page.evaluate(()=>{const m=document.getElementById('appConfirmModal'),b=m&&!m.hidden&&m.querySelector('.is-confirm,#appConfirmOk,.primary');if(b)b.click()});
  await page.evaluate(()=>window.zzOpen);await idle();
 };
 const see=()=>page.evaluate(()=>{const st=S.measure.settings;return {
  幅:[0,1].map(j=>WL.measureInput.toleranceDetail('width',j,'板厚・板幅')?.range?.[0]??null),厚:WL.measureInput.toleranceDetail('thickness',0,'板厚・板幅')?.range?.[0]??null,
  残した:(st.splitSourcesCache||[]).filter(x=>x.missing).length,字:(document.getElementById('splitGrid')||{}).textContent.replace(/\s+/g,' ').trim(),
  知らせ:[...document.querySelectorAll('#toastArea .toast')].map(e=>e.textContent.trim()).join('／'),表:(document.querySelector('.split-tolerance-legend')||{}).textContent||''}});
 const child=x=>JSON.stringify(x.幅)==='[500,480]';

 /* ---------- ①②③④ 読めないまま開く ---------- */
 await boot();bad=true;await open();let x=await see();
 rec('読めないあいだ、条の幅の基準に親の幅を出さない',x.幅.every(v=>v===null),JSON.stringify(x.幅));
 rec('板厚は親の基準のまま（分割で変わらない）',x.厚!==null,String(x.厚));
 rec('読めなかったこと・判定しないこと・読み直す時を字で言う',/読めませんでした/.test(x.字)&&/判定しません/.test(x.字)&&/秒後に読み直します/.test(x.字)&&/子ロットの幅・公差を読めませんでした/.test(x.知らせ),x.字.slice(0,120));
 rec('読めなかった答えを、記録に「無い」と残さない',x.残した===0,`${x.残した}件`);
 if(process.env.WAVELOG_SHOT){await page.evaluate(()=>document.getElementById('splitGrid').scrollIntoView({block:'center'}));await page.screenshot({path:process.env.WAVELOG_SHOT+'/splitread.png'})}
 bad=false;await page.click("[data-split-reread]",{timeout:3000}).catch(()=>{});await idle();x=await see();
 rec('読めるように戻れば、子ロットの基準になる',child(x),JSON.stringify(x.幅));

 /* ---------- ⑤ 前の版が「無い」と残した記録 ---------- */
 await page.evaluate(async()=>{const m=S.measure,st=m.settings;
  st.splitSourcesCache=st.splitSourcesCache.map(s=>({lot:s.lot,count:s.count,width:'',missing:true}));st.splitGroups.forEach(g=>{g.base=null;g.tol=null;g.missing=true});
  m.measurements.width[0][0]=500.1;m.measurements.width[0][1]=470;m.updatedAt=new Date().toISOString();await WL.records.reliablePut(m)});
 await boot();await open();
 await W.until(page,()=>!(S.measure.settings.splitSourcesCache||[]).some(s=>s.missing),null,{ms:8000,what:'前の版の「無い」を当て直す'});await idle();x=await see();
 rec('前の版が「無い」と残した記録は、開くと子ロットの基準になる',child(x),JSON.stringify(x.幅));
 const ng=await page.evaluate(()=>[0,1].map(j=>{const [a,b]=WL.measureInput.toleranceDetail('width',j,'板厚・板幅').range,v=S.measure.measurements.width[0][j];return v<a||v>b}));
 rec('測定済みの条も、子ロットの幅で答えが出る（500.1＝合・470＝否）',JSON.stringify(ng)==='[false,true]'&&/判定し直しています/.test(x.知らせ),JSON.stringify(ng));

 /* ---------- ⑦ 予定へ入れるとき ---------- */
 const kids=()=>rowOf().then(r=>page.evaluate(async row=>(await WL.split.childRowsForRow(row)).map(k=>[k.missing,!!k.unread]),r));
 await boot();bad=true;const k1=await kids();bad=false;gone='L90002';await boot();const k2=await kids();
 rec('予定へ入れるとき、読めない子ロットを「無い」と言わない',JSON.stringify(k1)==='[[false,true],[false,true]]',JSON.stringify(k1));
 rec('予定へ入れるとき、本当に無い子ロットは「無い」と言う',JSON.stringify(k2)==='[[false,false],[true,false]]',JSON.stringify(k2));

 /* ---------- ⑥ 本当に仕掛に無い ---------- */
 await page.evaluate(async()=>{const a=await WL.records.reliableAll();for(const m of a)if(/L9000/.test(m.basic.lotNo))await WL.records.reliableDelete(m.id)});
 await boot();await open();x=await see();
 rec('仕掛に無い子ロットの条は、親の幅で判定しない（在る子ロットは判定する）',x.幅[0]===500&&x.幅[1]===null,JSON.stringify(x.幅));

 /* ---------- ⑧ 刃組で決めた条の並び（480 → 500 の順）を読めない ---------- */
 const post=(u,b)=>fetch(API+u,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(b)}).then(r=>r.json());
 await post('/api/bladeset/strip-design',{equipment:EQ,lot:LOT,strips:2,groups:[{lot:'L90002',count:1,width:480},{lot:'L90001',count:1,width:500}],user_id:'tests'});
 let noDesign=true;gone='';
 await page.route('**/api/bladeset/strip-design?*',r=>noDesign?r.fulfill({status:500,contentType:'application/json',body:'{"error":"試験: 条の設計を読めない"}'}):r.continue());
 await page.evaluate(async()=>{const a=await WL.records.reliableAll();for(const m of a)if(/L9000/.test(m.basic.lotNo))await WL.records.reliableDelete(m.id)});
 await boot();await open();x=await see();
 rec('刃組で決めた並びを読めないあいだ、既定の並びで判定しない',x.幅.every(v=>v===null)&&/刃組で決めた条の並びを読めませんでした/.test(x.字),JSON.stringify(x.幅)+' '+x.字.slice(0,60));
 noDesign=false;if(await page.$('[data-split-reread]'))await page.click('[data-split-reread]');await idle();x=await see();
 rec('読めたら、刃組で決めた並びの幅で判定する',JSON.stringify(x.幅)==='[480,500]',JSON.stringify(x.幅));
},{mode:'edit'});
