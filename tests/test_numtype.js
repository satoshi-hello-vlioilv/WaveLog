/* 手で打った数が、別の数にならないこと（§9.896）。
   前: 「12。5」「12,5」は点が消えて 125、整数の項目の「12.5」も黙って 125、日本語の変換中に字を書き換えて
   「１２。５」が 11212125125 になっていた。記録には画面と違う字（「１２．５」「ー」）も残った。 */
const {run}=require('./lib/harness.js');
const EQ='テスト設備A';
run('手で打つ数の読み方（§9.896）',async({page,rec,B,W,idle,paint})=>{
 await page.addInitScript(e=>{localStorage.setItem('AccessMeasurementConfiguredEquipment',e);
  localStorage.setItem('AccessMeasurementUserId','tester')},EQ);
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 const q=new URLSearchParams({db:'SIKALOTNOW',table:'仕掛',page:1,page_size:1,include_hidden:1,
  filters:JSON.stringify([{column:'設備名',op:'contains',value:EQ}])});
 const row=(await (await fetch(B+'/api/table?'+q)).json()).rows[0];
 await page.evaluate(R=>WL.records.openMeasurement(R),row);await idle();
 const c=await page.context().newCDPSession(page);
 const clear=s=>page.evaluate(s=>{const e=document.querySelector(s);e.focus();e.value='';
  e.dispatchEvent(new Event('input',{bubbles:true}))},s);
 const leave=async s=>{await page.evaluate(s=>document.querySelector(s).blur(),s);await paint()};
 const typed=async(s,t)=>{await clear(s);
  if(/^[\x20-\x7e]+$/.test(t))await page.keyboard.type(t);else await page.keyboard.insertText(t);await leave(s)};
 const ime=async(s,steps)=>{await clear(s);
  for(const t of steps.slice(0,-1))
   await c.send('Input.imeSetComposition',{text:t,selectionStart:t.length,selectionEnd:t.length});
  await c.send('Input.insertText',{text:steps.at(-1)});await leave(s)};
 const type=async t=>{await page.evaluate(t=>{const s=document.querySelector('#measureType');s.value=t;
  s.dispatchEvent(new Event('change'))},t);await idle()};
 const IME=['１','１２','１２。','１２。５','１２。５'];

 await page.evaluate(()=>WL.measureSteps.go('2'));await idle();
 const FIELDS=[['全長','#motherFullLength',()=>S.measure.mother.fullLength],
  ['寸法・外観','#productRowsBody [data-product-field="productLength"]',()=>S.measure.product.rows[0].productLength],
  ['ラテラルボー','[data-mkey="lateral"]',()=>S.measure.measurements.lateral[0][0]]];
 for(const [name,s,rec0] of FIELDS){
  await type(name);
  const both=async()=>({欄:await page.inputValue(s),記録:String(await page.evaluate(rec0))});
  for(const t of ['12.5','１２．５','12。5','12,5','１２，５','12.5mm']){
   await typed(s,t);const r=await both();
   rec(`${name}: 「${t}」は 12.5（欄も記録も）`,r.欄==='12.5'&&r.記録==='12.5',JSON.stringify(r));
  }
  await typed(s,'1,234');let r=await both();
  rec(`${name}: 「1,234」は桁区切りとして 1234`,Number(r.欄)===1234&&r.記録===r.欄,JSON.stringify(r));
  await typed(s,'ー');r=await both();
  rec(`${name}: 数でない字は欄にも記録にも残さない`,r.欄===''&&r.記録==='',JSON.stringify(r));
  await ime(s,IME);r=await both();
  rec(`${name}: 日本語の変換で打っても 12.5（字が重ならない）`,r.欄==='12.5'&&r.記録==='12.5',JSON.stringify(r));
 }

 /* 「,」を小数点と読んだことは、黙って済ませない。 */
 await page.evaluate(()=>document.querySelectorAll('.toast').forEach(t=>t.remove()));
 await typed('[data-mkey="lateral"]','12,5');
 const say=await page.evaluate(()=>[...document.querySelectorAll('.toast')].map(t=>t.textContent).join('｜'));
 rec('「,」を小数点と読んだら、そう言う',say.includes('小数点として入れました')&&say.includes('「12,5」を 12.5'),say);

 /* Enter で次の枠へ進むときも同じ（離れる前に整える）。 */
 await page.evaluate(()=>document.querySelector('[data-mode="manual"]').click());await idle();
 await clear('[data-mkey="lateral"]');await page.keyboard.type('22,5');await page.keyboard.press('Enter');await paint();
 const ent=await page.evaluate(()=>String(S.measure.measurements.lateral[0][0]));
 rec('Enter で進んでも 22.5 で記録する',ent==='22.5',ent);

 /* 操業データ。整数の項目の「12.5」は丸めて、丸めたと言う。 */
 await page.evaluate(()=>WL.measureSteps.go('1'));await idle();
 const op=await page.evaluate(()=>{const e=[...document.querySelectorAll('input[data-op].numeric-input')]
   .find(x=>x.offsetWidth&&WL.opData.defs().some(d=>d.name===x.dataset.op&&/整数/.test(d.type)));
  return e?{s:'#'+e.id,k:e.dataset.op}:null});
 rec('整数の操業データの欄が在る',!!op,JSON.stringify(op));
 for(const [n,go] of [['12.5',()=>typed(op.s,'12.5')],['12,5',()=>typed(op.s,'12,5')],['変換',()=>ime(op.s,IME)]]){
  await go();
  const r=await page.evaluate(o=>({欄:document.querySelector(o.s).value,記録:S.measure.settings.opData[o.k],
   断り:document.querySelector(o.s).closest('.opf').querySelector('.opf-note')?.textContent||''}),op);
  rec(`操業データ（整数）: ${n} は 13 に丸め、そう言う`,r.欄==='13'&&r.記録==='13'&&r.断り.includes('丸めました'),JSON.stringify(r));
 }
 const dfx=await page.evaluate(()=>{const a=WL.designFix.set('originalWidth','１２００。５');return {ok:a.ok,幅:String(WL.designFix.valueOf('originalWidth'))}});
 rec('設計値の元幅: 「１２００。５」は 1200.5',dfx.ok&&dfx.幅==='1200.5',JSON.stringify(dfx));
},{mode:'edit',viewport:{width:1728,height:1030}});
