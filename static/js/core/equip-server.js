/* equip-server.js: ブラウザの人が、設備ごとのサーバーを行き来する（§9.839、利用者の指示「設備ごとに1台起動してブラウザから設定した設備のサーバーにアクセスする」）。
   どの設備をどの PC が受け持つかを決めるのはサーバー（`equip_servers.rs`）で、ここは見せて移るだけ。サーバー役の PC の窓では何もしない。
     直せる     … この画面のサーバーがその設備を受け持つ・まだどの PC も受け持っていない
     見るだけ   … 受け持つ PC が止まっている・そこへ渡せない・いまのサーバーに届かない。動き出したら自動でそちらへ移る
   札の席は2つ（作業スケジュールの操作列・ヘッダーの「使用設備」）で、面は同じ1つ。切れたときも面は勝手に開かない（予定の表を覆わない）。 */
(function(){
 'use strict';
 const ARRIVE_KEY='WaveLogArrive',RETRY_MS=60000;
 let data=null,lost=false,pop=null,owner=null,tried=0,last='',wait=null;
 const inUse=()=>WL.base.inBrowser();
 const current=()=>WL.equipment.get();
 const same=(a,b)=>WL.base.normalizeCourseText(a)===WL.base.normalizeCourseText(b);
 const serverOf=name=>((data&&data.servers)||[]).find(s=>same(s.equipment,name))||null;
 /* その設備を、この画面でどう扱えるか。`away`は「動いているのに、まだそちらへ移れていない」。 */
 function stateOf(name=current()){
  if(!inUse())return 'ok';
  if(lost)return 'lost';
  const m=serverOf(name);
  return !m||m.here?'ok':m.running?'away':'stopped';
 }
 const watching=name=>stateOf(name)!=='ok';
 const go=url=>{location.href=url};
 /* いまのサーバーに頼めないときの行き先: 動いているほかのサーバーで、その設備を開く（札は渡せないので、許可はそのサーバーで前にもらったぶんだけ）。 */
 const seeUrl=(m,name)=>`${String(m.url).replace(/\/+$/,'')}/?see=${encodeURIComponent(name)}`;
 const another=()=>((data&&data.servers)||[]).find(s=>s.running&&!s.here&&s.url)||null;

 async function read(){
  const r=await api('/api/servers',{quiet:true});
  data=r;settle();
 }
 /* 答えが変わったら、札を塗り直して画面へ知らせる。受け持つ PC が動き出していたら移る。 */
 function settle(){
  paint();
  const now=`${current()} ${stateOf()}`;
  if(stateOf()!=='away')tried=0; // 動き出した最初の1回は、前にいつ試したかに関わらず移る
  if(now!==last){const first=!last;last=now;if(!first)document.dispatchEvent(new CustomEvent('wl:equip-server'))}
  if(pop&&!pop.contains(document.activeElement))fill(pop);
  follow();
 }
 /* 動いているサーバーへ自動で移る。人が何かしている最中（面・書きかけ・入力中）と、作業スケジュールを見ていないあいだは移さない
    （着く先は作業スケジュールなので、ほかの画面を見ている人を連れて行かない。開いたときに、その場で移る・§9.849）。 */
 function follow(){
  if(stateOf()!=='away'||!document.body.classList.contains('sc-mode')||!WL.closeGuard.idle()||Date.now()-tried<=RETRY_MS)return;
  move(current()).catch(WL.quiet('自動で移れない（1分後にもう一度）'));
 }
 /* 起動のときの1回目の答えを待つ口（読めなければ、分からないまま始める）。 */
 const ready=()=>{if(!inUse())return Promise.resolve();return wait=wait||read().catch(WL.quiet('設備ごとのサーバーを読めない（次の合図でまた読む）'))};
 const tick=()=>{if(inUse())read().catch(WL.quiet('設備ごとのサーバーを読めない（次の合図でまた読む）'))};

 /* 着いた先で続きを開くための控え（どの段か）は、表示の設定と一緒に運ぶ。 */
 function carry(name){
  const s=WL.terminalStore.settings(),mode=WL.scheduleView?.mode?.()||'';
  s[WL.equipment.KEY]=name;s[ARRIVE_KEY]=JSON.stringify({mode:mode&&mode!=='board'?mode:'single'});
  return s;
 }
 /* その設備のサーバーへ移る。ここで見るしかなければ false。 */
 async function move(name){
  tried=Date.now();
  const r=await api('/api/servers/go',{quiet:true,method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({equipment:name,settings:carry(name)})});
  if(r.here)return false;
  go(r.url);
  return true;
 }
 async function choose(name){
  if(!name)return;
  if(pop)WL.popMenu.close();
  if(lost){
   const m=serverOf(name),to=m&&m.running&&!m.here?m:another();
   if(to)go(seeUrl(to,name));else showToast('いまは移れません','動いているほかのサーバーがありません。つながりしだい、自動で戻ります。',5000);
   return;
  }
  try{if(await move(name))return}
  catch(e){showToast('設備を替えられませんでした',e.message||String(e),6000);return}
  /* ここで開く: 受け持つ PC が無い（直せる）か、止まっている・届かない（見るだけ）。 */
  WL.equipment.set(name);last='';
  await read().catch(WL.quiet('設備ごとのサーバーを読み直せない（次の合図でまた読む）'));
  document.dispatchEvent(new CustomEvent('wl:equip-server',{detail:{chosen:true}}));
 }
 /* サーバーに届かなくなった・戻った（base.js の在席の合図が言う）。札で言えたら true（上の帯は出さない）。 */
 function setLost(on){
  if(!inUse())return false;
  if(on!==lost){lost=on;if(on)settle();else tick()}
  return on&&seats().some(c=>c.offsetWidth>0);
 }

 // ---- 札
 const seats=()=>['scServerChip','headerEquipChip'].map(id=>document.getElementById(id)).filter(Boolean);
 const WORD={stopped:'見るだけ',away:'見るだけ',lost:'届きません'};
 function paint(){
  if(!inUse())return;
  const s=stateOf(),name=current(),m=serverOf(name);
  seats().forEach(c=>{
   c.onclick=()=>open(c);
   c.classList.toggle('is-watch',s!=='ok');
   c.querySelector('.hd-chip-key').textContent='設備';c.querySelector('.hd-chip-val').textContent=name||'選んでください';
   const w=c.querySelector('.eqs-word');w.textContent=WORD[s]||'';w.hidden=s==='ok';
   c.title=s==='ok'?(m?`${m.pc} のサーバーで開いています（押すと設備を選べます）`:'押すと設備を選べます'):`${why(s,m)[0]}（押すとくわしく）`;
  });
  const k=document.getElementById('scServerKeep'),o=s==='lost'&&another();
  if(k){k.hidden=!o;k.onclick=keep;if(o){k.innerHTML=`<b>${esc(o.pc)}</b> で見るだけ続ける`;k.title=`${o.pc} のサーバーで、${name} を見るだけ続けます。${m?m.pc:''} につながったら、自動で戻ります`}}
 }
 /* 見るだけの訳（題）と、直せるようにする手（文）。 */
 function why(s,m){
  const pc=m?m.pc:'サーバー役の PC';
  return s==='lost'?[`${pc} に届きません`,'つながりしだい、自動で戻ります。']
   :s==='away'?[`${pc} へ移れません`,`${pc} は動いていますが、このサーバーから届きません。届きしだい、自動で移ります。`]
   :[`${pc} が止まっています`,`${pc} で WaveLog を開くと、直せるようになります。この画面は自動で切り替わります。`];
 }

 // ---- 面
 const lineHtml=k=>`<span class="eqs-line is-${k}" aria-hidden="true">${k==='stop'?'<i>×</i>':''}</span>`;
 const tagHtml=(k,t)=>`<span class="eqs-tag is-${k}"><i aria-hidden="true"></i>${esc(t)}</span>`;
 function rows(){
  const all=(WL.records.equipmentMasterState.items||[]).filter(x=>WL.records.equipmentUsableFor(x,'schedule')).map(x=>x.name);
  ((data&&data.servers)||[]).forEach(s=>{if(!all.some(n=>same(n,s.equipment)))all.push(s.equipment)});
  const now=current();if(now&&!all.some(n=>same(n,now)))all.unshift(now);
  return all;
 }
 function rowHtml(name){
  const m=serverOf(name),now=same(name,current()),bad=now?watching():!!m&&!m.here&&!m.running;
  /* 訳は面の頭が言うので、いまの行には繰り返さない。 */
  const can=!bad?tagHtml('ok','直せます'):tagHtml('stop',now?'見るだけ':'見るだけ（停止中）');
  return `<button type="button" class="eqs-row${now?' is-on':''}" data-eqs="${esc(name)}" aria-current="${now}"><span aria-hidden="true">${now?'✓':''}</span><b>${esc(name)}</b>${lineHtml(!m?'none':bad?'stop':'ok')}<small>${m?esc(m.pc):'サーバー未定'}</small>${can}</button>`;
 }
 function fill(el){
  const s=stateOf(),name=current(),[t,d]=why(s,serverOf(name)),o=s==='lost'&&!keepShown()&&another();   // 帯に同じボタンが出ているあいだは、面には出さない
  const top=el.querySelector('.eqs-list')?.scrollTop||0;
  el.innerHTML=(s==='ok'?'':`<div class="eqs-why"><h4>${esc(t)}</h4><p>${esc(d)}</p>${o?`<button type="button" class="mm-btn-ghost" data-eqs-keep>${esc(o.pc)} で見るだけ続ける</button>`:''}</div>`)
   +`<div class="eqs-head" aria-hidden="true"><span></span><span>設備</span><span></span><span>サーバー役</span><span>できること</span></div><div class="eqs-list">${rows().map(rowHtml).join('')}</div>`
   +'<p class="eqs-foot">選ぶと、サーバー役の PC の画面で開きます（未定なら、この画面）。</p>';
  el.querySelector('.eqs-list').scrollTop=top;
  el.querySelectorAll('[data-eqs]').forEach(b=>{b.onclick=()=>{if(same(b.dataset.eqs,current()))WL.popMenu.close();else choose(b.dataset.eqs)}});
  const k=el.querySelector('[data-eqs-keep]');if(k)k.onclick=keep;
 }
 const keepShown=()=>!!document.getElementById('scServerKeep')?.offsetWidth;
 const keep=()=>{const o=another();if(o)go(seeUrl(o,current()))};
 async function open(c){
  const again=pop&&owner===c;
  if(pop)WL.popMenu.close();
  if(again)return;
  await WL.records.loadEquipmentMaster().catch(WL.quiet('設備マスタを読めない（サーバーの決まっている設備だけ出す）'));
  const el=document.createElement('div');
  el.className='wl-menu eqs-pop';el.setAttribute('role','dialog');el.setAttribute('aria-label','設備を選ぶ');
  fill(el);document.body.append(el);pop=el;owner=c;c.setAttribute('aria-expanded','true');
  WL.popMenu.open(el,{anchor:c,owner:c,align:c.id==='scServerChip'?'start':undefined,
   onClose:()=>{el.remove();if(pop===el)pop=null;c.setAttribute('aria-expanded','false')}});
  tick();
 }

 // ---- 着いたとき
 /* `?see=設備名`（ほかのサーバーに届かないので見に来た）か、`/arrive`が当てた控えがあれば、作業スケジュールの続きを開く。 */
 function arrival(){
  let a=null;
  try{a=JSON.parse(localStorage.getItem(ARRIVE_KEY)||'null');localStorage.removeItem(ARRIVE_KEY)}
  catch(e){WL.quiet.note('続きの控えを読めない（いつもの画面で始める）',e)}
  const see=new URLSearchParams(location.search).get('see');
  if(see){a={mode:'single',see};history.replaceState(null,'','/')}
  return a;
 }
 const arrived=inUse()?arrival():null;
 async function begin(){
  const chip=document.querySelector('.hd-chip-equip');
  if(chip){chip.removeAttribute('data-open-equipment-settings');chip.id='headerEquipChip';chip.setAttribute('aria-haspopup','dialog');
   chip.insertAdjacentHTML('beforeend','<span class="eqs-word" hidden></span><i class="hd-caret" aria-hidden="true">▾</i>')}
  await WL.records.loadEquipmentMaster().catch(WL.quiet('設備マスタを読めない（次に面を開いたときにまた読む）'));
  /* 番地に書いてある名前は、設備マスタに在るものだけ使う。 */
  const known=arrived&&arrived.see&&WL.records.equipmentMasterState.items.find(x=>same(x.name,arrived.see));
  if(known)WL.equipment.set(known.name);
  await ready();
  /* 初めて開いたブラウザは、このサーバーが受け持つ設備から見せる。 */
  if(!current()&&data&&data.mine.equipment){WL.equipment.set(data.mine.equipment);settle()}
  if(arrived){await refreshAccessMode();await WL.scheduleView.open({mode:arrived.mode})}
 }
 /* 設備マスタを読む部品（records-store.js）は後から読まれるので、全部そろってから始める。 */
 if(inUse())WL.boot.loaded.then(begin).catch(e=>console.warn('設備のサーバーの用意に失敗しました',e));
 WL.equipServer={ready,tick,stateOf,watching,choose,setLost,paint:()=>{paint();follow()},open,keep,lineHtml,tagHtml,arriving:()=>!!arrived,list:()=>data};
})();
