/* 標準の数の欄（type=number）へ「,」「。」で打っても、別の数にならないこと（§9.897）。
   前: ブラウザが点のつもりの字を黙って落とし、「0,05」が5、「12。5」が125で保存されていた。 */
const {run}=require('./lib/harness.js');
const EQ='テスト設備A';
run('標準の数の欄の読み方（§9.897）',async({page,rec,B,W,idle,paint})=>{
 await page.addInitScript(e=>{localStorage.setItem('AccessMeasurementConfiguredEquipment',e);
  localStorage.setItem('AccessMeasurementUserId','tester')},EQ);
 const api=(u,b)=>fetch(B+u,b?{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(b)}:undefined).then(r=>r.json());
 await api('/api/bladeset/seed',{equipment:EQ});
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 /* 欄1つ（製品と同じ`type=number`）で、読み方と、受け手に最後に届く値を見る。 */
 await page.evaluate(()=>{const h=document.createElement('div');h.id='nf';h.style.cssText='position:fixed;left:400px;top:300px;z-index:99999';
  h.innerHTML='<input type="number" id="nfIn" step="any"><button type="button" id="nfOut">外</button>';document.body.append(h);
  window.nfGot=null;document.getElementById('nfIn').onchange=e=>{window.nfGot=e.target.value}});
 const c=await page.context().newCDPSession(page);
 const start=()=>page.evaluate(()=>{const e=document.getElementById('nfIn');e.value='70';e.focus();e.select();window.nfGot=null;
  document.querySelectorAll('.toast').forEach(t=>t.remove())});
 const end=async()=>{await page.click('#nfOut');await paint();
  return page.evaluate(()=>({欄:document.getElementById('nfIn').value,届いた:window.nfGot,
   知らせ:[...document.querySelectorAll('.toast')].map(t=>t.textContent).join('｜')}))};
 for(const [t,want,say] of [['12.5','12.5',false],['0,05','0.05',true],['12,5','12.5',true],['12。5','12.5',false],
   ['1,234','1234',false],['12,345','12345',false],['1,234,567','1234567',false],['-3','-3',false]]){
  await start();
  for(const ch of t){if(/[\x20-\x7e]/.test(ch))await page.keyboard.type(ch);else await page.keyboard.insertText(ch)}
  const r=await end();
  rec(`1字ずつ打った「${t}」は ${want}`,r.欄===want&&r.届いた===want&&r.知らせ.includes('小数点として入れました')===say,JSON.stringify(r));
 }
 for(const [t,want] of [['１２。５','12.5'],['1,234.5','1234.5'],['0,05','0.05']]){
  await start();await page.keyboard.insertText(t);const r=await end();
  rec(`まとめて入った（貼り付けなど）「${t}」は ${want}`,r.欄===want&&r.届いた===want,JSON.stringify(r));
 }
 for(const s of [['１','１２','１２。','１２。５','１２。５'],['０','０，','０，０５','0,05']]){
  await start();
  for(const t of s.slice(0,-1))await c.send('Input.imeSetComposition',{text:t,selectionStart:t.length,selectionEnd:t.length});
  await c.send('Input.insertText',{text:s.at(-1)});
  const r=await end(),want=s.at(-1)==='0,05'?'0.05':'12.5';
  rec(`日本語の変換で打った「${s.at(-1)}」は ${want}`,r.欄===want&&r.届いた===want,JSON.stringify(r));
 }
 /* 数として読めない打ち方（§9.900）。前は空として届き、入っていた値が消えた。 */
 for(const t of ['25-','12-5','1e']){
  await start();await page.keyboard.type(t);const r=await end();
  rec(`読めない「${t}」は、入っていた 70 のままで、そう言う`,r.欄==='70'&&r.届いた==='70'&&/数として読めない/.test(r.知らせ)&&/前の 70 のまま/.test(r.知らせ),JSON.stringify(r));
 }
 await start();await page.evaluate(()=>{document.getElementById('nfIn').value=''});await page.keyboard.type('25-');
 {const r=await end(),left=await page.evaluate(()=>document.getElementById('nfIn').validity.badInput);
  rec('空の欄へ「25-」は、入れていないと言い、読めない字も残さない',r.欄===''&&!left&&/入れていません/.test(r.知らせ),JSON.stringify({...r,left}));}
 await start();await page.keyboard.type('80');await page.keyboard.press('Enter');await page.evaluate(()=>document.getElementById('nfIn').select());
 await page.keyboard.type('9-');
 {const r=await end();rec('Enter で決めたあとの打ち間違いは、決めた 80 へ戻す',r.欄==='80'&&r.届いた==='80',JSON.stringify(r));}
 await start();await page.evaluate(()=>document.getElementById('nfIn').select());await page.keyboard.press('Delete');
 {const r=await end();rec('消して空にするのは今までどおり',r.欄===''&&r.届いた===''&&!r.知らせ,JSON.stringify(r));}
 await page.evaluate(()=>document.getElementById('nf').remove());

 /* 実物の欄。刃の現状径を「317,5」と打って保存する。 */
 await page.evaluate(()=>document.querySelector('#openMasterMaint').click());await page.waitForSelector('#masterMaintNav');
 await page.evaluate(()=>document.querySelector('[data-master="bladesetBlade"]').click());
 await W.bkEquip(page,EQ,'#masterMaintList .bk-card');await idle();
 const Q='#masterMaintList .bk-table tbody tr:first-child [data-f="currentDia"]';
 await page.focus(Q);await page.evaluate(q=>document.querySelector(q).select(),Q);
 await page.keyboard.type('317,5');await page.keyboard.press('Tab');await paint();
 await W.until(page,()=>!document.querySelector('[data-bk-save]').disabled,null,{ms:5000,what:'変更ありになる'});
 await page.evaluate(()=>document.querySelector('[data-bk-save]').click());
 await W.until(page,()=>document.querySelector('[data-bk-save]')?.disabled,null,{ms:8000,what:'保存が終わる'});
 const got=await api('/api/bladeset/blade-sets?equipment='+encodeURIComponent(EQ));
 const dia=(got.items||[]).flatMap(x=>x.rows.map(r=>r.currentDia));
 rec('刃マスタの現状径: 「317,5」と打って保存すると 317.5（前は 3175）',dia.length>0&&dia[0]===317.5,JSON.stringify(dia));
 await page.evaluate(()=>document.querySelectorAll('.toast').forEach(t=>t.remove()));
 await page.focus(Q);await page.evaluate(q=>document.querySelector(q).select(),Q);
 await page.keyboard.type('318-');await page.keyboard.press('Tab');await paint();
 {const v=await page.evaluate(q=>({欄:document.querySelector(q).value,保存:!document.querySelector('[data-bk-save]').disabled,
   知らせ:[...document.querySelectorAll('.toast')].map(t=>t.textContent).join('｜')}),Q);
  rec('刃マスタの現状径: 「318-」は変更にならず、317.5 のまま（前は空で保存できた）',v.欄==='317.5'&&!v.保存&&/数として読めない/.test(v.知らせ),JSON.stringify(v));}
 /* 刃組ガイダンスは打つたびに計算し直す。途中で描き直されても同じ読み方。 */
 await page.evaluate(()=>WL.bladeGuide.open({}));await idle();
 await W.until(page,()=>document.querySelectorAll('#bsStage rect').length>20,null,{ms:15000,what:'刃組図が描かれる'});
 await page.evaluate(()=>{const s=document.querySelector('#bsClr').closest('.bs-step');
  if(!s.classList.contains('is-open'))s.querySelector('[data-step-open]').click()});
 await W.until(page,()=>!!document.querySelector('#bsClr')?.offsetWidth,null,{ms:8000,what:'刃組ガイダンスのクリアランスの欄'});
 await page.focus('#bsClr');await page.evaluate(()=>document.querySelector('#bsClr').select());
 await page.keyboard.type('0,05');await page.keyboard.press('Tab');await paint();
 const clr=await page.inputValue('#bsClr');
 rec('刃組ガイダンスのクリアランス: 「0,05」は 0.05（前は 5）',Number(clr)===0.05,clr);
},{mode:'edit',viewport:{width:1728,height:1030}});
