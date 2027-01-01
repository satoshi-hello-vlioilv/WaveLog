/* 1台の設備の勤務区分の時刻が読めなくても、全設備の空き状況はほかの設備を出し、読めない設備は理由を言う（§9.899）。
   前: 1台のせいで問い合わせぜんぶが500になり、どの設備の空きも見られなかった。 */
const {run}=require('./lib/harness.js');
const EQ='テスト設備A';
run('読めない設備があっても空き状況を出す（§9.899）',async({page,rec,B,W,idle})=>{
 await page.addInitScript(e=>{localStorage.setItem('AccessMeasurementConfiguredEquipment',e);localStorage.setItem('AccessMeasurementUserId','tester')},EQ);
 const raw=async(t,b)=>{const r=await fetch(`${B}/api/master-table/${encodeURIComponent(t)}`,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({user_id:'tester',...b})});
  const j=await r.json();if(r.status!==200)throw new Error(`${t}: ${j.error}`);return j.id};
 const pat=await raw('勤務体系マスタ',{名称:'読めない体系','表示順':-1,'有効':-1});
 await raw('勤務体系設備マスタ',{'勤務体系ID':pat,'設備名':EQ});
 await raw('勤務区分マスタ',{'勤務体系ID':pat,'名称':'日勤','開始時刻':'朝','終了時刻':'17:00','表示順':1,'有効':-1});
 const r=await fetch(B+'/api/schedule/overview'),j=await r.json(),rows=j.equipment||[];
 const bad=rows.filter(x=>x.problem),ok=rows.filter(x=>!x.problem);
 rec('読めないのは1台だけで、ほかの設備は今までどおり答える',r.status===200&&bad.length===1&&bad[0].equipment===EQ&&ok.length>=1,JSON.stringify({s:r.status,bad:bad.map(x=>x.equipment),ok:ok.length,e:j.error}));
 rec('読めない設備は、残りを 0 件と言わない',bad.length===1&&bad[0].pendingCount===null&&bad[0].pendingMinutes===null,JSON.stringify(bad[0]));
 // 全体の盤はスケジュールモードの画面
 await fetch(B+'/api/access-mode',{method:'POST',headers:{'Content-Type':'application/json'},body:'{"mode":"schedule"}'});
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 await page.click('#openSchedule');await idle();
 await page.evaluate(()=>[...document.querySelectorAll('.sc-mode-toggle-btn')].find(b=>/全体/.test(b.textContent)).click());await idle();
 const q=`.sc-board-row[data-equipment="${EQ}"]`;
 await W.until(page,()=>document.querySelectorAll('.sc-board-row').length>1,null,{ms:8000,what:'空き状況の行'});
 const v=await page.evaluate(q=>{const e=document.querySelector(q);return {t:e.innerText,free:/空き/.test(e.innerText),all:[...document.querySelectorAll('.sc-board-row')].length}},q);
 rec('盤はその行で「読めません」と理由・直す所を言い、「空き」と言わない',/読めません/.test(v.t)&&/朝/.test(v.t)&&/勤務体系/.test(v.t)&&!v.free,JSON.stringify(v));
 if(process.env.WAVELOG_SHOT)await page.screenshot({path:process.env.WAVELOG_SHOT});
},{mode:'edit',viewport:{width:1536,height:864}});
