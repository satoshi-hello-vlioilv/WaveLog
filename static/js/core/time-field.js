/* time-field.js —— 日付・時刻の欄（`date`／`time`／`datetime-local`）は、打ち終えた値だけを画面へ届ける（§9.892・§9.893）。

   この欄は月・日・年・時・分を1つずつ打つ作りで、途中の値（「10時」の1字目の「1時」・「2026年」の途中の「2年」・
   1か所消した空）も、そのたびに「変わった」と届く。そのまま受けると、途中の値が残り、描き直しで続きの字が入らない。

   **受ける側は今までどおり`change`で受けるだけでよい。** ここが文書の入口で、打っているあいだの合図を止め、
   欄を離れたとき（か Enter・Esc・ほかの物を押したとき）に1回だけ届ける。カレンダーで選んだ値はその場で届く。
   そのときまで押せなかった「保存」は、届けたことで押せるようになれば、押したことにする。
   そろっていない・年が4桁でない値は届けず、打つ前へ戻して字で言う。 */
(function(){
 "use strict";
 const MIN_YEAR=2000,KINDS={date:'日付',time:'時刻','datetime-local':'時刻'};
 const HOW={date:'年（4桁）・月・日を最後まで入れてください。',time:'時と分を最後まで入れてください。',
  'datetime-local':'日付と時刻を最後まで（年は4桁で）入れてください。'};
 const isField=el=>el?.tagName==='INPUT'&&Object.hasOwn(KINDS,el.type);
 /* いま打っている欄・打つ前の値・打ち終えてから動かす物・ここが届けている最中か・押している最中か。 */
 let typing=null,was='',later=null,passing=false,held=false,dead=null;

 const whole=el=>!el.validity.badInput&&(!el.value||el.type==='time'||Number(el.value.split('-')[0])>=MIN_YEAR);
 const word=v=>v.replace(/^\d{4}-(\d\d)-/,'$1/').replace('T',' ');
 function settle(){
  const el=typing;if(!el)return;
  typing=null;
  if(!whole(el)){
   if(was)el.value=was;
   showToast(`${KINDS[el.type]}を${was?'変えていません':'まだ記録していません'}`,
    (was?`前の ${word(was)} のままです。変えるときは、`:'')+HOW[el.type],6000,null,'time-field');
  }else if(el.value!==was){
   passing=true;
   try{for(const t of ['input','change'])el.dispatchEvent(new Event(t,{bubbles:true}))}finally{passing=false}
  }
  const fn=later;later=null;if(fn)fn();
 }
 document.addEventListener('keydown',e=>{
  const el=e.target;
  if(!isField(el)||el.readOnly)return;
  if(e.key==='Enter'||e.key==='Escape'){if(typing===el)settle();return}
  if(typing!==el&&(/^[0-9a-z]$/i.test(e.key)||/^(Backspace|Delete|ArrowUp|ArrowDown|Process)$/.test(e.key))){settle();typing=el;was=el.value}
 },true);
 for(const t of ['input','change'])document.addEventListener(t,e=>{if(typing&&e.target===typing&&!passing)e.stopImmediatePropagation()},true);
 /* ほかの物を押して離れたときは、**その物の「押した」の直前に**届ける。離れた瞬間に届けると、受けた画面が描き直して
    押している最中のボタンが消え、押したことが無かったことになる。 */
 const button=el=>el?.closest?.('button');
 document.addEventListener('pointerdown',e=>{held=true;const b=typing&&e.button===0?button(e.target):null;dead=b?.disabled?WL.base.nameOf(b):null},true);
 for(const t of ['pointerup','pointercancel'])document.addEventListener(t,e=>setTimeout(()=>{
  const was=e.type==='pointerup'?dead:null;held=false;dead=null;
  if(!typing||(document.activeElement===typing&&!was))return;
  settle();
  const b=was&&button(document.elementFromPoint(e.clientX,e.clientY));
  if(b&&!b.disabled&&WL.base.nameOf(b)===was)b.click();
 },0),true);
 document.addEventListener('click',e=>{if(typing&&e.target!==typing)settle()},true);
 document.addEventListener('focusout',e=>{if(e.target===typing&&!held)settle()},true);

 /* 打っている欄がこの器の中にあるか（在るあいだは器を描き直さず、`after(fn)`で打ち終えてから描き直す）。 */
 WL.timeField={MIN_YEAR,busy:root=>!!typing&&!!root&&root.contains(typing),after(fn){later=fn}};
})();
