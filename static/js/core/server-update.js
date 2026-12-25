/* server-update.js: 動いているサーバーの WaveLog を、ブラウザから更新する（§9.843、利用者の指示「開発者とメンテナンス者からはサーバーで起動しているアプリのアップデートをブラウザ経由でかけられるように」）。
   頼むのは「アプリの更新」（master-servers.js）で、いつ開き直してよいかを決めるのはサーバー（`server_update.rs`）。ここは頼まれた側と、替わったあとの画面。
     サーバー役の PC の窓 … 頼みは在席の合図に載って届く（`body.updateAsk`）。失う物の有無を2秒ごとに返し、待つあいだはヘッダーの札、秒読みは画面の下の帯で言う。
                          帯は下に席を取る（何も覆わない）・焦点を取らない（測定器の Enter で押されない）。「いま更新」「今回は更新しない」を選べる
     ブラウザ             … サーバーの版（`body.version`）が替わったら、画面も新しい物に読み直す */
(function(){
 'use strict';
 const SAY_MS=2000,AWAY_MS=300000;
 const page=WL.base.newId();
 let ask=null,timer=0,saying=false,leaving=false,touched=Date.now(),born='',bar=null;
 ['pointerdown','keydown','wheel'].forEach(t=>window.addEventListener(t,()=>{touched=Date.now()},{capture:true,passive:true}));

 // ---- 頼まれた側（窓）
 /* 失う物の訳（1つ1文）。保存してあっても、測定画面を使っているあいだは手を止めさせない（5分さわらなければ、席を外したと見なす）。 */
 function reasons(){
  const m=document.getElementById('measureModal'),used=m&&!m.hidden&&Date.now()-touched<AWAY_MS;
  return [...WL.closeGuard.reasons().map(r=>r.split('。')[0]),used?'測定画面を使っています':''].filter(Boolean);
 }
 async function say(word){
  if(saying||leaving||!ask)return;
  saying=true;
  try{
   const r=await api('/api/app/update/say',{quiet:true,method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({page,why:reasons(),word:word||''})});
   ask=r.ask&&['asked','silent','busy','count','going'].includes(r.ask.state)?r.ask:null;
   if(r.go){leaving=true;paint();await WL.restartNow();leaving=false}
  }catch(e){WL.quiet.note('更新の頼みに返事できない（次でまた返す）',e)}
  finally{saying=false}
  paint();next();
 }
 function next(){clearTimeout(timer);if(ask&&!leaving)timer=setTimeout(say,SAY_MS)}
 /* 見せ方は2つ。手が空くのを待つあいだ（長い）はヘッダーの札1つ——作業の邪魔をしない。秒読みと開き直し（短い）だけ、画面の下の帯。 */
 function paint(){
  const state=leaving?'going':ask?ask.state:'',count=state==='count',going=state==='going';
  paintChip(state==='busy');
  if(!count&&!going){if(bar)bar.hidden=true;return}
  if(!bar){
   bar=document.createElement('div');
   bar.id='serverUpdateBar';bar.className='upd-bar';bar.setAttribute('role','status');
   bar.innerHTML='<i class="fa-solid fa-rotate" aria-hidden="true"></i><div class="upd-bar-text"><b></b><small></small></div><button type="button" data-upd="hold">今回は更新しない</button><button type="button" data-upd="now">いま更新</button><span class="upd-bar-left" aria-hidden="true"></span>';
   bar.querySelectorAll('[data-upd]').forEach(b=>{b.onmousedown=e=>e.preventDefault();b.onclick=()=>say(b.dataset.upd)});
   document.body.append(bar);
  }
  bar.hidden=false;
  bar.querySelector('b').textContent=going?'開き直して更新しています…':`${ask.left}秒後に、WaveLog を開き直して更新します`;
  bar.querySelector('small').textContent=`${ask.who}さんの頼みです（${ask.have} → ${ask.want}）。入れたデータは残ります${going?'':'。'+LATER}`;
  bar.style.setProperty('--left',going?'0':String(ask.left/30));
  bar.querySelectorAll('button').forEach(b=>{b.hidden=going});
 }
 const LATER='断ると、また頼まれるまで更新しません';
 let chip=null;
 function paintChip(on){
  if(!on){if(chip){chip.hidden=true;if(chip.getAttribute('aria-expanded')==='true')WL.popMenu.close()}return}
  if(!chip){
   chip=document.createElement('button');
   chip.id='serverAskChip';chip.type='button';chip.className='hd-chip';chip.setAttribute('aria-haspopup','dialog');chip.setAttribute('aria-expanded','false');
   chip.innerHTML='<span class="hd-chip-key">更新</span><b class="hd-chip-val">頼まれています</b><i class="hd-caret" aria-hidden="true">▾</i>';
   chip.onclick=openChip;
   document.getElementById('updateNotice').before(chip);
  }
  chip.hidden=false;chip.title=`${ask.who}さんが更新を待っています（${ask.why[0]}・押すとくわしく）`;
 }
 function openChip(){
  if(chip.getAttribute('aria-expanded')==='true'){WL.popMenu.close();return}
  const el=document.createElement('div');
  el.className='wl-menu update-pop';el.setAttribute('role','dialog');el.setAttribute('aria-label','頼まれている更新');
  el.innerHTML=`<h4>${esc(ask.who)}さんが、更新を待っています</h4><div class="up-vv"><span>この PC</span><b>${esc(ask.have)}</b><span aria-hidden="true">→</span><b>${esc(ask.want)}</b></div>
   <p>いま: ${esc(ask.why.join('・'))}<br>済んだら、30秒数えてから開き直します。入れたデータは残ります。<br>${LATER}。</p><div class="up-row"><button type="button" data-upd-hold>今回は更新しない</button></div>`;
  document.body.append(el);chip.setAttribute('aria-expanded','true');
  el.querySelector('button').onclick=()=>{WL.popMenu.close();say('hold')};
  WL.popMenu.open(el,{anchor:chip,owner:chip,onClose:()=>{el.remove();chip.setAttribute('aria-expanded','false')}});
 }

 // ---- サーバーが新しくなった（ブラウザ）
 const free=()=>!WL.closeGuard.reasons().length&&![...document.querySelectorAll('.modal,.record-modal,.wl-menu')].some(e=>e.offsetWidth)&&!/^(INPUT|TEXTAREA|SELECT)$/.test(document.activeElement?.tagName||'');
 function reload(version){
  if(document.getElementById('serverNewBar'))return;
  if(free()){location.reload();return}
  const el=document.createElement('div');
  el.id='serverNewBar';el.className='upd-bar';el.setAttribute('role','status');
  el.innerHTML=`<i class="fa-solid fa-rotate" aria-hidden="true"></i><div class="upd-bar-text"><b>サーバーが ${esc(version)} になりました</b><small>画面も新しくするため、手が空いたら読み直してください</small></div><button type="button" class="is-go">読み直す</button>`;
  el.querySelector('button').onclick=()=>location.reload();
  document.body.append(el);
 }

 /* 在席の合図（15秒ごと・base.js）が運ぶ答え。 */
 function beat(body){
  const v=String(body&&body.version||'');
  if(WL.base.inBrowser()){if(v&&born&&v!==born)reload(v);born=born||v;return}
  const had=!!ask;
  if(body&&body.updateAsk)ask=body.updateAsk;
  if(ask&&!had)say();
 }
 WL.serverUpdate={beat,say,reasons,asked:()=>ask};
})();
