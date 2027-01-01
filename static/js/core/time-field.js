/* time-field.js —— 日時の欄（`datetime-local`）の、打ち終えた値だけを受ける（§9.892）。

   この欄は月・日・年・時・分を1つずつ打つ作りで、途中の値（「10時」の1字目の「1時」・「2026年」の途中の「2年」・
   1か所消した空）も、そのたびに「変わった」と届く。そのまま記録すると、途中の値が残る。

   打っているあいだは待ち、**欄を離れたとき（か Enter）に1回だけ**渡す。カレンダーで選んだ値はその場で渡す。
   そろっていない・年が4桁でない値は渡さず、前の値へ戻して字で言う。 */
(function(){
 "use strict";
 const MIN_YEAR=2000;
 let typing=null,later=null;          /* いま打っている欄と、打ち終えてから動かす物 */
 const whole=el=>!el.validity.badInput&&(!el.value||Number(el.value.split('-')[0])>=MIN_YEAR);
 /* 打っている欄がこの器の中にあるか（在るあいだは、器を描き直さない）。 */
 const busy=root=>!!typing&&!!root&&root.contains(typing);
 function after(fn){later=fn}
 const HOW='日付と時刻を最後まで（年は4桁で）入れてください。';

 /* `current()`＝いま記録にある値（欄の形）、`commit(v)`＝打ち終えた値の受け手（空は「消した」）。 */
 function wire(el,{current,commit}){
  if(!el||el.dataset.wlTime)return;
  el.dataset.wlTime='1';
  const done=()=>{
   typing=null;
   const was=current();
   if(whole(el)){if(el.value!==was)commit(el.value)}
   else if(was){el.value=was;showToast('時刻を変えていません',`前の ${was.slice(5).replace('-','/').replace('T',' ')} のままです。変えるときは、${HOW}`,6000,null,'time-field')}
   else showToast('時刻をまだ記録していません',HOW,6000,null,'time-field');
   const fn=later;later=null;if(fn)fn();
  };
  el.addEventListener('keydown',e=>{
   if(e.key==='Enter'){if(typing===el)done();return}
   if(e.key.length===1||/^(Backspace|Delete|ArrowUp|ArrowDown)$/.test(e.key))typing=el;
  });
  el.addEventListener('change',()=>{if(typing!==el)done()});
  el.addEventListener('blur',()=>{if(typing===el)done()});
 }
 WL.timeField={MIN_YEAR,wire,busy,after};
})();
