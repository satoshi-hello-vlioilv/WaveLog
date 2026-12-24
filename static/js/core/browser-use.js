/* browser-use.js: ほかの PC のブラウザから使うときの、申し込みと許可（§9.837、利用者の指示「それ以外はブラウザからアクセスする形になります」）。
   決めるのはサーバー（`browsers.rs`・`lan.rs`）で、ここは見せるだけ。知らせは**在席の合図（15秒ごと）に相乗り**して届く（`body.browser`）。
     ブラウザの人        … 許可の前は帯の札「このブラウザ 見るだけ ▾」。押すと申し込む面（申し込む→許可を待つ→使える の段で言う）
     サーバー役の PC の人 … 申し込みがあるときだけ帯の札「申し込み 1件 ▾」。本文を覆わない・押しのけない（測定の手を止めない）
   許可したブラウザの一覧と受け口の入切は、マスタ管理の「ブラウザの利用」（master-browser.js）。 */
(function(){
 'use strict';
 const NAME_KEY='WaveLogBrowserNameV1',DONE_KEY='WaveLogBrowserAllowed';
 let state=null,pop=null,lost=false;   // lost: 待っていた申し込みが、断られたのでもなく消えた（サーバー役のアプリが開き直された）
 /* 直せる物の呼び名（申し込む側・許可する側・一覧で同じ字）。「見るだけ」は許可が無くてもできるので、選ばせない。 */
 const LEVELS=[['plan','予定'],['master','予定とマスタ']];
 const post=(url,body)=>api(url,{quiet:true,method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(withUserId(body))});
 const hm=iso=>String(iso||'').slice(11,16);
 const asks=()=>(state&&state.asks)||[];
 /* ブラウザの人がまだ許可されていないか。この間は「モード 閲覧」の札を出さない（同じことを2つの札で言わない）。 */
 const looking=()=>WL.base.inBrowser()&&!!state&&state.state!=='allowed';
 const segHtml=(rows,now,name)=>`<span class="mm-seg" role="radiogroup" aria-label="${esc(name)}">${rows.map(([k,t])=>
   `<button type="button" role="radio" aria-checked="${k===now}"${k===now?' class="is-on"':''} data-brw-seg="${k}">${esc(t)}</button>`).join('')}</span>`;
 const segValue=root=>root.querySelector('[data-brw-seg].is-on')?.dataset.brwSeg||'';
 function wireSeg(root){
  root.querySelectorAll('[data-brw-seg]').forEach(b=>{b.onclick=()=>b.parentElement.querySelectorAll('button').forEach(x=>{
   const on=x===b;x.classList.toggle('is-on',on);x.setAttribute('aria-checked',String(on))})});
 }
 /* いま何段目か。済んだ段は ✓（色だけで言わない）。 */
 const stepsHtml=(words,n)=>`<ol class="brw-steps">${words.map((t,i)=>
   `<li class="${i<n?'is-done':i===n?'is-now':''}"${i===n?' aria-current="step"':''}><i aria-hidden="true">${i<n?'✓':i+1}</i>${esc(t)}</li>`).join('')}</ol>`;
 const ASK_STEPS=['申し込む','許可を待つ','使える'];
 /* その名乗りがいまの権限で何をできるか（サーバーの`can`）。行が無ければ、許可する人がここで選ぶ。 */
 const canText=c=>c.master?'予定とマスタ':c.plan?'予定':'見るだけ';

 /* 札の席は2つ: 帯と、測定画面の左の下（測定画面は帯を覆う。測っている人に届かないと、申し込みが気づかれないまま待つ）。
    どちらも同じ札で、出入りしてもほかの物は動かない席。 */
 const SEATS=[['browserChip','.hd-status','prepend'],['browserChipMeasure','.action-rail','append']];
 let owner=null;
 function chips(){
  return SEATS.map(([id,sel,how])=>{
   let c=document.getElementById(id);const host=document.querySelector(sel);
   if(c||!host)return c;
   c=document.createElement('button');
   c.type='button';c.id=id;c.className='hd-chip hd-chip-browser';c.hidden=true;
   c.setAttribute('aria-haspopup','dialog');c.setAttribute('aria-expanded','false');
   c.innerHTML='<span class="hd-chip-key"></span><b class="hd-chip-val"></b><i class="hd-caret" aria-hidden="true">▾</i>';
   c.onclick=()=>open(c);host[how](c);
   return c;
  }).filter(Boolean);
 }
 /* 許可されて開き直したあとの一言。直せる範囲はサーバーの答え（モードと権限）が届いてから言う。 */
 function greet(){
  if(!WL.base.inBrowser()||!accessMode.loginId)return;
  try{if(!sessionStorage.getItem(DONE_KEY))return;sessionStorage.removeItem(DONE_KEY)}
  catch(e){WL.quiet.note('許可の知らせを出せない（使うのには差し支えない）',e);return}
  showToast('許可されました',`このブラウザで、${accessMode.canEditFieldMaster?'予定とマスタ':'予定'}を直せるようになりました。`,6000);
 }
 function paint(){
  greet();
  const n=asks().length;
  const [k,v,tip]=looking()?(state.state==='waiting'?['このブラウザ','許可待ち','サーバー役の PC で許可されるのを待っています（押すとくわしく）']
     :['このブラウザ','見るだけ','予定を直すには許可が要ります（押すと申し込めます）'])
   :['ブラウザの申し込み',`${n}件`,'ほかの PC のブラウザから、使いたいという申し込みが来ています（押すと確かめて許可できます）'];
  chips().forEach(c=>{
   c.hidden=!(looking()||n);
   c.querySelector('.hd-chip-key').textContent=k;c.querySelector('.hd-chip-val').textContent=v;c.title=tip;
  });
  const mode=document.getElementById('accessModeBadge');if(mode&&WL.base.inBrowser())mode.hidden=looking();
 }
 function apply(b){
  if(!b)return;
  const was=state,same=JSON.stringify(b)===JSON.stringify(state);
  if(same)return;
  state=b;
  if(WL.base.inBrowser()&&was){
   /* 許可された: 名乗り・権限・モードが丸ごと変わるので開き直す（見るだけだったので、失う物は無い）。 */
   if(was.state!=='allowed'&&b.state==='allowed'){try{sessionStorage.setItem(DONE_KEY,'1')}catch(e){WL.quiet.note('知らせの印を残せない（知らせが出ないだけ）',e)}location.reload();return}
   if(was.state==='waiting'&&(b.state==='none'||b.state==='refused')){
    lost=b.state==='none';
    const [title,detail]=noWord();if(!pop)showToast(title,detail,8000);   // 面を閉じている人にも届くように
   }
   if(was.state==='allowed'&&b.state!=='allowed'){location.reload();return}
  }
  paint();
  if(pop){if(asks().length||looking())fill(pop);else WL.popMenu.close()}
  if(JSON.stringify((was||{}).asks||[])!==JSON.stringify(asks()))document.dispatchEvent(new CustomEvent('wl:browser-asks'));
 }
 /* いますぐ聞き直す（申し込んだ・許可した直後。ふだんは在席の合図が運ぶ）。 */
 async function refresh(){
  if(WL.base.inBrowser())apply({...await api('/api/browsers/me',{quiet:true}),asks:asks()});
  else{const r=await api('/api/browsers',{quiet:true});apply({...(state||{state:'window'}),asks:r.canJudge?r.waiting:[]})}
 }

 // ---- 面の中身
 /* 通らなかった訳と、先にすること（題・1文）。通らなかったのでなければ null。 */
 const noWord=()=>state.state==='refused'?['申し込みは断られました',`サーバー役の PC（${state.server}）の人に声をかけてから、申し込み直してください。`]
  :lost?['もう一度申し込んでください',`サーバー役の PC（${state.server}）のアプリが開き直されて、申し込みが消えました。`]:null;
 function askHtml(){
  if(state.state==='waiting')return `<h4>許可を待っています</h4>${stepsHtml(ASK_STEPS,1)}
   <p>サーバー役の PC（${esc(state.server)}）の画面に「${esc(state.name)}・${esc(state.pc)}」と出ています。許可されると、この画面が自動で切り替わります。</p>
   <div class="brw-row"><button type="button" class="mm-btn-ghost" data-brw-again>申し込みを書き直す</button></div>`;
  return `<h4>${noWord()?noWord()[0]:'予定を直すには許可が要ります'}</h4>
   <p>${noWord()?esc(noWord()[1])
     :`いまは見るだけです。サーバー役の PC（${esc(state.server)}）で、1回だけ許可をもらいます。`}</p>
   ${stepsHtml(ASK_STEPS,0)}${formHtml()}`;
 }
 function formHtml(){
  let m={};try{m=JSON.parse(localStorage.getItem(NAME_KEY)||'{}')}catch(e){WL.quiet.note('前に入れた名前を読めない（空の欄から始める）',e)}
  const v={name:state.name||m.name||'',pc:state.pc||m.pc||''};
  return `<form class="brw-form"><label for="brwName">名前</label><input id="brwName" maxlength="40" autocomplete="off" placeholder="例）田中" value="${esc(v.name)}">
   <label for="brwPc">この PC の名前</label><input id="brwPc" maxlength="40" autocomplete="off" placeholder="例）事務所の PC" value="${esc(v.pc)}">
   <span>直したい物</span>${segHtml(LEVELS,m.want||'plan','直したい物')}
   <p class="brw-err" role="alert" hidden></p><button class="mm-btn-primary">許可を申し込む</button></form>`;
 }
 function allowHtml(){
  const w=asks()[0],rest=asks().length-1;
  return `<h4>ブラウザの申し込み${rest?`<small>あと ${rest}件</small>`:''}</h4>
   <div class="brw-who"><b>${esc(w.name)}</b><span>${esc(w.pc)}</span></div>
   <p class="brw-from">${esc(hm(w.at))} に ${esc(w.from)} から</p>
   <p>心当たりのある相手だけ許可してください。</p>
   <div class="brw-can"><span>直せる物${w.can?'':`<small>（相手の希望は「${esc(wantText(w))}」）</small>`}</span>${w.can?`<b>${esc(canText(w.can))}</b><small>（アクセス権限に登録済み）</small>`:segHtml(LEVELS,w.want||'plan','直せる物')}</div>
   <p class="brw-err" role="alert" hidden></p>
   <div class="brw-row"><button type="button" class="mm-btn-ghost" data-brw-no>断る</button><button type="button" class="mm-btn-ghost" data-brw-later>あとで</button><span class="brw-fill"></span>
    <button type="button" class="mm-btn-primary" data-brw-ok>許可する</button></div>`;
 }
 const wantText=w=>(LEVELS.find(([k])=>k===w.want)||LEVELS[0])[1];
 const say=(root,e)=>{const p=root.querySelector('.brw-err');if(p){p.textContent=e.message||String(e);p.hidden=false}};
 function wireForm(el){
  const form=el.querySelector('form');if(!form)return;
  form.onsubmit=async ev=>{
   ev.preventDefault();
   const body={name:form.querySelector('#brwName').value.trim(),pc:form.querySelector('#brwPc').value.trim(),want:segValue(form)};
   try{
    await post('/api/browsers/ask',body);lost=false;
    try{localStorage.setItem(NAME_KEY,JSON.stringify(body))}catch(e){WL.quiet.note('名前を覚えられない（次も打つだけ）',e)}
    form.remove();await refresh();if(pop===el)fill(el);
   }catch(e){say(el,e)}
  };
 }
 function fill(el){
  /* 打っている途中の欄は描き直さない（在席の合図が来ても字を消さない）。 */
  if(looking()&&el.querySelector('.brw-form')&&el.contains(document.activeElement))return;
  el.innerHTML=looking()?askHtml():allowHtml();wireSeg(el);
  wireForm(el);
  const on=(sel,f)=>{const b=el.querySelector(sel);if(b)b.onclick=f};
  on('[data-brw-again]',()=>{el.querySelector('.brw-row').outerHTML=formHtml();wireSeg(el);wireForm(el);el.querySelector('input').focus()});
  on('[data-brw-later]',()=>WL.popMenu.close());
  on('[data-brw-ok]',()=>decide(asks()[0],segValue(el)).catch(e=>say(el,e)));
  on('[data-brw-no]',()=>refuse(asks()[0]).catch(e=>say(el,e)));
 }
 function open(c){
  if(!state)return;
  const again=pop&&owner===c;
  if(pop)WL.popMenu.close();
  if(again)return;
  const el=document.createElement('div');
  el.className='wl-menu brw-pop';el.setAttribute('role','dialog');el.setAttribute('aria-label',looking()?'このブラウザの許可':'ブラウザの申し込み');
  fill(el);document.body.append(el);pop=el;owner=c;c.setAttribute('aria-expanded','true');
  WL.popMenu.open(el,{anchor:c,owner:c,align:c.closest('.action-rail')?'start':undefined,
   onClose:()=>{el.remove();if(pop===el)pop=null;c.setAttribute('aria-expanded','false')}});
  el.querySelector('input')?.focus();
 }
 async function decide(w,level){
  await post('/api/browsers/allow',{no:w.no,level});
  showToast('許可しました',`${w.name}（${w.pc}）のブラウザが使えるようになりました。`,4000);
  await refresh();
 }
 async function refuse(w){
  await post('/api/browsers/refuse',{no:w.no});
  showToast('申し込みを断りました',`${w.name}（${w.pc}）`,3200);
  await refresh();
 }
 WL.browserUse={apply,paint,open,refresh,decide,refuse,looking,segHtml,segValue,wireSeg,stepsHtml,canText,wantText,hm,LEVELS,state:()=>state};
})();
