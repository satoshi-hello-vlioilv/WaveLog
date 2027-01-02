/* record-kept.js: 測定記録の控え（§9.867・§9.868）——別の PC の記録と入れ替わったとき、前の記録は控えに残っている。
   いまの記録と控えの**どこが違うか**を1か所で数え（`compare()`）、見て戻す窓を出す。
   どちらを残すかは人が決める——画面は、どちらにだけ値が在るか・どこの値が違うかを言う。 */
(function(){
"use strict";
/* 未選択の札は値ではない（`-`・指定なし）。 */
const valueOf=v=>{const t=String(v??'').trim();return WL.optionBlank(t)||t==='指定なし'?'':t};
const same=(a,b)=>a===b||(a!==''&&b!==''&&Number.isFinite(Number(a))&&Number(a)===Number(b));
/* 1か所の答え: `same`（同じ）／`diff`（値が違う）／`kept`（控えにだけ在る）／`now`（いまにだけ在る）／空（どちらにも無い）。 */
 function stateOf(now,kept){
 if(!now&&!kept)return '';
 if(!kept)return 'now';
 if(!now)return 'kept';
 return same(now,kept)?'same':'diff';
}
/* 日時は「月/日 時:分」（同じロットを測り合うのは数時間の中）。 */
const stamp=v=>WL.records.recordLocalStamp(v).slice(5,16).replace('-','/');
/* 丈位置の呼び名（測定画面の`#lengthPos`と同じ並び: 1(頭)…N(頭)・N(尾)）。 */
const posName=(i,n)=>i<n?`${i+1}(頭)`:`${n}(尾)`;
const PIECE_WORDS={productLength:'長さ',wallThickness:'肉厚',edgeShape:'エッジ形状',appearance:'外観',offsetOs:'巻ズレ OS',offsetDs:'巻ズレ DS',
 occurrencePosition:'発生位置',regularity:'規則性',direction:'方向',pitch:'ピッチ',alignmentValue:'値',note:'備考'};
/* 記録に付く、条・丈ごとでない値の呼び名と道は、帳票の候補（`field_catalog()`）が正。測った値の統計や仕掛の写しは比べない。 */
const FIELD_ROOT=/^(settings|mother|workTime)\./;
const at=(m,path)=>path.startsWith('settings.opData.')?m.settings?.opData?.[path.slice(16)]
 :path.split('.').reduce((v,k)=>v?.[k],m);

/* いまの記録 `now` と控え `kept` を比べる。`fields`＝[{label,path,unit}]。
   戻り値: `grids`（測定値・丈位置×条の升目）、`rows`（同じでない所を1行ずつ）、`count`（4つの答えの数）。 */
 function compare(now,kept,fields){
 const count={same:0,diff:0,kept:0,now:0},rows=[];
 const add=(item,where,a,b)=>{const st=stateOf(a,b);if(!st)return st;count[st]++;if(st!=='same')rows.push({item,where,now:a,kept:b,state:st});return st};
 const n=Math.max(1,Number(now.settings?.verticalCount)||1,Number(kept.settings?.verticalCount)||1);
 const strips=Math.max(1,Number(now.settings?.horizontalCount)||1,Number(kept.settings?.horizontalCount)||1);
 const grids=[];
 for(const key of ['thickness','width','lateral','burr','telescope','offset','flatness','comments']){
  const A=now.measurements?.[key]||[],B=kept.measurements?.[key]||[],lines=[];
  const name=key==='comments'?'条のコメント':key==='thickness'?'板厚':key==='width'?'板幅':WL.measureItem.typeOfKey(key);
  const heads=WL.measureItem.slotLabels(key,strips);
  for(let i=0;i<Math.max(A.length,B.length);i++){
   const cells=[];
   for(let j=0;j<Math.max((A[i]||[]).length,(B[i]||[]).length);j++){
    const a=valueOf(A[i]?.[j]),b=valueOf(B[i]?.[j]);
    cells.push({now:a,kept:b,state:add(name,`${posName(i,n)}・${key==='thickness'?(heads[j]||j+1):`${j+1}条`}`,a,b)});
   }
   if(cells.some(c=>c.state))lines.push({pos:posName(i,n),cells:cells.slice(0,Math.max(heads.length,cells.reduce((n,c,j)=>c.state?j+1:n,0)))});
  }
  if(lines.length)grids.push({name,heads,lines});
 }
 for(let i=0;i<Math.max(now.product?.rows?.length||0,kept.product?.rows?.length||0);i++)
  for(const [k,word] of Object.entries(PIECE_WORDS))add(word,`${i+1}丈目`,valueOf(now.product?.rows?.[i]?.[k]),valueOf(kept.product?.rows?.[i]?.[k]));
 for(const f of fields.filter(f=>FIELD_ROOT.test(f.path))){
  const say=v=>f.path.startsWith('workTime.')&&v?stamp(v):valueOf(v);
  add(f.label,'',say(at(now,f.path)),say(at(kept,f.path)));
 }
 return {grids,rows,count};
}

/* ---------- 控えの一覧（見出しだけ） ---------- */
let items=[],partial=false,missed='';   // missed＝控えの一覧を読めなかった理由（前に読めた印は消さない・§9.918）
const of=id=>items.filter(x=>x.id===id);
/* まだ誰も見比べていない控え（一覧の印と帯の入口が知らせるのは、これだけ）。人が消した記録（`deletedAt`・§9.880）は、消した時に決めた物。 */
const unseen=x=>!x.settledAt&&!x.deletedAt;
const pendingIds=()=>[...new Set(items.filter(unseen).map(x=>x.id))];
const isPending=id=>of(id).some(unseen);
 async function load(){
 try{const r=await api('/api/measurement/backup/kept');items=r.items||[];partial=!!r.partial;missed=''}
 catch(e){missed=e.message||String(e)}
}
/* 読めないあいだ、一覧の頭で言う（印が無いのを「入れ替わっていない」、検索に出ないのを「控えは無い」と読ませない）。 */
const missedHtml=()=>missed?`<div class="record-mode-notice" role="status"><p class="rmn-body"><b>別の PC の記録と入れ替わっていないかを、確かめられませんでした。</b>${esc(missed)}。消した記録の控えも検索に出ません。この一覧を開き直すと確かめ直します。</p></div>`:'';
/* 入れ替えられない理由（見るのはどの端末でもできる）。 */
 function blockedWhy(){
 if(WL.base.inBrowser())return '入れ替えられるのは、サーバー役の PC の画面だけです。';
 return (window.accessMode?.mode||'edit')==='edit'?'':'いまのモードでは見るだけです。入れ替えるには編集モードにしてください。';
}

/* ---------- 見比べる窓 ---------- */
const STATE_WORD={kept:'控えにだけある',now:'いまの記録にだけある',diff:'値が違う',same:'同じ',empty:'空（まだ入っていない）'};
const EMPTY='<span class="kp-none">空</span>';
const clock=v=>stamp(v).slice(6);
const day=v=>WL.records.recordLocalStamp(v).slice(0,16).replace(/-/g,'/');
const who=(pc,by)=>`${pc||'端末不明'}${by?`・${by}`:''}`;
const near=n=>`<b>${n.toLocaleString()}か所</b>`;
let win=null,cur=null;   // cur＝{ids,id,live,now,keeps,at,fields}
const keepName=i=>cur.keeps.length>1?`控え ${i+1}`:'控え';
const keepSay=i=>keepName(i)+(cur.keeps.length>1?' ':'');   // 文の中（後ろに助詞が続く）

/* 結論の1文。どちらに多く入っているか・片方にしか無い値があるかだけを言う（どちらが正しいかは言わない）。 */
 function verdict(c,gone,kname){
 if(gone)return `いまの記録は削除されています。${kname}から戻せます。`;
 if(!c.kept&&!c.now)return c.diff?`入っている所は同じで、${near(c.diff)} の値が違います。`:'入っている値は、すべて同じです。';
 if(!c.now)return `${kname}のほうが ${near(c.kept)} 多く入っています。いまの記録にだけある値はありません。`;
 if(!c.kept)return `いまの記録のほうが ${near(c.now)} 多く入っています。${kname}にだけある値はありません。`;
 return `${kname}にだけ ${near(c.kept)}、いまの記録にだけ ${near(c.now)} の値があります。`;
}
/* 値の入り方の帯。色は升目と同じ4つで、入っていない所は白地に点線。 */
 function fillBar(c,own){
 const all=Math.max(1,c.same+c.diff+c.kept+c.now),part=(k,n)=>n?`<i class="kp-${k}" style="flex:${n}"></i>`:'';
 return `<span class="kp-bar">${part('same',c.same)}${part('diff',c.diff)}${part(own,c[own])}${part('empty',all-c.same-c.diff-c[own])}</span>`;
}
 function versionRow({name,pick='',note='',m=null,pc='',by='',c=null,own='kept',gone=false,erased=null}){
 if(gone)return `<div class="kp-ver"><b class="kp-name">${name}</b><span class="kp-gone">削除済み${erased?`（${esc(day(erased.deletedAt))} に ${esc(who(erased.deletedPc,erased.deletedBy))} が削除）`:''}</span></div>`;
 const w=m.workTime||{};
 return `<label class="kp-ver"><b class="kp-name">${pick}${name}</b><span><b>${esc(pc||'端末不明')}</b>${by?`（${esc(by)}）`:''}</span><span>${esc(stamp(m.updatedAt))}${note?`<small>${note}</small>`:''}</span>`
  +`<span><span class="rp-status-badge ${WL.base.statusClass(m.status)}">${esc(WL.base.statusLabel(m.status))}</span></span>`
  +`<span>${w.startAt?`${esc(clock(w.startAt))}〜${w.endAt?esc(clock(w.endAt)):'（続き）'}`:'—'}</span>`
  +`<span class="kp-fill"><b>${c.same+c.diff+c[own]}か所</b>${fillBar(c,own)}</span></label>`;
}
/* 測定値の升目。いまの記録と控えを上下に並べ、列（条）をそろえる。違いの無い丈位置は1行の字にする。
   いまの記録が削除されていれば（`sides`が控えだけ）、控えの中身だけを出す。 */
const STRIPS_PER_ROW=24,REST_ROWS=8;   // 1段に並べる条／1列に並べる項目（超えたら2列に分ける）
 function gridHtml(g,sides,kname){
 const differ=g.lines.filter(l=>l.cells.some(x=>x.state&&x.state!=='same')),calm=g.lines.filter(l=>!differ.includes(l));
 const line=(l,from)=>{
  const part=l.cells.slice(from,from+STRIPS_PER_ROW);
  return `<tbody>${sides.map((w,i)=>`<tr>${i?'':`<th rowspan="${sides.length}" scope="rowgroup">${esc(l.pos)}</th>`}${sides.length>1?`<th scope="row">${w==='now'?'いま':kname}</th>`:''}`
   +part.map(x=>x[w]?`<td class="kp-${x.state}">${esc(x[w])}</td>`:`<td class="${x.state?'kp-empty':''}"></td>`).join('')+'</tr>').join('')}</tbody>`;
 };
 const wide=Math.max(0,...differ.map(l=>l.cells.length));let body='';
 for(let from=0;from<wide;from+=STRIPS_PER_ROW){
  const heads=Array.from({length:Math.min(STRIPS_PER_ROW,wide-from)},(_,j)=>g.heads[from+j]??String(from+j+1));
  body+=`<table class="kp-grid"><thead><tr><th></th>${sides.length>1?'<th></th>':''}${heads.map(h=>`<th scope="col">${esc(h)}</th>`).join('')}</tr></thead>${differ.map(l=>line(l,from)).join('')}</table>`;
 }
 return `<section class="kp-item${wide>3?' is-wide':''}"><h3>${esc(g.name)}${calm.length?`<small>${esc(calm.map(l=>l.pos).join('・'))} は同じ</small>`:''}</h3>${body}</section>`;
}
 function restHtml(rows,sides,kname){
 const RANK={diff:0,now:1,kept:2},cell=(v,st)=>!v?EMPTY:sides.length>1?`<span class="kp-chip kp-${st}">${esc(v)}</span>`:esc(v);
 const list=rows.slice().sort((a,b)=>RANK[a.state]-RANK[b.state]);if(!list.length)return '';
 const table=part=>`<table class="kp-rest"><thead><tr><th>項目</th>${sides.map(w=>`<th>${w==='now'?'いまの記録':sides.length>1?kname:'値'}</th>`).join('')}</tr></thead><tbody>${
  part.map(r=>`<tr><td>${esc([r.where,r.item].filter(Boolean).join(' '))}</td>${sides.map(w=>`<td>${cell(r[w],r.state)}</td>`).join('')}</tr>`).join('')}</tbody></table>`;
 const half=list.length>REST_ROWS?Math.ceil(list.length/2):list.length;
 return `<section class="kp-item kp-others"><h3>測定値のほか${sides.length>1?'<small>違う所だけ</small>':''}</h3><div class="kp-cols">${table(list.slice(0,half))}${half<list.length?table(list.slice(half)):''}</div></section>`;
}
/* 少ないほうにだけ在る値を、中身まで言う。残さなかった側にだけ在る値は、いまの記録から無くなる——決める手がかりはここに在る。 */
 function onlyText(rows,c,kname){
 const side=c.now<=c.kept?'now':'kept';if(!c[side])return '';
 const by=new Map();for(const r of rows)if(r.state===side)by.set(r.item,[...(by.get(r.item)||[]),r[side]]);
 const said=[...by].map(([item,v])=>v.length>1?`${item} ${v.length}か所`:`${item}「${v[0]}」`);
 const what=said.slice(0,4).join('、')+(said.length>4?`、ほか ${said.length-4}項目`:'');
 return side==='now'?`入れ替えると、いまの記録から ${what} が外れます（控えに残ります）。`:`いまの記録のままだと、${what} は${kname}にだけ残ります。`;
}
const GRID_ITEMS=r=>new Set(r.grids.map(g=>g.name));
 function bodyHtml(){
 const gone=!cur.now,blank={measurements:{},product:{rows:[]},settings:{},mother:{},workTime:{}};
 const kname=keepName(cur.at);
 const res=cur.keeps.map(k=>compare(cur.now||blank,k.m,cur.fields)),r=res[cur.at],c=r.count;
 const names=GRID_ITEMS(r),many=cur.keeps.length>1;
 const measured=r.rows.filter(x=>names.has(x.item)&&x.state==='diff').length,other=c.diff-measured;
 const diffText=c.diff&&(c.kept||c.now)?`値が違うのは、${[measured?`測定値 ${measured}か所`:'',other?`そのほか ${other}か所`:''].filter(Boolean).join('・')}です。`:'';
 const differ=r.grids.filter(g=>g.lines.some(l=>l.cells.some(x=>x.state&&x.state!=='same')));
 const small=differ.filter(g=>g.heads.length<=3),wide=differ.filter(g=>g.heads.length>3),calm=r.grids.filter(g=>!differ.includes(g));
 const sides=gone?['kept']:['now','kept'];
 /* 凡例は、出ている色だけ。 */
 const keys=['kept','now','diff','same'].filter(s=>res.some(x=>x.count[s])).concat(!gone&&(c.kept||c.now)?['empty']:[]);
 return `<div class="kp-lead"><p class="kp-verdict">${verdict(c,gone,keepSay(cur.at))}${diffText}</p>`
  +(gone?'':`<p>${esc(onlyText(r.rows,c,keepSay(cur.at)))}</p>`)+'</div>'
  +`<div class="kp-vers${gone?' is-plain':''}"><div class="kp-ver kp-vhead"><span></span><span>保存した PC</span><span>保存した時刻</span><span>状態</span><span>作業の時間</span><span>入っている値</span></div>`
  +versionRow({name:'いまの記録',note:cur.keeps.every(x=>x.m.updatedAt<cur.now?.updatedAt)?'後から保存':'',m:cur.now,pc:cur.live?.updated_pc,by:cur.live?.updated_by,c,own:'now',gone,erased:cur.keeps.find(x=>x.deletedAt)})
  +cur.keeps.map((x,i)=>versionRow({name:keepName(i),pick:many?`<input type="radio" name="kpPick" value="${i}"${i===cur.at?' checked':''}>`:'',note:many&&x.deletedAt?'削除した記録':'',m:x.m,pc:x.pc,by:x.by,c:res[i].count,own:'kept'})).join('')+'</div>'
  +(gone?'':`<div class="kp-key">${keys.map(s=>`<span><i class="kp-${s}"></i>${STATE_WORD[s]}</span>`).join('')}</div>`)
  +`<div class="kp-items${gone?' is-plain':''}">${wide.concat(small).map(g=>gridHtml(g,sides,kname)).join('')}${restHtml(r.rows.filter(x=>!names.has(x.item)),sides,kname)}</div>`
  +(calm.length?`<p class="kp-calm">${esc(calm.map(g=>g.name).join('・'))}は、すべて同じです。</p>`:'')
  +(partial?'<p class="kp-calm">読めていない置き場があります。控えは、ほかにもあるかもしれません。</p>':'');
}
 function ensureWin(){
 if(win)return win;
 win=document.createElement('div');win.className='record-modal';win.id='recordKeptModal';win.hidden=true;
 win.innerHTML='<div class="settings-dialog kp-dialog" role="dialog" tabindex="-1" aria-modal="true" aria-labelledby="kpTitle"><header><div><small></small><h2 id="kpTitle"></h2></div><nav class="kp-nav"></nav><button type="button" aria-label="閉じる" title="閉じる（まだ決めない）">×</button></header>'
  +'<div class="kp-body"></div><footer class="kp-foot"><p></p><button type="button" class="kp-stay"></button><button type="button" class="kp-swap"></button></footer></div>';
 document.body.append(win);WL.modal.keepOpen(win);
 win.querySelector('header>button').onclick=close;
 win.querySelector('.kp-stay').onclick=()=>decide(false);
 win.querySelector('.kp-swap').onclick=()=>decide(true);
 win.querySelector('.kp-body').onchange=e=>{if(e.target.name==='kpPick'){cur.at=Number(e.target.value);paint()}};
 document.addEventListener('keydown',e=>{if(WL.modal.escCloses(e)&&!win.hidden){e.preventDefault();close()}},true);
 return win;
}
 function close(){win.hidden=true;cur=null}
 function navHtml(){
 const i=cur.ids.indexOf(cur.id);if(cur.ids.length<2)return '';
 const lot=id=>esc(of(id)[0]?.lotNo||id),btn=(id,l,r,word)=>`<button type="button" data-kp-to="${esc(id||'')}"${id?'':' disabled'}>${l}${id?lot(id):word}${r}</button>`;
 return `${btn(cur.ids[i-1],'‹ ','','前')}<span>入れ替わり ${cur.ids.length}ロット中 ${i+1}</span>${btn(cur.ids[i+1],'',' ›','次')}`;
}
 function paint(){
 const w=ensureWin(),lot=cur.keeps[0].lotNo||cur.id,gone=!cur.now,why=blockedWhy(),kname=keepSay(cur.at);
 w.querySelector('header small').textContent='測定データ一覧';
 w.querySelector('#kpTitle').textContent=`${lot}：${gone?'控えだけが残っています':'別の PC の記録と入れ替わっています'}`;
 const nav=w.querySelector('.kp-nav');nav.innerHTML=navHtml();
 nav.querySelectorAll('button').forEach(b=>b.onclick=()=>open(b.dataset.kpTo,cur.ids));
 const body=w.querySelector('.kp-body'),top=body.scrollTop;body.innerHTML=bodyHtml();body.scrollTop=top;
 const c=compare(cur.now||{measurements:{},settings:{}},cur.keeps[cur.at].m,cur.fields).count;
 const stay=w.querySelector('.kp-stay'),swap=w.querySelector('.kp-swap');
 /* 2つのボタンが何をするかを、押す前に両方言う（×は、どちらにも決めない）。 */
 w.querySelector('.kp-foot p').innerHTML=esc(why)||(gone
  ?`<b>戻す</b><span>${kname}がいまの記録になり、一覧に出ます。</span>${isPending(cur.id)?'<b>削除したまま</b><span>「入れ替わり」の知らせが消えます。控えは残り、一覧でロット番号を検索すると開けます。</span>':'<b>×</b><span>削除したまま閉じます。控えは残ります。</span>'}`
  :`<b>入れ替える</b><span>${kname}がいまの記録になり、いまの記録は控えに残ります（また入れ替えられます）。</span><b>いまの記録のまま</b><span>「入れ替わり」の印が消えます。控えは残り、行を選んで「控えと比べる」からいつでも見られます。</span>`);
 stay.textContent=gone?'削除したままにする':'いまの記録のままにする';swap.textContent=gone?`${kname}を戻す`:`${kname}と入れ替える`;
 swap.hidden=!!why;stay.hidden=!!why||gone&&!isPending(cur.id);   // 決めることが残っていなければ、そのままにする道は×だけ
 /* 塗って勧めるのは、片方がもう片方を全部含むときだけ。どちらにも、そちらにしか無い値があれば、人が決める。 */
 stay.classList.toggle('is-main',!gone&&!c.kept&&c.now>0);swap.classList.toggle('is-main',gone||(!c.now&&c.kept>0));
}
const fieldsFor=async eq=>((await api('/api/report-block-master?equipment='+encodeURIComponent(eq))).catalog||[]).flatMap(g=>g.items);
const turn=WL.base.turns();
 async function open(id,ids){
 const still=turn();
 try{
  const [live,r]=await Promise.all([WL.records.sharedRecord(id),api('/api/measurement/backup/kept?id='+encodeURIComponent(id))]);
  const read=x=>WL.measureView.ensureMeasureShape(JSON.parse(x.payload));
  const list=(r.items||[]).filter(x=>x.codec==='json-full-v32');
  if(!list.length)throw Error('この記録の控えは、もうありません。一覧を開き直してください。');
  const keeps=list.map(x=>({...x,m:read(x)}));
  const fields=await fieldsFor(live?.equipment||keeps[0].equipment||'');
  if(!still())return;
  const all=ids||pendingIds();
  cur={ids:all.includes(id)?all:[id],id,live,now:live?read(live):null,keeps,at:Math.max(0,keeps.findIndex(unseen)),fields};   // 知らせた控えが在れば、それを先に見せる
  paint();win.hidden=false;win.querySelector('.kp-body').scrollTop=0;
  win.querySelector('.kp-dialog').focus();
 }catch(e){alertModal({title:'控えと比べられません',message:e.message||String(e)})}
}
/* 決める: 入れ替える（控えがいまの記録になる）か、このままにする（印だけ消す・控えは残る）。 */
 async function decide(swap){
 const at=cur,k=at.keeps[at.at],buttons=win.querySelectorAll('.kp-foot button'),lot=k.lotNo||at.id;
 buttons.forEach(b=>b.disabled=true);
 try{
  if(swap)await WL.records.restoreKept(k);
  /* 見比べた控えだけに印を付ける。窓を開いた後に増えた控えは、まだ誰も見ていないので知らせ続ける。 */
  const seen=at.keeps.filter(x=>!(swap&&x===k)&&unseen(x)).map(x=>({pc:x.pc,at:x.at}));
  if(seen.length)await api('/api/measurement/backup/kept/settle',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({id:at.id,seen,user_id:currentUserId()})});
  const said=swap?`${who(k.pc,k.by)} の記録が、いまの記録になりました。${at.now?'前の記録は控えに残っています。':''}`:'控えは残っています。後からでも比べて入れ替えられます。';
  showToast(swap?`ロット ${lot} を入れ替えました`:`ロット ${lot} は${at.now?'いまの記録のまま':'削除したまま'}にしました`,said,6000);
  close();await WL.records.refreshRecordList();
 }catch(e){alertModal({title:swap?'入れ替えられませんでした':'印を付けられませんでした',message:e.message||String(e)})}
 finally{buttons.forEach(b=>b.disabled=false)}
}

/* ---------- 一覧の側（印・帯のボタン・上の入口） ---------- */
const chipHtml=id=>isPending(id)?'<span class="record-remote-badge is-newer" title="別の PC の記録と入れ替わっています。下の「控えと比べる」で、どちらを残すかを決められます。">入れ替わり</span>':'';
 function paintEntry(){
 const n=pendingIds().length;let b=document.getElementById('recordKeptBtn');
 if(!b){
  if(!n)return;
  b=document.createElement('button');b.type='button';b.id='recordKeptBtn';b.className='record-scope-btn rec-kept-entry';
  document.getElementById('recordSearchResult').after(b);
  b.onclick=()=>{const ids=pendingIds();if(ids.length)open(ids[0],ids)};
 }
 const away=n-WL.records.recordListState.items.filter(x=>isPending(x.id)).length;   // 削除された物など、一覧の行からは気づけない
 b.hidden=!n;b.innerHTML=`入れ替わりを比べる <b>${n}ロット</b>`;
 b.title=`別の PC の記録と入れ替わった記録を順に比べて、どちらを残すかを決めます${away>0?`（うち ${away}ロットは、いまの記録が削除されるなどして、この一覧に出ていません）`:''}`;
}
/* 検索した字に当たる、一覧に行の無いロットの控え（いまの記録を削除したまま、と決めた物など・§9.869）。
   決めたあとは上の入口に数えないので、ロット番号で探した人にここで言う。
   消しただけの記録（§9.880）は数が多いので、番号がちょうど当たったときか、一覧に1行も無いとき（`rows`）だけ。 */
 function unlistedHtml(query,rows){
 const fold=v=>String(v||'').normalize('NFKC').toLowerCase(),q=fold(query),st=WL.records.recordListState,seen=new Set(st.items.map(x=>x.id));
 const numbers=x=>[x.lotNo,x.inspectionNo,x.castingNo].map(fold);
 const hits=q?items.filter(x=>numbers(x).some(v=>v.includes(q))&&(!rows||!x.deletedAt||numbers(x).includes(q)))
  .sort((a,b)=>String(b.at||'').localeCompare(String(a.at||''))).filter(x=>!seen.has(x.id)&&seen.add(x.id)):[];
 if(!hits.length)return '';
 /* 共有を読み切れていないあいだは「削除」と言い切らない（読めていない設備に、いまの記録が在るかもしれない）。 */
 const gone=st.shared!=null&&!st.unread.length;
 const when=x=>{const d=of(x.id).find(y=>y.deletedAt);return gone&&d?`${who(d.deletedPc,d.deletedBy)}・${day(d.deletedAt)} に削除`:`${who(x.pc,x.by)}・${day(x.at)} に保存`};
 return `<div class="kp-unlisted" role="status">${hits.slice(0,3).map(x=>`<div><p><b>${esc(x.lotNo||x.id)} の記録は${gone?'削除されています':'、この一覧にありません'}。控えが残っています。</b>
   <span>${esc(when(x))}</span></p><button type="button" data-kp-open="${esc(x.id)}" aria-label="${esc(x.lotNo||x.id)} の控えを見る">控えを見る</button></div>`).join('')}${hits.length>3?`<small>控えが残っているロットは、ほかに ${hits.length-3}ロットあります。番号を続けて入れると絞れます。</small>`:''}</div>`;
}
 function bindUnlisted(list){list?.querySelectorAll('[data-kp-open]').forEach(b=>b.onclick=()=>open(b.dataset.kpOpen))}
WL.recordKept={compare,missedHtml,unlistedHtml,bindUnlisted,load,open,of,isPending,pendingIds,chipHtml,paintEntry};
})();
