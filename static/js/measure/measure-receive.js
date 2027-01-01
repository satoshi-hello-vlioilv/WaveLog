/* measure-receive.js —— カーソルがどこにあっても、測定器の値は測定値として受ける（§9.885）。

   測定器の転送はキーボードと同じ（字を打って Tab）なので、値は**焦点のある所**へ入る。品質メモに字を打った直後に測ると、
   値は記録されずにメモへ「DT110+050.02」と残り、ボタンや選ぶ欄に焦点があると跡も残らなかった。

   打たれた字を画面ぜんたいで控え、Tab で転送の形になったら、①入り込んだ欄を打つ前へ戻し ②受信欄と同じ道
   （`processDeviceInput()`）へ渡す。受信欄だけで受けた分には触らない（今までの道のまま）。

   **受けられないとき**（準備・確認の段、測定器を使わない項目、手動入力、確かめの窓）も、欄は打つ前へ戻して理由を言う（§9.888）。
   前は張力などの欄へ「110050.0」と入り、知らせも無いまま記録に残った。
   測定画面を開いていないとき（一覧・予定・マスタ）も同じに断る（§9.895）。 */
(function(){
 "use strict";
 const SHAPE=/(?:DT1\d\d\+\d+(?:\.\d+)?M?|(?:DT\d+)?\+#L\d+(?:\.\d+)?)$/i;
 const GAP_MS=2000,MAX=60;
 /* 1字ぶん: 字・焦点のある要素・その字が入る前の中身。 */
 let typed=[];
 /* 焦点の入った欄と、そのときの中身（まだ「変えた」と伝えていない字があるかを見分ける）。 */
 let entered={el:null,was:null};

 const seen=el=>!!el&&el.getClientRects().length>0;
 const measuring=()=>!!S.measure&&seen($('#measureModal'));
 const AGAIN='もう一度送ってください。';
 /* 受けられない理由と、次の一手（受けられるなら null）。受けるのは自動転送で、受信の帯が見えているあいだだけ。 */
 function refusal(){
  if(!measuring())return {why:`測定画面が開いていません。測るロットの測定画面を開いてから、${AGAIN}`};
  if(seen($('#appConfirmModal')))return {why:`確かめの窓が開いています。窓を閉じてから、${AGAIN}`};
  if(WL.measureSteps.current()!=='2')return {why:`測定の段ではありません。測定の段へ移ってから、${AGAIN}`,act:{label:'測定の段へ',run:()=>WL.measureSteps.go('2')}};
  const box=$('#inputStatusBox');
  if(!seen(box)||box.dataset.forced==='manual')return {why:`「${WL.measureItem.current()}」は手で入れる項目です。測定器で測る項目を選んでから、${AGAIN}`};
  if(S.measure.settings?.inputMode==='manual')return {why:`手動入力になっています。自動転送に切り替えてから、${AGAIN}`};
  return null;
 }
 const isText=el=>el.tagName==='TEXTAREA'||(el.tagName==='INPUT'&&/^(text|search|tel|number|date|time|datetime-local)$/.test(el.type));
 const isPick=el=>el.tagName==='SELECT';
 const contentOf=el=>isPick(el)?el.selectedIndex:isText(el)?el.value:null;
 const half=t=>WL.base.toHalfWidth(t).replace(/。/g,'.');

 function putBack(el,was){
  if(was===null||el===$('#deviceInput')||!el.isConnected||contentOf(el)===was)return;
  if(isPick(el))el.selectedIndex=was;
  else{
   el.value=was;el.dispatchEvent(new Event('input',{bubbles:true}));
   /* 人が打った字が無ければ「変えた」と言わない（合図で描き直す欄があり、カーソルを失う）。 */
   if(entered.el===el&&entered.was===was)return;
   entered={el,was};
  }
  el.dispatchEvent(new Event('change',{bubbles:true}));
 }
/* 打たれた字から転送を見つける。答えは{raw, 欄ごとの打つ前の中身}。受信欄だけで受けた分は、受けられるなら今までの道に任せる。 */
 function fromKeys(no){
  const text=half(typed.map(x=>x.ch).join('')),m=SHAPE.exec(text);
  if(!m)return null;
  const run=typed.slice(m.index),back=new Map();
  if(!no&&run.every(x=>x.el===$('#deviceInput')))return null;
  run.forEach(x=>{if(!back.has(x.el))back.set(x.el,x.was)});
  return {raw:m[0],back};
 }
 /* 日本語入力が入っていると、打った字がキーの合図に出ない。欄の中身（カーソルの手前）で見る。 */
 function fromField(el){
  if(!isText(el)||el===$('#deviceInput'))return null;
  const at=el.selectionStart??el.value.length,m=SHAPE.exec(half(el.value.slice(0,at)));
  return m?{raw:m[0],ime:true,back:new Map([[el,el.value.slice(0,m.index)+el.value.slice(at)]])}:null;
 }
 function onKey(e){
  const el=document.activeElement||document.body,now=Date.now();
  if(e.key==='Tab'||e.code==='Tab'){
   const no=refusal(),hit=fromKeys(no)||fromField(el);typed=[];
   if(!hit)return;
   e.preventDefault();e.stopImmediatePropagation();
   if(hit.ime)el.blur();                           /* 変換中なら、ここで確定させてから戻す */
   hit.back.forEach((was,x)=>putBack(x,was));      /* 欄を離れる前に戻す（離れた合図で、混ざった字が値になるため） */
   $('#deviceInput').value='';
   if(no){WL.measureInput.refused(hit.raw,no.why,no.act);return}
   el.blur?.();
   WL.measureInput.refocusDeviceInput();
   /* 測定の項目に合わない器などで断られたら、断った側がもう理由を言っている（§9.894）。 */
   if(WL.measureInput.processDeviceInput(hit.raw))showToast('測定値として受けました','カーソルが別の欄にありました。その欄の字は、打つ前のままです。',4000,null,'device-elsewhere');
   return;
  }
  if(e.key==='Shift'||e.key==='Process')return;
  if(e.key.length!==1||e.ctrlKey||e.metaKey||e.altKey){typed=[];return}
  if(typed.length&&now-typed[typed.length-1].at>GAP_MS)typed=[];
  typed.push({ch:e.key,el,was:contentOf(el),at:now});
  if(typed.length>MAX)typed.shift();
 }
 document.addEventListener('keydown',onKey,true);
 document.addEventListener('focusin',e=>{entered={el:e.target,was:contentOf(e.target)}});
})();
