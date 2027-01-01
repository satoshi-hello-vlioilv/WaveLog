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
 /* 打ち終わり。受け手（保存・計算）より先に決める。 */
 document.addEventListener('change',e=>{
  const el=e.target;if(!isNum(el))return;
  const was=commas.get(el);commas.delete(el);
  if(was!=='dot'||!el.value.includes('.'))return;
  const v=WL.numericInput.text(el.value.replace('.',','));
  if(v!==el.value){el.value=v;tell(el)}
 },true);
})();
