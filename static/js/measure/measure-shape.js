/* measure-shape.js —— 丈数・条数を変えてよいか。答えはここの1か所（§9.887）。

   測定値は`measurements[項目][丈][条]`、丈ごとの記録は`product.rows[丈]`に在り、数を減らすと**その先の値は記録に残ったまま
   画面から消える**。前は「測定データが入っているか」を3か所が別々の顔ぶれ（6項目／4項目／全項目）で答えていて、
   テレスコープ・巻ずれ・フラットネス・丈ごとの記録は、入っていても数を減らせた。

   答え方は2段:
   ① 寸法の値が1つでも入っていれば、増やすのも減らすのも断る（今までの鍵・§9.122）。
   ② それ以外は、**減らして見えなくなる値があるときだけ**断り、どこの何かを言う。 */
(function(){
 "use strict";
 const LOCK_KEYS=['thickness','width','lateral','burr','telescope','offset'];
 const LABEL={verticalCount:'丈数',horizontalCount:'条数'};
 const filled=v=>String(v??'').trim()!=='';
 const wordOf=key=>key==='comments'?'フラットネスの備考':WL.measureItem.typeOfKey(key)||key;

 function measured(){
  const all=S.measure?.measurements;
  return !!all&&LOCK_KEYS.some(k=>(all[k]||[]).some(row=>(row||[]).some(filled)));
 }
/* 数を`count`にしたとき見えなくなる値。項目ごとに1つ（いちばん手前の場所）。 */
 function beyond(key,count){
  const m=S.measure,out=[];if(!m)return out;
  const strips=key==='horizontalCount',unit=strips?'条目':'丈目';
  const add=(word,at)=>{if(at>=count)out.push(`${word}（${at+1}${unit}）`)};
  Object.entries(m.measurements||{}).forEach(([k,rows])=>{
   if(strips&&k==='thickness')return;   /* 板厚は丈ごとの3点で、条を持たない。 */
   const at=(rows||[]).flatMap((row,li)=>(row||[]).flatMap((v,j)=>filled(v)?[strips?j:li]:[])).filter(i=>i>=count);
   if(at.length)add(wordOf(k),Math.min(...at));
  });
  if(!strips)add(WL.measureItem.PIECE,(m.product?.rows||[]).findIndex((r,i)=>i>=count&&Object.values(r||{}).some(filled)));
  return out;
 }
/* 変えられない理由（空文字＝変えてよい）。 */
 function why(key,to){
  if(measured())return `${LABEL[key]}は測定データが入っているので変えられません（測定表の形が変わるため。値を消すと変えられます）。`;
  const lost=beyond(key,to);
  return lost.length?`${LABEL[key]}を ${to} にすると、${lost.join('・')}が画面から見えなくなります。先に消してください。`:'';
 }

WL.measureShape={measured,beyond,why};
})();
