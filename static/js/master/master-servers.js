/* master-servers.js: 「アプリの更新」の中の、動いているサーバーの表（§9.843）と、ブラウザから開く「アプリの更新」の入口。
   版を置く・配る版を選ぶのは今までの段（master-update.js）と同じ部品。ここは「どのサーバーがどの版か」と「更新する」だけを持つ。
   いつ開き直すかは頼まれたサーバーが決める（人が測定していれば待つ）ので、押したあとの行は待っている訳を言い続ける。 */
(function(){
 'use strict';
 window.WL=window.WL||{};
 const ASK_KEY='WaveLogServerUpdateV1',FAST=2000,SLOW=15000,GIVE_UP=180000;
 const st={list:null,err:'',timer:0,release:'',busy:new Set()};
 /* 頼んだサーバー（この画面が覚える）。開き直しているあいだは相手から答えが来ないので、何を待っているかはここが言う。 */
 const mem={
  all(){try{return JSON.parse(sessionStorage.getItem(ASK_KEY)||'{}')}catch(e){WL.quiet.note('頼んだ控えを読めない（無い物として続ける）',e);return {}}},
  put(id,v){const a=mem.all();if(v)a[id]=v;else delete a[id];sessionStorage.setItem(ASK_KEY,JSON.stringify(a))}};
 const send=body=>api('/api/servers/update',{quiet:true,method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(body)});

 /* 1行の答え: `step`＝いま何段目か（いまの版0→手が空くのを待つ1→開き直す2→配る版3・動いていなければ null）、`say`＝字、`act`＝押せること。 */
 function rowOf(s,rel=st.release){
  const m=mem.all()[s.id],a=s.ask,young=m&&Date.now()-m.at<GIVE_UP;
  const live=a&&['asked','silent','busy','count','going'].includes(a.state);
  if(s.state==='ok'&&rel&&s.version===rel)return {k:'done',step:3,say:m?'更新しました':'配る版です',fresh:!!m};
  if(live)return {k:'wait',step:['count','going'].includes(a.state)?2:1,act:a.state==='going'?'':'cancel',
   say:{asked:'返事を待っています',silent:'画面から返事がありません',busy:a.why[0],count:`あと ${a.left}秒で開き直します`,going:'開き直しています'}[a.state],
   sub:{silent:'その PC の画面が固まっているかもしれません',busy:'済んだら、自動で更新します',count:'その PC の画面にも出ています'}[a.state]||''};
  if(young&&m.want===rel&&s.state!=='ok')return {k:'wait',step:2,say:'開き直しています'};
  if(s.state==='stopped')return {k:'off',step:null,say:'止まっています',sub:'次に開いたときに、配る版になります'};
  if(s.state==='unreachable')return {k:'bad',step:null,say:'届きません',sub:'その PC の電源と網を確かめてください'};
  if(s.state==='old')return {k:'off',step:null,say:'ブラウザから更新できない版です',sub:'その PC で閉じて、開き直してください（何版かは分かりません）'};
  const why=a&&{held:'その PC の人が「今回は更新しない」を選びました',failed:'開き直せませんでした',late:'30分待っても、手が空きませんでした'}[a.state]
   ||(m&&m.want===rel&&m.have===s.version&&!young?'開き直しても、版が変わりませんでした':'');
  return {k:'behind',step:0,say:why||'古い版です',warn:!!why,act:rel?'ask':''};
 }
 const rows=()=>((st.list&&st.list.servers)||[]).map(s=>({s,r:rowOf(s)}));
 const behind=()=>rows().filter(x=>x.r.act==='ask');

 // ---- 描く: 1台＝1本の道。段の名前は表の頭に1回、いま何を待っているかは丸の下に書く
 const STEPS=()=>['いまの版','手が空くのを待つ','開き直す',`配る版 ${st.release}`];
 const sayHtml=r=>`<span class="svu-say${r.warn||r.k==='bad'?' is-warn':''}"><b>${esc(r.say)}</b>${r.sub?`<small>${esc(r.sub)}</small>`:''}</span>`;
 function roadHtml({s,r}){
  if(r.step===null)return `<div class="svu-road is-off">${sayHtml(r)}</div>`;
  return `<div class="svu-road is-${r.k}" style="--at:${r.step}">${STEPS().map((_,i)=>`<i class="${r.step===3||i<r.step?'is-past':i===r.step?'is-now':''}"></i>`).join('')
   }<b class="svu-ver au-ver">${esc(s.version||'')}${r.step===0?'<small>古い版</small>':''}</b>${r.k==='done'||(r.step===0&&!r.warn)?'':sayHtml(r)}</div>`;
 }
 /* 塗りの主ボタンは1つ: まとめて更新できるときは頭のボタンだけを塗る。 */
 function actHtml({s,r},many){
  if(!st.list.can||!r.act||st.busy.has(s.id))return '';
  return r.act==='cancel'?`<button type="button" class="au-btn au-ghost" data-svu-cancel="${esc(s.id)}">やめる</button>`
   :`<button type="button" class="au-btn${many?'':' is-go'}" data-svu-ask="${esc(s.id)}">${r.warn?'もう一度頼む':'更新する'}</button>`;
 }
 function rowHtml(x,many){
  const s=x.s;
  return `<tr><td><b>${esc(s.equipment||'設備なし')}</b>${s.here?`<span class="au-chip is-me">${WL.base.inBrowser()?'このサーバー':'この PC'}</span>`:''}<small>${esc(s.pc)}</small></td>
   <td colspan="4">${roadHtml(x)}</td><td class="au-act">${actHtml(x,many)}</td></tr>`;
 }
 const NOTE='ブラウザの人が使っている PC です。「更新する」を押すと、その PC の WaveLog を開き直して、配る版にします。その PC で測定しているあいだは待ち、手が空いたら30秒数えてから開き直します。';
 function html(){
  if(!st.list)return st.err?`<div class="au-bad">サーバーの様子を読めません: ${esc(st.err)}</div>`:'';
  const all=rows(),late=behind(),many=st.list.can&&late.length>1;
  if(!all.length)return '';
  return `<div class="au-rows"><div class="au-row"><b>③ サーバーを更新</b><span>動いているサーバーを開き直して、配る版にする${WL.mm.tipHtml(NOTE)}${
   many?`<button type="button" class="au-btn is-go svu-all" data-svu-all>古い ${late.length}台を更新する</button>`:''}</span></div></div>
   <div class="au-wrap"><table class="au-table svu-table"><colgroup><col class="svu-c-pc"><col><col><col><col><col class="svu-c-act"></colgroup>
   <thead><tr><th>設備・サーバー役の PC</th>${STEPS().map(t=>`<th>${esc(t)}</th>`).join('')}<th></th></tr></thead><tbody>${all.map(x=>rowHtml(x,many)).join('')}</tbody></table></div>`;
 }
 const host=()=>document.getElementById('serverUpdates');
 function paint(){
  const h=host();if(!h)return;
  h.innerHTML=html();h.hidden=!h.innerHTML;
  const each=document.querySelector('[data-au-each]');if(each){each.textContent=h.hidden?'③ 各 PC':'各 PC';const n=document.querySelector('[data-au-incl]');if(n)n.hidden=h.hidden}
 }

 // ---- 読む・頼む
 async function read(){
  clearTimeout(st.timer);
  if(!host())return;
  try{st.list=await api('/api/servers/update',{quiet:true});st.err=''}
  catch(e){st.err=e.message||String(e)}   // いま見ているサーバーが開き直している最中は、前の答えのまま
  settle();paint();
  const moving=rows().some(x=>x.r.k==='wait');
  st.timer=setTimeout(read,moving||st.err?FAST:SLOW);
 }
 /* 済んだ頼みを知らせて、控えを片付ける。 */
 function settle(){
  const a=mem.all();
  rows().forEach(({s,r})=>{const m=a[s.id];if(!m||r.k!=='done')return;
   if(!m.told){m.told=1;mem.put(s.id,m);showToast(`${s.pc} を更新しました`,`${m.have} → ${s.version}`,6000)}});
 }
 async function ask(ids){
  ids.forEach(id=>st.busy.add(id));paint();
  const bad=[];
  await Promise.all(ids.map(async id=>{
   const s=st.list.servers.find(x=>x.id===id);
   try{await send({id});mem.put(id,{have:s.version,want:st.release,at:Date.now()})}
   catch(e){bad.push(`${s.pc}: ${e.message||e}`)}
   finally{st.busy.delete(id)}
  }));
  if(bad.length)await alertModal({title:'更新を頼めませんでした',message:bad.join('\n')});
  await read();
 }
 async function cancel(id){
  try{await send({id,cancel:true});mem.put(id,null)}
  catch(e){await alertModal({title:'やめられませんでした',message:e.message||String(e)})}
  await read();
 }
 /* 器への配線は1回（委譲）。中身は描き直しても器は同じ。 */
 function onClick(ev){
  const a=ev.target.closest('[data-svu-ask]'),c=ev.target.closest('[data-svu-cancel]'),all=ev.target.closest('[data-svu-all]');
  if(!a&&!c&&!all)return;
  ev.preventDefault();
  if(c)cancel(c.dataset.svuCancel);else ask(a?[a.dataset.svuAsk]:behind().map(x=>x.s.id));
 }
 const boxHtml=()=>'<section id="serverUpdates" class="svu au-col" aria-live="polite"></section>';
 /* 配る版が決まった・替わった（master-update.js が状態を読んだとき）。 */
 function release(v){st.release=v||'';paint();if(!st.list)read()}
 function wire(form){form.addEventListener('click',onClick);st.list=null;paint()}

 // ---- ブラウザの「アプリの更新」（この PC の置き場を決める共通設定は、ブラウザには出さない）
 function load(){
  const form=WL.mm.mountSetPage({key:'appUpdate',secs:[{key:'all',name:'',body:WL.appUpdate.bodyHtml()}]});
  if(!form)return;
  WL.appUpdate.wire(form);WL.appUpdate.refresh();
 }
 WL.serverList={boxHtml,release,wire,read,rowOf,st};
 WL.mm.registerSpecial('app-update',{load});
})();
