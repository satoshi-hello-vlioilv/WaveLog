"use strict";
/* master-browser.js: マスタ管理の「ブラウザの利用」（§9.837・利用者の指示「設備ごとに1台サーバー役PCとする形で運用」）。
   上＝どの設備をどの PC が受け持つかの表（この PC の行で受け口を入切する・§9.839）／下＝待っている申し込みと、許可したブラウザ。
   決めるのはサーバー（`lan.rs`の`door`・`browsers.rs`）。この画面はサーバー役の PC の窓にだけ出る（`serverOnly`）。 */
(function(){
 const {mountSetPage,setTableHtml,tipHtml}=WL.mm,B=WL.browserUse;
 const st={door:null,list:null,servers:[],err:'',timer:0,pick:{}};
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
  try{
   const [door,list,map]=await Promise.all([api('/api/browsers/door',{quiet:true}),api('/api/browsers',{quiet:true}),api('/api/servers',{quiet:true}),WL.records.loadEquipmentMaster()]);
   st.door=door;st.list=list;st.servers=map.servers;st.err='';
  }
  catch(e){st.err=e.message||String(e)}
  render();
 }

 /* 線の上の札。言うのはサーバーが見た事実だけ——下の表と食い違わないよう、申し込みや許可が在るのに「届いていない」とは言わない。 */
 function wireOf(d){
  if(d.seen)return ['ok','届いています',`最後 ${B.hm(d.seen.at)}`,'ok'];
  if(st.list.waiting.length)return ['stop','この PC からだけ届いています','ほかの PC からは、まだです','open'];
  if(st.list.allowed.length)return ['open','開いています','開き直してから、まだ誰も来ていません','open'];
  return ['stop','まだ届いていません','開くのを待っています','open'];
 }
 /* 設備とサーバー役の PC の表（§9.839）。この PC の行が図を兼ねる——受け口の入切・アドレス・届いているかを、その行の中で言う。
    受け持つ設備の既定はこの PC の使用設備。別の PC が受け持っていれば「替わりの設備」を勧めず、このまま使えると言う。 */
 const MAP=['132px','64px','220px','250px','270px','minmax(220px,1fr)'].map((w,i)=>({w,label:['設備','','サーバー役の PC','いま','ブラウザで開くアドレス',''][i]}));
 const same=(a,b)=>WL.base.normalizeCourseText(a)===WL.base.normalizeCourseText(b);
 const btn=(on,eq,label,main)=>`<button type="button" class="${main?'mm-btn-primary':'mm-btn-ghost'}" data-brw-door="${on}" data-brw-eq="${esc(eq)}">${esc(label)}</button>`;
 const urlHtml=(u,copy)=>`<span class="brw-line"><code class="brw-url">${esc(u)}</code>${copy?`<button type="button" class="mm-btn-ghost" data-brw-copy="${esc(u)}">コピー</button>`:''}</span>`;
 /* この PC の行にする設備。決めてあればそれ、まだならこの PC の使用設備（別の PC が受け持っていれば、この PC の行は無い）。 */
 function mineOf(){
  const eq=st.door.mine.equipment||WL.equipment.get(),m=eq&&serverOf(eq);
  return eq&&!(m&&!m.here&&m.running)?eq:'';
 }
 const held=()=>st.door.open&&st.door.mine.serving;
 const serverOf=name=>st.servers.find(s=>same(s.equipment,name));
 function names(){
  const all=(WL.records.equipmentMasterState.items||[]).map(x=>x.name);
  [...st.servers.map(s=>s.equipment),mineOf()].forEach(n=>{if(n&&!all.some(x=>same(x,n)))all.push(n)});
  return all;
 }
 function mineRow(name){
  const d=st.door,on=held(),wire=wireOf(d),m=serverOf(name),from=m&&!m.here?`<small class="brw-from">いまは ${esc(m.pc)}（止まっています）</small>`:'';
  const act=d.blocked?`<small>${esc(d.blocked)}</small>`:on?btn(0,'','受け口を閉じる…'):btn(1,name,d.open?`${name} を受け持つ`:`${name} で受け口を開ける`,true);
  return {cls:'is-me',cells:[`<b>${esc(name)}</b>`,WL.equipServer.lineHtml(on?wire[3]:'shut'),`<span class="brw-line"><b>この PC</b>${esc(d.name)}${from}</span>`,
   on?`<span class="brw-wire">${WL.equipServer.tagHtml(wire[0],wire[1])}<small>${esc(wire[2])}</small></span>`
    :`<span class="brw-wire">${WL.equipServer.tagHtml('none',d.open?'まだ受け持っていません':'閉じています')}</span>`,
   d.open?urlHtml(d.urls[0].url,true):'<small>開けると、ここに出ます</small>',act]};
 }
 function otherRow(name){
  const d=st.door,m=serverOf(name),used=same(name,WL.equipment.get());
  if(!m)return {cells:[`<b>${esc(name)}</b>`,WL.equipServer.lineHtml('none'),'<span class="brw-from">サーバー未定</span>','','',
   d.blocked?'':btn(1,name,held()?`${name} に替える…`:`${name} で受け口を開ける`)]};
  return {cells:[`<b>${esc(name)}</b>`,WL.equipServer.lineHtml(m.running?'ok':'stop'),`${esc(m.pc)}${used?' <small class="brw-from">（この PC の使用設備）</small>':''}`,
   WL.equipServer.tagHtml(m.running?'ok':'stop',m.running?'動いています':'止まっています'),m.url?`<span class="${m.running?'':'brw-off'}">${urlHtml(m.url,m.running)}</span>`:'',
   m.running?(used?'<small>この PC ですることはありません</small>':''):d.blocked?'':btn(1,name,'この PC が引き継ぐ…')]};
 }
 function mapHtml(){
  const d=st.door,mine=mineOf(),all=names(),ip=d.open&&d.urls[1];
  const foot=[ip?`<span class="brw-line"><small>PC の名前で開けなければ</small>${urlHtml(ip.url,true)}</span>`:'',d.open?'<button type="button" class="mm-btn-ghost" data-brw-help>つながらないとき…</button>':''].join('');
  const none=all.length?'':`<p class="brw-note">設備マスタに設備を登録すると、この PC が受け持つ設備を選べます。</p>${d.open||d.blocked?'':btn(1,'','受け口を開ける',true)}`;
  return `<section id="brwPage" class="brw-map"><h4 class="brw-h">設備とサーバー役の PC${tipHtml('1つの設備のサーバーは1台です。ほかの PC のブラウザは、設備を選ぶと、その設備を受け持つ PC の画面へ移ります。止まっているサーバーは、ほかの PC が引き継げます。')}</h4>
   ${all.length?`<div class="mm-list mm-set-list">${setTableHtml(MAP,all.map(n=>same(n,mine)?mineRow(n):otherRow(n)))}</div>`:none}${foot?`<div class="brw-foot">${foot}</div>`:''}
   ${[d.error,d.open&&d.mine.why].filter(Boolean).map(t=>`<p class="brw-err">${esc(t)}</p>`).join('')}</section>`;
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
  return (a.length||!(st.door.open||mineOf())?'':stepsBody())
   +sec('待っている申し込み','','心当たりのある相手だけ許可してください。許可すると、アクセス権限マスタにその人の行ができます（もう在れば、その権限のまま）。',cols('申し込み',''),w)
   +sec('許可したブラウザ',`${a.length}台`,'直せる物は、アクセス権限マスタの行で変えられます。取り消すと、次の操作から見るだけになります。',cols('許可した日','許可した人'),a);
 }
 function render(){
  const form=$('#masterMaintForm'),list=$('#masterMaintList');if(!form)return;
  if(!st.door||!st.list){if(list)list.innerHTML=`<div class="mm-empty error">読めませんでした: ${esc(st.err)}</div>`;return}
  /* 選んでいる途中の「直せる物」は、読み直しても選んだまま。 */
  st.pick=Object.fromEntries([...form.querySelectorAll('[data-brw-no]')].map(r=>[r.dataset.brwNo,B.segValue(r)]));
  mountSetPage({key:'browserUse',figure:mapHtml(),secs:[{key:'all',name:'',body:bodyHtml()}]});
  B.wireSeg(form);
  const on=(sel,f)=>form.querySelectorAll(sel).forEach(b=>{b.onclick=()=>f(b)});
  on('[data-brw-door]',b=>door(b.dataset.brwDoor==='1',b.dataset.brwEq));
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
 async function door(on,equipment){
  const ok=on?swapOk(equipment):confirmModal({title:'受け口を閉じますか？',danger:true,confirmLabel:'受け口を閉じる',
   message:`ほかの PC のブラウザは、この PC につながらなくなります${st.list.allowed.length?`（許可したブラウザ ${st.list.allowed.length}台）`:''}。許可はそのまま残り、開け直せばまた使えます。`});
  if(!await ok)return;
  await run(async()=>{st.door=await send('/api/browsers/door',on?{on,equipment}:{on});
   showToast(on?(equipment?`この PC が ${equipment} を受け持ちます`:'受け口を開けました'):'受け口を閉じました',on?'アドレスを、使う人に渡してください。':'',4000)});
 }
 /* 受け持ちが替わるときだけ、替わったあとに何が起きるかを確かめる（使用設備をそのまま受け持つときは聞かない）。 */
 async function swapOk(name){
  const now=held()?st.door.mine.equipment:'',m=serverOf(name);
  const row=(eq,a,b,why)=>`<li><b>${esc(eq)}</b><span>${esc(a)}<i aria-hidden="true">→</i><b>${esc(b)}</b></span>${why?`<small>${esc(why)}</small>`:''}</li>`;
  const old=m&&!m.here,off=now&&!same(now,name);
  if(!old&&!off)return true;
  return confirmModal({title:`この PC が「${name}」を受け持ちますか？`,confirmLabel:`${name} を受け持つ`,bodyHtml:`<ul class="brw-swap">${row(name,old?`${m.pc}（止まっています）`:'サーバー未定','この PC',old?`${m.pc} は、開き直してもこの設備を受け持てません。`:'')
   }${off?row(now,'この PC','サーバー未定','サーバーが決まるまで、どのブラウザからでも直せます。'):''}</ul>`});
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
