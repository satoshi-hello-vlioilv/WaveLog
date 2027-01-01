/* test_wrongdevice.js: 項目に合わない測定器の値を断ったら、入れていないことを必ず言う（§9.894）。
   物差し: 断る場面5つ × カーソルの場所2つで、①測定値が変わらない ②「記録していません」と言う ③「受けました」と言わない。 */
'use strict';
const {run}=require('./lib/harness.js');
const EQ='テスト設備A';
const CASES=[['板厚・板幅',[],'DT120+003.20',/デプスゲージの「3\.20」.*板厚はマイクロメータ、板幅はノギス/],
 ['バリ',[],'DT110+050.02',/ノギスの「50\.02」.*バリはマイクロメータ/],
 ['バリ',[],'DT120+003.20',/デプスゲージの「3\.20」.*バリはマイクロメータ/],
 ['バリ',['DT100+0.512'],'DT100+0.400',/マイクロメータの「0\.400」.*①の板厚（0\.512）より小さい.*DELETE/],
 ['板厚・板幅',[],'DT190+050.02',/測定器の「50\.02」.*読めませんでした/]];
run('test_wrongdevice: 合わない測定器の値を断ったら、入れていないことを必ず言う（§9.894）',async({page,rec,B,W,idle,paint})=>{
 await page.addInitScript(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 const row=(await (await fetch(B+'/api/table?'+new URLSearchParams({db:'SIKALOTNOW',table:'仕掛',page:1,page_size:1,include_hidden:1,
  filters:JSON.stringify([{column:'設備名',op:'contains',value:EQ}])}))).json()).rows[0];
 await page.evaluate(R=>WL.records.openMeasurement(R),row);await idle();await page.evaluate(()=>WL.measureSteps.go('2'));await idle();
 const type=async t=>{await page.evaluate(v=>{const el=document.getElementById('measureType');el.value=v;el.dispatchEvent(new Event('change',{bubbles:true}))},t);await idle()};
 const send=async raw=>{await page.keyboard.type(raw);await page.keyboard.press('Tab');await paint()};
 const at=sel=>page.evaluate(s=>document.querySelector(s).focus(),sel);
 const toasts=()=>page.evaluate(()=>[...document.querySelectorAll('.toast')].map(t=>t.textContent).join('｜'));
 const state=()=>page.evaluate(()=>document.getElementById('localState').textContent);
 const values=()=>page.evaluate(()=>JSON.stringify(S.measure.measurements));
 const MEMO='#qualityOpGrid input,#qualityOpGrid textarea';
 for(const [t,first,raw,want] of CASES)for(const [where,sel] of [['受信欄','#deviceInput'],['品質メモ',MEMO]]){
  await type(t);await at('#deviceInput');for(const r of first)await send(r);
  await page.evaluate(()=>document.querySelectorAll('.toast').forEach(x=>x.remove()));
  const was=await values();
  await at(sel);await send(raw);const said=await toasts();
  rec(`${t}へ ${raw}（カーソルは${where}）`,(await values())===was&&/測定値を記録していません/.test(said)&&want.test(said)&&!/受けました/.test(said),said||'（何も言わない）');
  rec(`${t}へ ${raw}（カーソルは${where}）: 断りの理由を保存の状態の札へ書かない`,!/マイク|ノギス|デプス|エラー|マイナス|より小さい/.test(await state()),await state());
 }
 /* 断ったあと、合う測定器で測り直したら、値が入って「記録していません」は消える。 */
 await type('板厚・板幅');await at('#deviceInput');await send('DT120+003.20');
 rec('前提: 断りが出ている',/記録していません/.test(await toasts()));
 await send('DT110+050.02');
 rec('合う測定器の値が入ったら、断りの知らせは消える',!/記録していません/.test(await toasts())&&(await values()).includes('50.02'),await toasts());
},{mode:'edit',viewport:{width:1728,height:1030}});
