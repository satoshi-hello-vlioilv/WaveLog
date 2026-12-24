"use strict";
/* master-browser.js: マスタ管理の「ブラウザの利用」（§9.837・利用者の指示「設備ごとに1台サーバー役PCとする形で運用」）。
   上＝この PC とほかの PC の図（受け口が開いているか・届いているか・開くアドレス）／下＝待っている申し込みと、許可したブラウザ。
   決めるのはサーバー（`lan.rs`の`door`・`browsers.rs`）。この画面はサーバー役の PC の窓にだけ出る（`serverOnly`）。 */
(function(){
 const {mountSetPage,setTableHtml,tipHtml}=WL.mm,B=WL.browserUse;
 const st={door:null,list:null,err:'',timer:0,pick:{}};
 const send=(url,body)=>api(url,{quiet:true,method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(withUserId(body))});
 const COLS='minmax(110px,1fr) minmax(170px,1.4fr) 300px 120px minmax(90px,.8fr) 230px';
 const cols=(when,who)=>COLS.split(/ (?![^(]*\))/).map((w,i)=>({w,label:['名前','PC','直せる物',when,who,''][i]}));

 async function load(force){
  const form=$('#masterMaintForm'),list=$('#masterMaintList');if(!form||!list)return;
  if(force||!st.door){form.innerHTML='';list.innerHTML='<div class="mm-empty">ブラウザの受け口を確かめています…</div>'}
  await read();
  clearInterval(st.timer);
  /* 開けた直後は「届いたか」を待って見ている画面なので、10秒ごとに読み直す。画面を離れたら止める。 */
  st.timer=setInterval(()=>{if(!document.getElementById('brwPage')){clearInterval(st.timer);return}read()},10000);
 }
 async function read(){
  try{[st.door,st.list]=await Promise.all([api('/api/browsers/door',{quiet:true}),api('/api/browsers',{quiet:true})]);st.err=''}
  catch(e){st.err=e.message||String(e)}
  render();
 }

 /* 線の上の札。言うのはサーバーが見た事実だけ——下の表と食い違わないよう、申し込みや許可が在るのに「届いていない」とは言わない。 */
 function wireOf(d){
  if(!d.open)return ['is-off','閉じています',''];
  if(d.seen)return ['is-ok','届いています',`最後 ${B.hm(d.seen.at)}`];
  if(st.list.waiting.length)return ['is-wait','この PC からだけ届いています','ほかの PC からは、まだです'];
  if(st.list.allowed.length)return ['is-wait','開いています','開き直してから、まだ誰も来ていません'];
  return ['is-wait','まだ届いていません','開くのを待っています'];
 }
 function figureHtml(){
  const d=st.door,[u,ip]=d.urls,wire=wireOf(d);
  const line=(x,copy)=>`<code class="brw-url">${esc(x.url)}</code>${copy?`<button type="button" class="mm-btn-ghost" data-brw-copy="${esc(x.url)}">コピー</button>`:''}`;
  /* 入切できない端末・モードでは、押す形にせず訳を言う（許可はどのモードでもできる）。 */
  const btn=(cls,on,label)=>d.blocked?`<small>${esc(d.blocked)}</small>`:`<button type="button" class="${cls}" data-brw-door="${on}">${label}</button>`;
  const left=d.open
   ?`<small>測定と、この設備のデータはこの PC が受け持ちます</small>${btn('mm-btn-ghost',0,'受け口を閉じる…')}`
   :`<small>開けると、ほかの PC のブラウザから、この設備の予定を見られます</small>${btn('mm-btn-primary',1,'受け口を開ける')}`;
  const right=d.open
   ?`<small>ブラウザで、このアドレスを開きます</small><span class="brw-line">${line(u,true)}</span>
     <span class="brw-line is-sub">${ip?`<small>PC の名前で開けなければ</small>${line(ip,true)}`:''}<button type="button" class="mm-btn-ghost" data-brw-help>つながらないとき…</button></span>`
   :`<small>開けたあと、ブラウザでこのアドレスを開きます</small><span class="brw-line">${line(u,false)}</span>`;
  return `<div class="brw-fig" id="brwPage"><div class="brw-node"><span class="brw-k">サーバー役</span><b>この PC　${esc(d.name)}</b>${left}</div>
   <div class="brw-wire ${wire[0]}"><span class="mm-set-tag">${wire[1]}</span>${wire[2]?`<small>${esc(wire[2])}</small>`:''}</div>
   <div class="brw-node${d.open?'':' is-off'}"><b>ほかの PC</b>${right}</div></div>${d.error?`<p class="brw-err">${esc(d.error)}</p>`:''}`;
 }
 const pcCell=(pc,from)=>`${esc(pc)}${from?` <small class="brw-from">${esc(from)}</small>`:''}`;
 function waitRows(){
  return st.list.waiting.map(w=>({attrs:` data-brw-no="${w.no}"`,cells:[`<b>${esc(w.name)}</b>`,pcCell(w.pc,w.from),
   w.can?`${esc(B.canText(w.can))}<small class="brw-from">（登録済み）</small>`:`${B.segHtml(B.LEVELS,st.pick[w.no]||w.want||'plan','直せる物')}<small class="brw-from">希望は「${esc(B.wantText(w))}」</small>`,esc(B.hm(w.at)),'',
   st.list.canJudge?'<span class="brw-acts"><button type="button" class="mm-btn-ghost" data-brw-refuse>断る</button><button type="button" class="mm-btn-ghost is-go" data-brw-allow>許可する</button></span>':'']}));
 }
 function okRows(){
  return st.list.allowed.map(a=>({attrs:` data-brw-id="${esc(String(a.id))}"`,cells:[`<b>${esc(a.name)}</b>`,pcCell(a.pc),
   a.can?esc(B.canText(a.can)):'<span class="mm-set-warn">権限の登録がありません</span>',esc(String(a.at||'').slice(5,10).replace('-','/')),esc(a.by||''),
   st.list.canJudge?'<span class="brw-acts"><button type="button" class="mm-btn-ghost" data-brw-remove>取り消す…</button></span>':'']}));
 }
 /* 初めの1台を許可するまでは、いま何段目かを見せておく（開けたあとに手順が消えると、次にすることが分からない）。 */
 function stepsBody(){
  const now=!st.door.open?0:st.list.waiting.length?2:1;
  return `<section><h4 class="brw-h">使えるようになるまで</h4>${B.stepsHtml(['この PC で受け口を開ける','ほかの PC でアドレスを開いて申し込む','この PC で許可する'],now)}${now<2?'\n   <p class="brw-note">申し込みが来ると、画面の上の帯に「ブラウザの申し込み」の札が出ます（測定の画面では左の下）。画面は動かないので、手が空いたときに確かめられます。</p>':''}</section>`;
 }
 function bodyHtml(){
  const w=waitRows(),a=okRows();
  /* 0件の表は出さない（空の表を2枚積むと、在る方が下へ押し出される）。申し込みの件数は帯の札が言う（同じ数を2か所に出さない）。 */
  const sec=(t,n,tip,cs,rows)=>rows.length?`<section><h4 class="brw-h">${t}${n?` <small>${n}</small>`:''}${tipHtml(tip)}</h4><div class="mm-list mm-set-list">${setTableHtml(cs,rows)}</div></section>`:'';
  return (a.length?'':stepsBody())
   +sec('待っている申し込み','','心当たりのある相手だけ許可してください。許可すると、アクセス権限マスタにその人の行ができます（もう在れば、その権限のまま）。',cols('申し込み',''),w)
   +sec('許可したブラウザ',`${a.length}台`,'直せる物は、アクセス権限マスタの行で変えられます。取り消すと、次の操作から見るだけになります。',cols('許可した日','許可した人'),a);
 }
 function render(){
  const form=$('#masterMaintForm'),list=$('#masterMaintList');if(!form)return;
  if(!st.door||!st.list){if(list)list.innerHTML=`<div class="mm-empty error">読めませんでした: ${esc(st.err)}</div>`;return}
  /* 選んでいる途中の「直せる物」は、読み直しても選んだまま。 */
  st.pick=Object.fromEntries([...form.querySelectorAll('[data-brw-no]')].map(r=>[r.dataset.brwNo,B.segValue(r)]));
  mountSetPage({key:'browserUse',figure:figureHtml(),secs:[{key:'all',name:'',body:bodyHtml()}]});
  B.wireSeg(form);
  const on=(sel,f)=>form.querySelectorAll(sel).forEach(b=>{b.onclick=()=>f(b)});
  on('[data-brw-door]',b=>door(b.dataset.brwDoor==='1'));
  on('[data-brw-copy]',b=>{WL.base.copyText(b.dataset.brwCopy).then(()=>showToast('アドレスをコピーしました','メールやチャットに貼って渡せます。',3200),
   ()=>showToast('コピーできませんでした','アドレスを押すと選べるので、Ctrl+C で写してください。',5200))});
  on('[data-brw-help]',help);
  const row=b=>st.list.waiting.find(w=>String(w.no)===b.closest('[data-brw-no]').dataset.brwNo);
  on('[data-brw-allow]',b=>run(()=>B.decide(row(b),B.segValue(b.closest('[data-brw-no]')))));
  on('[data-brw-refuse]',b=>run(()=>B.refuse(row(b))));
  on('[data-brw-remove]',b=>remove(st.list.allowed.find(a=>String(a.id)===b.closest('[data-brw-id]').dataset.brwId)));
 }
 async function run(f){
  try{await f()}catch(e){await alertModal({title:'できませんでした',message:e.message||String(e)})}
  await read();
 }
 async function door(on){
  if(!on){
   const n=st.list.allowed.length;
   if(!await confirmModal({title:'受け口を閉じますか？',danger:true,confirmLabel:'受け口を閉じる',
    message:`ほかの PC のブラウザは、この PC につながらなくなります${n?`（許可した ${n}台）`:''}。許可はそのまま残り、開け直せばまた使えます。`}))return;
  }
  await run(async()=>{st.door=await send('/api/browsers/door',{on});showToast(on?'受け口を開けました':'受け口を閉じました',on?'アドレスを、使う人に渡してください。':'',4000)});
 }
 async function remove(a){
  if(!a||!await confirmModal({title:'ブラウザの許可を取り消しますか？',danger:true,confirmLabel:'許可を取り消す',facts:[a.name,a.pc],
   message:'次の操作から見るだけになります。もう一度使うには、申し込み直してもらいます。'}))return;
  await run(()=>send('/api/browsers/remove',{id:a.id}));
 }
 /* つながらないとき: 疑う順に。ファイアウォールの1行は管理者の権限が要るので、そのまま渡せる字で出す。 */
 async function help(){
  const d=st.door;
  await alertModal({title:'ほかの PC からつながらないとき',bodyHtml:`<ol class="brw-help"><li>同じ社内の網につながっているか、アドレスの字が合っているかを確かめます。</li>
   ${d.urls[1]?`<li>PC の名前で開けなければ、番地のアドレスで開きます: <code>${esc(d.urls[1].url)}</code></li>`:''}
   <li>それでも開けなければ、この PC の Windows ファイアウォールが止めています。管理者の権限で開いた「コマンド プロンプト」に、次の1行を貼って実行します（版を上げても、やり直しは要りません）。
   <code class="brw-cmd">${esc(d.firewall)}</code></li></ol>`});
 }
 document.addEventListener('wl:browser-asks',()=>{if(document.getElementById('brwPage'))read()});
 WL.mm.registerSpecial('browser-use',{load});
})();
