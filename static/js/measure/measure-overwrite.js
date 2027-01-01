/* measure-overwrite.js —— 入っていた測定値が別の値に変わったことを知らせ、1押しで戻す（§9.883）。

   転送は最後の条まで入ると1条目へ戻る。丈を切り替えずに次の丈を測ると、前の丈の値が順に消えていくのに、
   画面は何も言わなかった。測定器の DELETE も、消えるのは直前に測った値ではなく**いまの枠**の値（§9.884）。測り直しもあるので**止めない**。何が何に変わったかを言い、続けて変えた分をまとめて戻せるようにする。

   値を入れる道ごとに書かず、入れる前と後の丈の1行を比べる（バリ・テレスコープなども同じ道を通る）。 */
(function(){
 "use strict";
 const SHOW_MS=15000;
 let before=null,chain=null,chainNo=0;

 const keysNow=()=>WL.measureItem.keysOf().filter(k=>S.measure&&S.measure.measurements[k]);
 const rowOf=(key,li)=>[...(S.measure.measurements[key][li]||[])].map(v=>String(v??''));
 function remember(){
  before=null;
  if(!S.measure)return;
  const li=lengthIndex();
  before={id:S.measure.id,li,rows:keysNow().map(key=>({key,row:rowOf(key,li)}))};
 }
 const slotWord=c=>{
  const lp=$('#lengthPos'),slot=c.key==='thickness'?WL.measureItem.slotLabels('thickness')[c.j]:`${c.j+1}条`;
  return `${lp?.options[c.li]?.text||''} ${WL.measureItem.typeOfKey(c.key)} ${slot}: ${c.old} → ${c.now||'空'}`.trim();
 };
 /* 入れたあと。変わった欄が無ければ、続きの数え方をやめる（前の知らせは、出ているあいだ自分の分を戻せる）。 */
 function compare(say){
  const was=before;before=null;
  if(!was||!S.measure||S.measure.id!==was.id)return;
  const lost=[];let wrote=false;
  was.rows.forEach(({key,row})=>rowOf(key,was.li).forEach((now,j)=>{
   const old=row[j]||'';
   if(now===old)return;
   wrote=true;
   if(old!=='')lost.push({key,li:was.li,j,old,now});
  }));
  if(!lost.length){if(wrote)chain=null;return}
  if(!chain||chain.id!==was.id)chain={id:was.id,no:++chainNo,cells:[]};
  chain.cells.push(...lost);
  const mine=chain,last=mine.cells[mine.cells.length-1],n=mine.cells.length;
  showToast(last.now?'前の値を上書きしました':'値を消しました',(n>1?`${n}点。最後は `:'')+slotWord(last)+(last.now?say:''),SHOW_MS,
   {label:'元に戻す',run:()=>undo(mine)},`measure-overwrite-${mine.no}`);
 }
 /* 後ろから戻す（同じ欄を2回上書きしていても、最初の値へ着く）。そのあと人が直した欄には触らない。 */
 function undo(mine){
  if(chain===mine)chain=null;
  const m=S.measure;
  if(!m||m.id!==mine.id){showToast('戻せませんでした','別の記録を開いています。元の記録を開いて、値を確かめてください。',SHOW_MS);return}
  const kept=[];
  mine.cells.slice().reverse().forEach(c=>{
   const row=m.measurements[c.key][c.li];
   if(String(row[c.j]??'')===c.now)row[c.j]=c.old;else kept.push(c);
  });
  const first=mine.cells[0];
  if(lengthIndex()===first.li){
   m.settings[first.key==='thickness'?'tStep':'wStep']=first.j;
   if(WL.measureItem.DIM_KEYS.includes(first.key))m.settings.dimKey=first.key;
  }
  WL.measureInput.renderMeasureGrid();WL.measureInput.renderStats();markDirty();
  WL.measureInput.refocusDeviceInput();
  showToast('前の値へ戻しました',kept.length?`あとから直した ${kept.length}点は、そのままです。`:'次の丈を測るときは、先に丈を切り替えてください。');
 }
 WL.measureHooks.on('beforeDeviceInput',remember);
 WL.measureHooks.on('afterDeviceInput',()=>compare('。次の丈なら、元に戻して丈を切り替えてください。'));
 /* 1押しで何点も入れる道（フラットネスの全〇）も同じ知らせを通す。 */
 WL.measureOverwrite={around(run){remember();chain=null;try{return run()}finally{compare('');chain=null}}};
})();
