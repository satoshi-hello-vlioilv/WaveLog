/* 標準の数の欄（`type=number`）へ打った「,」「。」を、消さずに読む（§9.897）。
   ブラウザは数でない字を黙って落とすので、「12,5」「12。5」が125に、「0,05」が5になる。受けるのは文書の入口の1か所
   （画面ごとに配らない）。「,」が桁区切りか小数点かの読み方は`WL.numericInput`と同じ——「1,234」の形だけ桁区切り。 */
(function(){
 const isNum=el=>!!el&&el.tagName==='INPUT'&&el.type==='number'&&!el.readOnly&&!el.disabled;
 const commas=new WeakMap();        // 欄 → 「,」を点で入れてある（'dot'）／桁区切りと分かった（'group'）
 const put=t=>document.execCommand('insertText',false,t);
 const tell=el=>el.dispatchEvent(new Event('input',{bubbles:true}));
 document.addEventListener('beforeinput',e=>{
  const el=e.target,t=e.data;
  if(!isNum(el)||e.isComposing||!t||!/[,，、､。｡]/.test(t)||!e.cancelable)return;
  e.preventDefault();
  if(t.length>1){put(WL.numericInput.text(t));return}
  if(/[。｡]/.test(t)){put('.');return}
  if(commas.get(el)==='group')return;
  if(commas.get(el)==='dot'&&el.value.includes('.')){   // 2つ目の「,」が来た＝桁区切り
   commas.set(el,'group');el.value=el.value.replace('.','');tell(el);return;
  }
  commas.set(el,'dot');put('.');
 },true);
 /* 変換で入った字は差し替えられないので、終わったあとに、落とされた点を戻す。 */
 document.addEventListener('compositionend',e=>{
  const el=e.target,t=e.data||'';
  if(!isNum(el)||!/[,，、､。｡]/.test(t))return;
  const fell=WL.numericInput.typing(t).replace(/[,.]/g,''),v=el.value;
  if(!fell||v.split(fell).length!==2)return;
  el.value=v.replace(fell,WL.numericInput.text(t));tell(el);
 },true);
 /* 数として読めない打ち方（「25-」「12-5」）を、ブラウザは**空として**渡す。そのまま受けると入っていた値が消えるので、
    離れるときに打つ前の値へ戻して字で言う（§9.900）。空の欄は`change`が来ないので、`focusout`でも見る。 */
 let held=null,before='';           // 打っている欄・打ち始める前の値
 document.addEventListener('focusin',()=>{held=null},true);
 document.addEventListener('beforeinput',e=>{const el=e.target;if(isNum(el)&&held!==el){held=el;before=el.value}},true);
 function putBack(el){
  if(!el.validity.badInput)return;
  const was=held===el?before:'';
  el.value='';el.value=was;tell(el);
  showToast(was?'数として読めないので、値を変えていません':'数として読めないので、入れていません',
   (was?`前の ${was} のままです。`:'')+'「-」や「e」が混ざっていないか見て、入れ直してください。',6000,null,'number-field');
 }
 document.addEventListener('focusout',e=>{if(isNum(e.target))putBack(e.target)},true);
 /* 打ち終わり。受け手（保存・計算）より先に決める。 */
 document.addEventListener('change',e=>{
  const el=e.target;if(!isNum(el))return;
  putBack(el);
  const was=commas.get(el);commas.delete(el);
  if(was==='dot'&&el.value.includes('.')){
   const v=WL.numericInput.text(el.value.replace('.',','));
   if(v!==el.value){el.value=v;tell(el)}
  }
  held=null;                       // 続けて打ち間違えたら、いま決めた値へ戻す
 },true);
})();
