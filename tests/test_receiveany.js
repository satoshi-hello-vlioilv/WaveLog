/* test_receiveany.js: カーソルがどこにあっても、測定器の値は測定値として受ける（§9.885）。
   物差し: 測定の段で押せる・打てる所の1つずつへ焦点を置いて転送を1件送り、①値が記録されるか ②その欄の中身が打つ前のままか
   ③次の転送も受けられるか（受信欄へ焦点が戻るか）。転送は実機と同じくキーボードだけで送る。 */
'use strict';
const {run}=require('./lib/harness.js');
const EQ='テスト設備A';
run('test_receiveany: 測定器の値は、カーソルの場所によらず測定値として受ける（§9.885）',async({page,rec,B,W,idle,paint})=>{
 await page.addInitScript(e=>localStorage.setItem('AccessMeasurementConfiguredEquipment',e),EQ);
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 const row=(await (await fetch(B+'/api/table?'+new URLSearchParams({db:'SIKALOTNOW',table:'仕掛',page:1,page_size:1,include_hidden:1,
  filters:JSON.stringify([{column:'設備名',op:'contains',value:EQ}])}))).json()).rows[0];
 await page.evaluate(R=>WL.records.openMeasurement(R),row);await idle();
 await page.evaluate(()=>{const h=document.getElementById('horizontalCount');h.value='4';h.dispatchEvent(new Event('change',{bubbles:true}))});await idle();
 await page.evaluate(()=>WL.measureSteps.go('2'));await idle();
 const type=async t=>{await page.evaluate(v=>{const el=document.getElementById('measureType');el.value=v;el.dispatchEvent(new Event('change',{bubbles:true}))},t);await idle()};
 await type('板厚・板幅');
 const got=()=>page.evaluate(()=>S.measure.measurements.width[0].slice(0,4).join(' ').trim());
 const clear=()=>page.evaluate(()=>{S.measure.measurements.width[0].fill('');S.measure.settings.wStep=0});
 const at=()=>page.evaluate(()=>document.activeElement?.id||document.activeElement?.tagName);
 const send=async raw=>{await page.keyboard.type(raw);await page.keyboard.press('Tab');await paint()};

 /* 1. 押せる・打てる所の全部。 */
 const list=await page.evaluate(()=>[...document.querySelectorAll('#measureModal input,#measureModal select,#measureModal textarea,#measureModal button')]
  .filter(e=>{const r=e.getBoundingClientRect();return r.width>0&&r.height>0&&!e.disabled&&!e.closest('#measurementGrid')})
  .map((e,i)=>{e.dataset.probe=i;return (e.id||e.className||e.tagName)+' '+(e.textContent||'').trim().slice(0,12)}));
 const miss=[],dirty=[],lost=[];
 for(let i=0;i<list.length;i++){
  await clear();
  const was=await page.evaluate(i=>{const e=document.querySelector(`[data-probe="${i}"]`);if(!e||!e.getClientRects().length)return null;e.focus();return document.activeElement===e?String(e.value):null},i);
  if(was===null)continue;
  await send('DT110+050.02');
  if(await got()!=='50.02')miss.push(list[i]);
  if(await page.evaluate(i=>{const e=document.querySelector(`[data-probe="${i}"]`);return e?String(e.value):''},i)!==was)dirty.push(list[i]);
  if(await at()!=='deviceInput')lost.push(list[i]);
 }
 rec('前提: 測った所が10か所以上ある',list.length>=10,String(list.length));
 rec('どこに焦点があっても、値が記録される',!miss.length,`記録されない ${miss.length}か所: ${miss.join(' / ')}`);
 rec('焦点のあった欄の中身は変わらない',!dirty.length,dirty.join(' / '));
 rec('受信欄へ焦点が戻る（次の転送も受けられる）',!lost.length,lost.join(' / '));

 /* 2. 品質メモを書いた直後に測る。 */
 const memo=await page.evaluate(()=>{const e=document.querySelector('#qualityOpGrid input,#qualityOpGrid textarea');if(e)e.id=e.id||'probeMemo';return e&&e.id});
 rec('前提: 品質メモの欄がある',!!memo,String(memo));
 await clear();await page.click('#'+memo);await page.keyboard.type('傷あり');
 await send('DT110+050.11');await send('DT110+050.12');
 rec('メモを書いた直後の2件が、続けて記録される',(await got())==='50.11 50.12',await got());
 const text=()=>page.evaluate(i=>document.getElementById(i).value,memo);
 rec('メモには書いた字だけが残る',(await text())==='傷あり',await text());
 rec('メモは記録にも入っている',await page.evaluate(()=>JSON.stringify(S.measure.opData||S.measure).includes('傷あり')&&!JSON.stringify(S.measure).includes('DT110')),'');
 rec('別の欄にあったことを言う',await page.evaluate(()=>[...document.querySelectorAll('.toast')].some(t=>/測定値として受けました/.test(t.textContent))),'');

 /* 3. 日本語入力が入っていると、字はキーの合図に出ず欄へ全角で入る。 */
 await clear();await page.click('#'+memo);await page.keyboard.press('End');
 await page.evaluate(i=>{const e=document.getElementById(i);e.value+='ＤＴ１１０＋０５０．１３';e.dispatchEvent(new Event('input',{bubbles:true}));e.setSelectionRange(e.value.length,e.value.length)},memo);
 await page.keyboard.press('Tab');await paint();
 rec('日本語入力のまま全角で入っても、値が記録されメモは元のまま',(await got())==='50.13'&&(await text())==='傷あり',`${await got()}／${await text()}`);

 /* 4. 転送でない字には触らない。 */
 await clear();await page.click('#'+memo);await page.keyboard.press('End');await page.keyboard.type(' 50.02');await page.keyboard.press('Tab');await paint();
 rec('人が打った字と Tab はそのまま（値にしない・次の欄へ進む）',(await got())===''&&(await text())==='傷あり 50.02'&&(await at())!==memo,`${await got()}／${await text()}／${await at()}`);
 /* 5. 受信欄で受けるときは今までの道（知らせを出さない）。 */
 await page.evaluate(()=>{document.querySelectorAll('.toast').forEach(t=>t.remove());document.getElementById('deviceInput').focus()});
 await clear();await send('DT110+050.14');await idle();
 rec('受信欄で受けた値には知らせを出さない',(await got())==='50.14'&&await page.evaluate(()=>!document.querySelector('.toast')),await got());
 /* 6. 測定器から受けない面では値にせず、欄も壊さない（くわしくは test_receiverefuse・§9.888）。 */
 await type('寸法・外観');await page.click('#'+memo);await page.keyboard.press('End');await page.keyboard.type('DT110+050.15');await page.keyboard.press('Tab');await paint();
 rec('測定器から受けない面では値にせず、メモも打つ前のまま',(await got())==='50.14'&&!/DT110/.test(await text()),`${await got()}／${await text()}`);
},{mode:'edit',viewport:{width:1728,height:1030}});
