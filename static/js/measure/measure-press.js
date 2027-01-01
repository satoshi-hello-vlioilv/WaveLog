/* measure-press.js —— 測った直後に画面を押しても、測った値も、押した物も失わない（§9.890）。

   測定器の値は届いてから少し遅れて表へ入り、表や項目の札はそのたびに描き直される。押す動きと重なると
   ①先に測った値が、押して移った先の丈へ入る ②押しているあいだに札が描き直され、離しても何も起きない、の2つが起きていた。

   ①は、押した合図のうちに届いている転送を先に受ける（`flushTransfers()`）。
   ②は、離した所に押した物と同じ物があれば、押したことにする（元の物が残っていればブラウザの「押した」に任せる）。
   ③確定（Tab）がまだ来ていない字があれば、受け終わるまで押した動きを待たせる（§9.891）。届き終えたかは字の形では分からず、
   途中で読むと「50.02」が「50.0」になるため、先に受けることはできない。待つのは0.2秒ほど。 */
(function(){
 "use strict";
 const PRESSABLE='button,input[data-mkey][readonly]';
 const STEP_MS=30;                       /* 受け終わりを確かめる間隔（字が0.22秒止まれば必ず受け終わる） */
 const inMeasure=el=>!!el?.closest?.('#measureModal');
 /* 描き直しても変わらない名乗り。無い物は字で見る。 */
 function nameOf(el){
  const names=[el.id,...Object.entries(el.dataset).map(x=>x.join('='))].filter(Boolean);
  return el.tagName+'|'+(names.join('|')||el.textContent.trim());
 }
 /* 押した物の名乗りと、ブラウザが「押された」と見ている物（`down`）。先の合図で描き直すと、後者は器になる。 */
 let held=null,at={x:0,y:0};
 const under=()=>document.elementFromPoint(at.x,at.y)?.closest(PRESSABLE);
 const pressed=e=>e.button===0&&inMeasure(e.target)?e.target.closest(PRESSABLE):null;
 document.addEventListener('pointerdown',e=>{
  const el=pressed(e);
  held=el&&{name:nameOf(el),down:null};
  if(S.measure&&inMeasure(e.target))WL.measureInput.flushTransfers();
 },true);
 document.addEventListener('mousedown',e=>{
  if(!held)return;
  held.down=pressed(e);
  if(S.measure&&WL.measureInput.receiving())e.preventDefault();      /* 焦点を動かさない（続きの字が届く所） */
 },true);
 document.addEventListener('mouseup',e=>{
  const was=held;held=null;at={x:e.clientX,y:e.clientY};
  if(!was||e.button!==0||was.down?.isConnected)return;      /* 残っていれば、ブラウザが「押した」を出す */
  const now=under();
  if(now&&inMeasure(now)&&nameOf(now)===was.name)now.click();
 },true);
 document.addEventListener('click',e=>{
  const el=S.measure&&inMeasure(e.target)?e.target.closest(PRESSABLE):null;
  if(!el||!WL.measureInput.receiving())return;
  e.preventDefault();e.stopImmediatePropagation();
  const name=nameOf(el);
  const go=()=>{
   if(WL.measureInput.receiving()){setTimeout(go,STEP_MS);return}
   const now=el.isConnected?el:under();
   if(now&&nameOf(now)===name)now.click();
  };
  setTimeout(go,STEP_MS);
 },true);
})();
