/* measure-receive.js —— カーソルがどこにあっても、測定器の値は測定値として受ける（§9.885）。

   測定器の転送はキーボードと同じ（字を打って Tab）なので、値は**焦点のある所**へ入る。品質メモに字を打った直後に測ると、
   値は記録されずにメモへ「DT110+050.02」と残り、ボタンや選ぶ欄に焦点があると跡も残らなかった。

   打たれた字を測定画面ぜんたいで控え、Tab で転送の形になったら、①入り込んだ欄を打つ前へ戻し ②受信欄と同じ道
   （`processDeviceInput()`）へ渡す。受信欄だけで受けた分には触らない（今までの道のまま）。 */
(function(){
 "use strict";
 const SHAPE=/(?:DT1\d\d\+\d+(?:\.\d+)?M?|(?:DT\d+)?\+#L\d+(?:\.\d+)?)$/i;
 const GAP_MS=2000,MAX=60;
 /* 1字ぶん: 字・焦点のある要素・その字が入る前の中身。 */
 let typed=[];

 const seen=el=>!!el&&el.getClientRects().length>0;
 /* 自動転送を受けているあいだだけ（受信の帯が見えている＝測定器から受ける項目・確かめの窓が上に無い）。 */
 const receiving=()=>!!S.measure&&S.measure.settings?.inputMode!=='manual'&&seen($('#inputStatusBox'))&&!seen($('#appConfirmModal'));
 const isText=el=>el.tagName==='TEXTAREA'||(el.tagName==='INPUT'&&/^(text|search|tel|number)$/.test(el.type));
 const isPick=el=>el.tagName==='SELECT';
 const contentOf=el=>isPick(el)?el.selectedIndex:isText(el)?el.value:null;
 const half=t=>WL.base.toHalfWidth(t).replace(/。/g,'.');

 function putBack(el,was){
  if(was===null||el===$('#deviceInput')||!el.isConnected||contentOf(el)===was)return;
  if(isPick(el))el.selectedIndex=was;
  else{el.value=was;el.dispatchEvent(new Event('input',{bubbles:true}))}
  el.dispatchEvent(new Event('change',{bubbles:true}));
 }
 /* 打たれた字から転送を見つける。答えは{raw, 欄ごとの打つ前の中身}。 */
 function fromKeys(){
  const text=half(typed.map(x=>x.ch).join('')),m=SHAPE.exec(text);
  if(!m)return null;
  const run=typed.slice(m.index),back=new Map();
  if(run.every(x=>x.el===$('#deviceInput')))return null;
  run.forEach(x=>{if(!back.has(x.el))back.set(x.el,x.was)});
  return {raw:m[0],back};
 }
 /* 日本語入力が入っていると、打った字がキーの合図に出ない。欄の中身（カーソルの手前）で見る。 */
 function fromField(el){
  if(!isText(el)||el===$('#deviceInput'))return null;
  const at=el.selectionStart??el.value.length,m=SHAPE.exec(half(el.value.slice(0,at)));
  return m?{raw:m[0],back:new Map([[el,el.value.slice(0,m.index)+el.value.slice(at)]])}:null;
 }
 function onKey(e){
  if(!receiving()){typed=[];return}
  const el=document.activeElement||document.body,now=Date.now();
  if(e.key==='Tab'||e.code==='Tab'){
   const hit=fromKeys()||fromField(el);typed=[];
   if(!hit)return;
   e.preventDefault();e.stopImmediatePropagation();
   if(el!==$('#deviceInput'))el.blur?.();          /* 変換中なら、ここで確定させてから戻す */
   hit.back.forEach((was,x)=>putBack(x,was));
   $('#deviceInput').value='';
   WL.measureInput.refocusDeviceInput();
   WL.measureInput.processDeviceInput(hit.raw);
   showToast('測定値として受けました','カーソルが別の欄にありました。その欄の字は、打つ前のままです。',4000,null,'device-elsewhere');
   return;
  }
  if(e.key==='Shift'||e.key==='Process')return;
  if(e.key.length!==1||e.ctrlKey||e.metaKey||e.altKey){typed=[];return}
  if(typed.length&&now-typed[typed.length-1].at>GAP_MS)typed=[];
  typed.push({ch:e.key,el,was:contentOf(el),at:now});
  if(typed.length>MAX)typed.shift();
 }
 document.addEventListener('keydown',onKey,true);
})();
