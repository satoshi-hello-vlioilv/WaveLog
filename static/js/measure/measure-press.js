/* measure-press.js —— 測った直後に画面を押しても、測った値も、押した物も失わない（§9.890）。

   測定器の値は届いてから少し遅れて表へ入り、表や項目の札はそのたびに描き直される。押す動きと重なると
   ①先に測った値が、押して移った先の丈へ入る ②押しているあいだに札が描き直され、離しても何も起きない、の2つが起きていた。

   ①は、押した合図のうちに届いている転送を先に受ける（`flushTransfers()`）。
   ②は、離した所に押した物と同じ物があれば、押したことにする（元の物が残っていればブラウザの「押した」に任せる）。 */
(function(){
 "use strict";
 const PRESSABLE='button,input[data-mkey][readonly]';
 const inMeasure=el=>!!el?.closest?.('#measureModal');
 /* 描き直しても変わらない名乗り。無い物は字で見る。 */
 function nameOf(el){
  const names=[el.id,...Object.entries(el.dataset).map(x=>x.join('='))].filter(Boolean);
  return el.tagName+'|'+(names.join('|')||el.textContent.trim());
 }
 /* 押した物の名乗りと、ブラウザが「押された」と見ている物（`down`）。先の合図で描き直すと、後者は器になる。 */
 let held=null;
 const pressed=e=>e.button===0&&inMeasure(e.target)?e.target.closest(PRESSABLE):null;
 document.addEventListener('pointerdown',e=>{
  const el=pressed(e);
  held=el&&{name:nameOf(el),down:null};
  if(S.measure&&inMeasure(e.target))WL.measureInput.flushTransfers();
 },true);
 document.addEventListener('mousedown',e=>{if(held)held.down=pressed(e)},true);
 document.addEventListener('mouseup',e=>{
  const was=held;held=null;
  if(!was||e.button!==0||was.down?.isConnected)return;      /* 残っていれば、ブラウザが「押した」を出す */
  const now=document.elementFromPoint(e.clientX,e.clientY)?.closest(PRESSABLE);
  if(now&&inMeasure(now)&&nameOf(now)===was.name)now.click();
 },true);
})();
