/* test_overwrite.js: 測定器の転送が、前の丈の値を黙って上書きしない（§9.883）。
   物差し: 丈を切り替えずに次の丈を測った場面で、①上書きを字で知らせるか ②何が何に変わったかを言うか ③1押しで全部戻るか。
   転送は実機と同じくキーボードだけで送る（焦点はこちらから触らない）。 */
'use strict';
const {run}=require('./lib/harness.js');
const EQ='テスト設備A';
run('test_overwrite: 転送が前の値を黙って上書きしない（§9.883）',async({page,rec,B,W,idle})=>{
 await page.addInitScript(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 const row=(await (await fetch(B+'/api/table?'+new URLSearchParams({db:'SIKALOTNOW',table:'仕掛',page:1,page_size:1,include_hidden:1,
  filters:JSON.stringify([{column:'設備名',op:'contains',value:EQ}])}))).json()).rows[0];
 await page.evaluate(R=>WL.records.openMeasurement(R),row);await idle();
 await page.evaluate(()=>{const h=document.getElementById('horizontalCount');h.value='4';h.dispatchEvent(new Event('change',{bubbles:true}))});await idle();
 await page.evaluate(()=>WL.measureSteps.go('2'));await idle();
 const pick=async(id,v)=>{await page.evaluate(([i,x])=>{const el=document.getElementById(i);if(typeof x==='number')el.selectedIndex=x;else el.value=x;
  el.dispatchEvent(new Event('change',{bubbles:true}))},[id,v]);await idle();};
 const send=async list=>{for(const raw of list){await page.keyboard.type(raw);await page.keyboard.press('Tab');await idle()}};
 const values=key=>page.evaluate(k=>S.measure.measurements[k].slice(0,2).map(r=>r.slice(0,4).join(' ').trim()),key);
 const notice=()=>page.evaluate(()=>{const t=[...document.querySelectorAll('.toast:not(.out)')].find(x=>/上書き/.test(x.textContent));
  return t?{text:t.textContent,act:!!t.querySelector('.toast-act')}:null});
 const undo=async()=>{const b=await page.$('.toast:not(.out) .toast-act');if(!b)return false;await b.click();await idle();return true};
 const W4=(...v)=>v.map(x=>'DT110+0'+x);

 await pick('measureType','板厚・板幅');await pick('lengthPos',0);
 await send(W4('50.02','49.98','50.01','50.03'));
 const first=(await values('width'))[0];
 rec('前提: 丈の1本目の4条が入る',first==='50.02 49.98 50.01 50.03',first);
 rec('空いている欄へ入れるあいだは何も知らせない',(await notice())===null,JSON.stringify(await notice()));

 /* 丈を切り替え忘れて、次の丈を2条測った。 */
 await send(W4('49.91'));
 const n1=await notice();
 rec('1件目の上書きで、すぐ知らせる',!!n1,JSON.stringify(n1));
 rec('知らせは 前の値→いまの値 と丈・条を言う',!!n1&&/50\.02/.test(n1.text)&&/49\.91/.test(n1.text)&&/1条/.test(n1.text),JSON.stringify(n1));
 rec('知らせのあとも測定器から続けて受けられる',await page.evaluate(()=>document.activeElement?.id)==='deviceInput','');
 await send(W4('49.92'));
 const n2=await page.evaluate(()=>[...document.querySelectorAll('.toast:not(.out)')].filter(x=>/上書き/.test(x.textContent)).map(x=>x.textContent));
 rec('続けて上書きしても知らせは1枚（件数が増える）',n2.length===1&&/2/.test(n2[0]),JSON.stringify(n2));
 await undo();
 rec('「元に戻す」で、続けて上書きした全部が前の値へ戻る',(await values('width'))[0]===first,(await values('width'))[0]);
 rec('戻したあとも測定器から続けて受けられる',await page.evaluate(()=>document.activeElement?.id)==='deviceInput','');
 await pick('lengthPos',1);await send(W4('49.91','49.92'));
 const both=await values('width');
 rec('丈を切り替えて測り直すと、両方の丈がそろう',both[0]===first&&both[1]==='49.91 49.92',JSON.stringify(both));
 rec('空いている欄へ入ったら、前の知らせの続きにしない',(await notice())===null,JSON.stringify(await notice()));

 /* 板厚（丈ごとに3点）でも同じ。 */
 await pick('lengthPos',0);await send(['DT100+001.002','DT100+000.999','DT100+001.001','DT100+000.950']);
 const t=await notice();
 rec('板厚（OS・CL・DS の3点）でも知らせる',!!t&&/板厚/.test(t.text)&&/1\.002/.test(t.text),JSON.stringify(t));
 await undo();
 rec('板厚も戻る',(await values('thickness'))[0]==='1.002 0.999 1.001',(await values('thickness'))[0]);

 /* 測定器の DELETE が消すのは、直前に測った値ではなく**いまの枠**の値（§9.884）。 */
 await pick('lengthPos',0);
 await page.click('input[data-mkey="width"][data-i="0"][data-j="0"]');await idle();
 await send(W4('50.02'));
 await send(['DELETE']);
 const gone=await page.evaluate(()=>{const t=[...document.querySelectorAll('.toast:not(.out)')].find(x=>/消しました/.test(x.textContent));return t?t.textContent:''});
 rec('DELETE で値が消えたら、どの枠の何が消えたかを言う',/2条/.test(gone)&&/49\.98/.test(gone),gone);
 await undo();
 rec('DELETE も「元に戻す」で戻る',(await values('width'))[0]===first,(await values('width'))[0]);

 /* フラットネスの「全〇」は、入れてあった × を消す。 */
 await pick('measureType','フラットネス');
 await page.evaluate(()=>{S.measure.measurements.flatness[0][1]='×';WL.measureInput.renderMeasureGrid()});await idle();
 await page.click('#flatAllOk');await idle();
 const f=await notice();
 rec('「全〇」が × を〇に変えたときも知らせる',!!f&&/×/.test(f.text),JSON.stringify(f));
 await undo();
 rec('「全〇」も戻る（× が残る）',(await page.evaluate(()=>S.measure.measurements.flatness[0][1]))==='×','');
},{mode:'edit',viewport:{width:1728,height:1030}});
