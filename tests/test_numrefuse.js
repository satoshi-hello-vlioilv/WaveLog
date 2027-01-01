/* マスタの数の欄に読めない字があれば、保存を止めて、どの欄の何が読めないかを言う（§9.898）。
   前: 設備の標準時間へ「25分」と入れて保存すると、何も言わずに空になり（入っていた値も消える）、
   表示順の「1.5」は「invalid literal for int() with base 10」と内部の言葉で断られた。 */
const {run}=require('./lib/harness.js');
const EQ='テスト設備A';
run('マスタの数の欄の断り方（§9.898）',async({page,rec,B,W,idle,paint})=>{
 await page.addInitScript(e=>{localStorage.setItem('AccessMeasurementConfiguredEquipment',e);
  localStorage.setItem('AccessMeasurementUserId','tester');localStorage.setItem('MasterNavFoldV1','[]')},EQ);
 const get=u=>fetch(B+u).then(r=>r.json());
 const post=(u,b)=>fetch(B+u,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(b)}).then(r=>r.json());
 const eq=async()=>(await get('/api/equipment-master')).items.find(x=>x.name===EQ);
 const e0=await eq();await post('/api/equipment-master/update',{...e0,user_id:'tester',standardMinutes:40});
 await page.goto(B+'/',{waitUntil:'domcontentloaded'});await W.booted(page);await idle();
 await page.click('#openMasterMaint');await page.waitForSelector('#masterMaintNav');await idle();
 const posts=[];page.on('request',r=>{if(r.method()==='POST'&&/-master/.test(r.url()))posts.push(r.url())});
 const said=()=>page.evaluate(()=>[...document.querySelectorAll('.toast')].map(t=>t.textContent).find(t=>/保存していません/.test(t))||'');
 const clear=()=>page.evaluate(()=>document.querySelectorAll('.toast').forEach(t=>t.remove()));
 const open=async(key,name)=>{
  await page.evaluate(k=>document.querySelector(`#masterMaintNav [data-master="${k}"]`).click(),key);await idle();
  await page.evaluate(()=>{const o=document.querySelector('[data-mm-fold="open"]:not([disabled])');if(o)o.click()});
  await W.until(page,()=>document.querySelectorAll('#masterMaintList .mm-row[data-mm-open]').length>0,null,{ms:8000,what:key+' の行'});
  await page.evaluate(n=>{const rs=[...document.querySelectorAll('#masterMaintList .mm-row[data-mm-open]')];
   (rs.find(r=>r.textContent.includes(n))||rs[0]).click()},name);
  await W.until(page,()=>!!document.querySelector('#maintEditorForm .mm-num-input'),null,{ms:8000,what:key+' の詳細'});await idle();
 };
 const type=async(f,t)=>{const q=`#maintEditorForm [data-field="${f}"]`;
  await page.evaluate(q=>{const e=document.querySelector(q);e.closest('.mm-tabpanel')&&document.querySelector('#maintEditorForm').__mmShowTab?.(
   [...document.querySelectorAll('#maintEditorForm .mm-tabpanel')].indexOf(e.closest('.mm-tabpanel')));e.focus();e.select()},q);
  if(/^[\x20-\x7e]+$/.test(t))await page.keyboard.type(t);else await page.keyboard.insertText(t);
  await page.keyboard.press('Tab');await paint()};
 const save=async()=>{await clear();posts.length=0;await page.evaluate(()=>document.querySelector('#maintEditorSave').click());await idle();return said()};

 await open('equipment',EQ);
 await type('standardMinutes','25分');
 let s=await save();
 rec('設備の標準時間「25分」: 送らず、欄の名前と打った字を言う',posts.length===0&&/標準時間/.test(s)&&/25分/.test(s),`${posts.length}件 ${s}`);
 rec('入っていた 40 分は消えない（前は黙って空になった）',(await eq()).standardMinutes===40,String((await eq()).standardMinutes));
 rec('直す欄へカーソルが戻る',await page.evaluate(()=>document.activeElement?.dataset.field==='standardMinutes'));
 await type('standardMinutes','25');s=await save();
 rec('数に直せば保存できる',!s&&(await eq()).standardMinutes===25,`${s} ${(await eq()).standardMinutes}`);

 await open('reportBlock','');
 await type('order','1.5');s=await save();
 rec('表示順「1.5」: 送らず、整数で入れるよう言う',posts.length===0&&/表示順/.test(s)&&/整数/.test(s),`${posts.length}件 ${s}`);
 await page.evaluate(()=>document.querySelector('#maintEditorCancel').click());await idle();

 /* 設定型（足元の保存1つ）と共通設定も同じ。 */
 await page.evaluate(()=>document.querySelector('#masterMaintNav [data-master="pathConfig"]').click());await idle();
 const F='#masterMaintForm [data-pc-field="db_mirror_interval_sec"]';
 await W.until(page,q=>!!document.querySelector(q),F,{ms:8000,what:'共通設定の数の欄'});
 await page.evaluate(q=>{const e=document.querySelector(q);e.value='15分';e.dispatchEvent(new Event('input',{bubbles:true}));e.dispatchEvent(new Event('change',{bubbles:true}))},F);
 await clear();posts.length=0;
 await page.evaluate(()=>[...document.querySelectorAll('.pc-save button')].find(b=>/保存/.test(b.textContent)).click());await idle();
 s=await said();
 rec('共通設定の間隔「15分」: 送らずに言う',posts.length===0&&/15分/.test(s),`${posts.length}件 ${s}`);
},{mode:'edit',viewport:{width:1728,height:1030}});
