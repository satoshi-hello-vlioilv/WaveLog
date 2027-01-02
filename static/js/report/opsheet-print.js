/* opsheet-print.js: 操業データ表（§9.241 ②、利用者の指示）
   ============================================================
   「帳票と同じような仕組みで、もう1枚別の帳票である、各設備別で操業データ表を
    作成したいです。日ごとまたは日＋直毎に1枚の紙に入力した操業データが配置
    されて基本情報も入っていてロットが特定できるもの、1行で収まるものは通常の
    1行構成でリスト作成ですが、データ数が多い場合は1行では紙に収まらないので、
    2行1データ構成でもできるように準備してください。レイアウトはA4横＆直単位
    （日＋直）をデフォルトとして、データがリスト形式でまとめられた操業データが
    一覧できるものを作成してください。データ数が多いので、高密度で配置する
    必要があります。中身のデータやレイアウトは後から調整できるようにして
    ください。」

   **測定帳票（`report-dashboard.js`）とは紙の性格が違う。** あちらは1ロット
   1枚の「塊の配置」で、こちらは**多数のロットを1枚へ詰める一覧**なので、
   作業予定表の紙（`schedule-print.js`）と同じ骨格に乗せる:
    ・**枚数は実測で切る**（`splitToSheets`）。定数で決め打ちにすると最後の
      数件がこぼれ、脚の「1 / 4」が嘘になる（§9.115）。
    ・**用紙サイズ・向きは`data-paper`＋刷る直前の`@page`**（§9.235 ②）。
    ・**列幅は画面の設定をmmへ配る**。収まるならそのまま、溢れたときだけ
      比例で縮める（§9.236 ③「引き伸ばさない」）。
    ・**プレビューを先に出す**（§9.186）。組み立ては1本だけを通し、
      プレビュー専用の組み立てを作らない（見たものと刷るものが違ったら
      意味が無い）。

   **どの列を出すかは列レイアウトマスタ`opsheet:<設備>`**（§9.165・§9.174）。
   新しいマスタを作らない——並び・幅・表示名・書式・読み替え・計算式が
   そのまま効く。**2段組のときの段・位置・幅**は同じマスタの`places`（配置の盤・
   `WL.recordLayout`・§9.553）。以前の`段:2`の印（書式のパターン・§9.205）は、
   位置を置いていないときの手がかりとしてだけ読む。
   ============================================================ */
(function(){
 'use strict';
 window.WL=window.WL||{};
 const $id=id=>document.getElementById(id);
 const AREA_ID='opSheetPrintArea';
 const PRINT_CLASS='os-print';
 const PAGE_STYLE_ID='osPrintPageSizeStyle';
 const PREF_KEY='OpSheetPrintPrefV1';
 const TARGET_PREFIX='opsheet:';

 /* 用紙は作業予定表と**同じ形**（§9.252、利用者の指示「実績データ表も同じ形に
    揃えてください」）——大きさ（A4/B4/A3）と向き（縦/横）を**別々に決める**。
    掛け合わせて並べると用紙を1つ足すたびに札が2枚増える（B4を足すと8枚）。
    **既定はA4横**（利用者の指示）——列が多い表なので、縦だと1行に収まらない。
    余白は四辺8mm。B4は**JIS B4(257×364mm)**。 */
 /* ---------- 用紙（§9.332で共通核へ集約） ----------
    表も`@page`の作り方も`WL.paper`の1箇所（`print-core.js`）。ここが持つのは
    **この紙の既定**（A4横＝並びの先頭。利用者の指示。列が多い表なので縦だと
    1行に収まらない）と、**この画面の`<style>`のid**だけ。 */
 const PAPER_KINDS=WL.paper.KINDS;
 const PAPER_ORIENTS=WL.paper.orients({orientFirst:'landscape'});
 const PAPER_SIZES=WL.paper.sizes({orientFirst:'landscape'});
 const PAPER_MARGIN_MM=WL.paper.MARGIN_MM;
 const MM_PER_PX=WL.paper.MM_PER_PX;
 const MIN_COL_MM=6;
 const FRAME_MM=0.5;
 const MIN_FIT=.62;
 const SHEET_SLACK_PX=6;

 function paperSizeOf(key){return WL.paper.sizeOf(key,PAPER_SIZES)}
 function paperUsableMm(key){return WL.paper.usableMm(key,PAPER_SIZES)}
 function paperKeyWith(cur,part){return WL.paper.keyWith(cur,part,PAPER_SIZES)}
 function pageRuleFor(paperKey){return WL.paper.pageRule(paperKey,PAPER_SIZES)}

 /* ---------- 設定（この端末に覚える） ----------
    既定は利用者の指示どおり **A4横 ＋ 直単位（日＋直）**。行の構成は
    `auto`＝入るなら1行・入らなければ2行（「1行で収まるものは1行構成」）。 */
 /* `filled`＝紙に載せるのは**値のある項目だけ**（§9.575。既定）。全件で空の列を刷ると、
    見出しが細って読めず（実測 57列のうち27列の見出しが切れ・空のセル60%）、読む人が探す欄が増える。 */
 const DEFAULTS={paper:'a4-landscape',unit:'shift',rows:'auto',borders:true,dense:true,filled:true};
 let pref=Object.assign({},DEFAULTS);
 try{Object.assign(pref,JSON.parse(localStorage.getItem(PREF_KEY)||'{}')||{})}catch(e){WL.quiet.note('端末の覚えが読めない（既定で続ける）',e)}
 function savePref(){try{localStorage.setItem(PREF_KEY,JSON.stringify(pref))}catch(e){WL.quiet.note('端末の覚えを書けない（次に開くと既定へ戻るだけ）',e)}}

 /* いま組み立てている紙の設備。**成り代わり中は必ずこちらが勝つ**
    （§9.235 ⑤／§9.174の`rpActiveTarget`と同じ罠）——設備をまたいで
    続けて刷るときに「いま選んでいる設備」を見に行くと、途中から別の
    設備の設定で描かれる。 */
 let activeEquipment='';
 function targetOf(eq){return TARGET_PREFIX+(String(eq||'').trim()||'共通')}
 function target(){return targetOf(activeEquipment)}

 /* ---------- 列 ----------
    候補は「基本情報」「仕掛（ロットの情報）」「操業データ」の3群。
    **呼び名の語彙はサーバー**（`lotFields`／操業データ項目マスタ）が持つ
    ので、ここに日本語の対応表を書かない（§9.163）。 */
 const BASE_COLUMNS=[
  {k:'#',virtual:true,def:1,w:26,num:true,get:(x,i)=>i+1},
  {k:'ロット番号',def:1,w:120,get:x=>x.lotNo||''},
  {k:'検査番号',def:1,w:96,get:x=>x.inspectionNo||''},
  {k:'鋳造番号',w:96,get:x=>x.castingNo||''},
  {k:'状態',w:60,get:x=>x.status||''},
  {k:'直',w:52,get:x=>x.shift||''},
  {k:'現場日',w:84,get:x=>x.workDate||''},
  {k:'作業開始',def:1,w:64,num:true,get:x=>hm(x.workStart)},
  {k:'作業終了',def:1,w:64,num:true,get:x=>hm(x.workEnd)},
  {k:'実働(分)',def:1,w:52,num:true,get:x=>(x.durationMin==null?'':x.durationMin)},
  {k:'更新者',w:76,get:x=>x.updatedBy||''},
 ];
 /* 紙は時刻だけで足りる（日付は紙の頭に出ている）。 */
 function hm(iso){
  if(!iso)return '';
  const d=new Date(iso);
  if(Number.isNaN(d.getTime()))return String(iso);
  const p=n=>String(n).padStart(2,'0');
  return `${p(d.getHours())}:${p(d.getMinutes())}`;
 }
 let lotFields=[],opKeys=[];
 function lotColumns(){
  return (lotFields||[]).map(f=>({k:f.label+(f.unit?`(${f.unit})`:''),w:82,origin:'lot',
    num:!!f.unit,get:x=>((x.basic||{})[f.key]??'')}));
 }
 /* **操業データは既定で全部出す**（この紙の主役なので）。基本情報は
    「ロットが特定できる」ぶんだけを既定にする（利用者の指示）。 */
 function opColumns(){
  return (opKeys||[]).map(n=>({k:n,w:82,origin:'op',def:1,
    get:x=>((x.opData||{})[n]??'')}));
 }
 function allColumns(){return BASE_COLUMNS.concat(lotColumns(),opColumns())}
 function columnOf(k){return allColumns().find(c=>c.k===k)||null}
 function allColumnKeys(){
  const seen=new Set(),out=[];
  allColumns().forEach(c=>{if(!seen.has(c.k)){seen.add(c.k);out.push(c.k)}});
  const l=WL.columnLayout.get(target())||{};
  (l.order||[]).forEach(k=>{if(!seen.has(k)){seen.add(k);out.push(k)}});
  Object.keys(l.formulas||{}).forEach(k=>{if(!seen.has(k)){seen.add(k);out.push(k)}});
  return out;
 }
 /* **一度も保存していないうちは既定だけ**（§9.162／§9.173の罠）。列レイアウト
    マスタのhiddenは空なので、そのまま使うと候補が全部チェック済みになり、
    保存した瞬間に選んだ覚えの無い列が紙へ出る。 */
 function initialHidden(keys,layout){
  const l=layout||WL.columnLayout.get(target())||{};
  if((l.order||[]).length)return null;
  const def=new Set(allColumns().filter(c=>c.def).map(c=>c.k));
  return (keys||allColumnKeys()).filter(k=>!def.has(k));
 }
 function visibleColumnKeys(){
  const keys=allColumnKeys(),seed=initialHidden(keys);
  if(seed){const off=new Set(seed);return keys.filter(k=>!off.has(k))}
  return keys.filter(k=>WL.columnLayout.shows(target(),k));
 }
 /* 紙に載せる列（§9.575）。`filled`なら**期間の全件で値の無い列**を外す（並び・置いた位置は変えない
    ——外した列のマスは空く）。行番号（`#`）は値を持たない列なので外さない。件が無いときは外さない
    （全部が空に見えて、紙が見出しすら持たなくなる）。配置を組み替える盤も同じ答えで載せる項目を決める
    （外した項目は盤に載せず、使うデータの一覧に「値なし」と出す）。 */
 function paperKeys(items){
  const keys=visibleColumnKeys();
  const list=items||[];
  if(pref.filled===false||!list.length)return {keys,dropped:[]};
  const views=list.map((x,i)=>rowView(x,i));
  const blank=k=>{
   const c=columnOf(k);if(c&&c.virtual)return false;
   return !views.some(v=>cellText(k,WL.cellFormat.rawOf(target(),v,k),v).trim()!=='');
  };
  const dropped=keys.filter(blank);
  const off=new Set(dropped);
  return {keys:keys.filter(k=>!off.has(k)),dropped};
 }
 function labelOf(k){return WL.columnLayout.label(target(),k)||k}
 function widthPxOf(k){
  const w=WL.columnLayout.width(target(),k);
  if(w)return w;
  const c=columnOf(k);
  return (c&&c.w)||82;
 }
 /* この列をどちらの段へ置くか。**印は`formats`の`pattern`へ**（§9.205。
    `formats[k]`へ文字列を直に入れるとサーバーが辞書以外をNoneへ落とし、
    画面では効くのに保存だけが黙って消える）。 */
 function lineOf(k){
  const f=WL.columnLayout.format(target(),k);
  const m=/(?:^|\|)段:(\d)/.exec((f&&f.pattern)||'');
  const n=m?Number(m[1]):0;
  return (n===1||n===2)?n:0;      /* 0＝自動（幅で決める） */
 }

 /* ---------- 値 ---------- */
 function rowView(x,i){
  const row={};
  allColumns().forEach(c=>{
   try{row[c.k]=c.get?c.get(x,i):''}catch(e){row[c.k]=''}
  });
  return row;
 }
 /* **整形に失敗したら生の値を出す**のが原則（空欄にしない）。読み替え→書式→
    生の値の順は`WL.cellFormat`が持つので、ここで組み立て直さない。 */
 function cellText(k,raw,row){
  try{
   /* 表示の値で見る読み替え（§9.474）にも効くよう、列の見え方を渡す（§9.479）。 */
   const r=WL.cellFormat.cell({raw,format:WL.columnLayout.format(target(),k),
     rule:WL.columnLayout.rule(target(),k),row,column:k,view:WL.cellFormat.viewOf(target())});
   return (r&&r.text)!=null?String(r.text):(raw==null?'':String(raw));
  }catch(e){return raw==null?'':String(raw)}
 }

 /* ---------- 紙の単位（日 / 日＋直） ----------
    **紙の切り方は画面の基準に従う**（§9.198／§9.195）——画面が現場歴で
    数えているのに紙が暦だと、日ごとに配る紙で件数が合わなくなる。 */
 function bucketOf(x,opt){
  const day=(opt.basis==='cal'?x.calDate:x.workDate)||'（日付なし）';
  return opt.unit==='shift'?{key:day+' '+(x.shift||''),day,shift:x.shift||''}
                           :{key:day,day,shift:''};
 }
 function buildPages(items,opt){
  const map=new Map();
  (items||[]).forEach(x=>{
   const b=bucketOf(x,opt);
   if(!map.has(b.key))map.set(b.key,{day:b.day,shift:b.shift,rows:[]});
   map.get(b.key).rows.push(x);
  });
  const pages=[...map.values()];
  /* 日付の古い順・同じ日は直の名前順。**並べ替えの根拠は1箇所**
     （画面と紙で並びが違うと、どちらが正か分からない）。 */
  pages.sort((a,b)=>(a.day===b.day?String(a.shift).localeCompare(String(b.shift))
                                  :String(a.day).localeCompare(String(b.day))));
  pages.forEach(p=>p.rows.sort((a,b)=>String(a.refAt||'').localeCompare(String(b.refAt||''))));
  return pages;
 }

 /* ---------- 段組の答え（§9.553） ----------
    **答えは`WL.recordLayout.plan()`の1本**（紙と一覧が同じ答えを読む）。ここが渡すのは
    この紙の材料だけ: 出す列・置いた位置（列レイアウトマスタの`places`）・ふだんの幅・
    紙の刷れる幅（px換算）・古い「段:N」の印。 */
 function usablePx(paper){return (paperUsableMm(paper).w-FRAME_MM)/MM_PER_PX}
 /* ---------- 項目の幅は中身から（§9.577・利用者の指示「幅は項目ごとにフレキシブルに」） ----------
    段組の幅は**その紙に実際に出る値の最長と見出し**から決める（画面の列幅は画面で読むための幅）。
    測るのは**紙と同じCSSで描いた表**（`canvas`の見積もりでは足りなくなる・§9.294 ④と同じ作法）。
    見出しは2行まで折り返すので「全体の半分か、いちばん長い語」、値は折り返さない。
    同じ材料なら測り直さない（§9.198）。件が無ければ画面の幅へ倒す。 */
 const CONTENT_SLACK_MM=0.5;
 let contentCache={sig:'',items:null,val:null};
 function measureContent(keys,items,dense){
  const views=items.map((x,i)=>rowView(x,i));
  const host=document.createElement('section');
  host.className='os-page';host.dataset.paper='a3-landscape';if(dense)host.dataset.dense='on';
  host.style.cssText='position:absolute;left:-99999px;top:0;width:auto;min-height:0;visibility:hidden';
  const td=k=>{const c=columnOf(k);return `<td class="os-c${(c&&c.num)?' os-num':''}">`};
  host.innerHTML=`<table class="os-table" style="width:max-content;table-layout:auto"><tbody>`
   +views.map(v=>`<tr>${keys.map(k=>td(k)+esc(cellText(k,WL.cellFormat.rawOf(target(),v,k),v))+'</td>').join('')}</tr>`).join('')
   +`</tbody></table><div class="os-measure-head">${keys.map(k=>`<b>${esc(labelOf(k))}</b>`
     +String(labelOf(k)).split(/[\s（(・／/]/).filter(Boolean).map(t=>`<b>${esc(t)}</b>`).join('')).join('')}</div>`;
  document.body.appendChild(host);
  try{
   const row=host.querySelector('tbody tr');
   const cells=row?[...row.children]:[];
   const cs=cells[0]?getComputedStyle(cells[0]):null;
   const edge=cs?(parseFloat(cs.paddingLeft)+parseFloat(cs.paddingRight)+parseFloat(cs.borderLeftWidth)+parseFloat(cs.borderRightWidth)):0;
   const heads=[...host.querySelectorAll('.os-measure-head b')];
   const out=new Map();let at=0;
   keys.forEach((k,i)=>{
    const whole=heads[at].getBoundingClientRect().width;at++;
    let word=0;const n=String(labelOf(k)).split(/[\s（(・／/]/).filter(Boolean).length;
    for(let j=0;j<n;j++,at++)word=Math.max(word,heads[at].getBoundingClientRect().width);
    const val=cells[i]?cells[i].getBoundingClientRect().width:0;
    out.set(k,Math.max(val,Math.max(whole/2,word)+edge)+CONTENT_SLACK_MM/MM_PER_PX);
   });
   return out;
  }finally{host.remove()}
 }
 /* 項目の幅（px）を答える関数。`items`が無い・測れないときは画面の列幅（`widthPxOf`）。 */
 function naturalOf(keys,items,dense){
  if(!(items||[]).length)return widthPxOf;
  /* 同じ材料（同じ件の並び・項目・表示名・書式・読み替え・字の大きさ）なら測り直さない。 */
  const l=WL.columnLayout.get(target())||{};
  const sig=JSON.stringify([keys,keys.map(labelOf),l.formats||{},l.rules||{},l.formulas||{},dense?1:0]);
  if(contentCache.sig!==sig||contentCache.items!==items){
   try{contentCache={sig,items,val:measureContent(keys,items,dense)}}
   catch(e){WL.quiet.note('中身の幅を測れない（画面の列幅で組む）',e);contentCache={sig,items,val:null}}
  }
  const m=contentCache.val;
  return m?(k=>m.has(k)?m.get(k):widthPxOf(k)):widthPxOf;
 }
 /* 段組を選んだ（`rows:'2'`）・一覧で段組にしたときは**最低2段**（§9.575）。 */
 function stackPlan(keys,opt){
  return WL.recordLayout.plan(keys,{placeOf:k=>WL.columnLayout.place(target(),k),
   naturalPx:naturalOf(keys,opt.items,opt.dense!==false),usablePx:usablePx(opt.paper),lineHint:lineOf,minLines:opt.rows==='2'?2:1});
 }
 /* 1件の行数の説明（いま何段で・どこから決まったか・入らない項目）。**画面の字は答えから作る**。 */
 function stackNote(opt){
  const p=opt.plan;
  if(!p)return `1行構成です（${opt.keys.length}列）。`;
  const by=n=>p.cells.filter(c=>c.line===n).length;
  const placed=p.cells.filter(c=>!c.auto).length;
  const out=[`${p.lines}段構成です（${Array.from({length:p.lines},(_,i)=>`${WL.recordLayout.lineName(i+1,p.lines)} ${by(i+1)}項目`).join(' / ')}）。`
   +(placed?`置いた位置 ${placed}項目${p.cells.length>placed?`・自動 ${p.cells.length-placed}項目`:''}。`:'位置は幅から自動で決めています。')];
  if(p.overflow.length)out.push(`<b class="os-pv-bad">盤に入らない ${p.overflow.length}項目は紙に出ません</b>（${p.overflow.map(k=>esc(labelOf(k))).join('・')}）。`);
  if(p.tight.length)out.push(`<b class="os-pv-bad">値が切れうる ${p.tight.length}項目</b>（${p.tight.map(k=>esc(labelOf(k))).join('・')}）——置いた幅が中身より狭いためです。`);
  out.push('段・位置・幅は「② 配置を組み替える」で決められます。');
  return out.join('');
 }
 /* 1行で出すか、段組で出すか。**`auto`は「置いた位置が無く、1行で紙に入るなら1行」**
    （利用者の指示「1行で収まるものは通常の1行構成」・§9.241 ②）。置いた位置があれば段組。 */
 function usesStack(keys,opt){
  if(opt.rows==='1')return false;
  if(opt.rows==='2')return true;
  if(keys.some(k=>WL.columnLayout.place(target(),k)))return true;
  const nat=naturalOf(keys,opt.items,opt.dense!==false);
  return keys.reduce((s,k)=>s+Math.max(MIN_COL_MM,nat(k)*MM_PER_PX),0)>paperUsableMm(opt.paper).w-FRAME_MM;
 }

 /* ---------- 幅をmmで配る（§9.236 ③「自然体」） ----------
    まず画面の実効px幅を96dpi換算でmmへ直し、**収まるならそのまま**。
    収まらないときだけ合計が予算ちょうどになるよう比例で縮める。
    **下限に着いた列を固定して配り直す**——1回の掛け算だと、床に当たった
    列のぶんだけ合計が膨らんで紙からはみ出す（§9.237）。 */
 /* 下限のある比例配分と丸めは`WL.paper.shareMm()`の1箇所（§9.332）。
    **ここには写しを置かない**——以前はこの1本だけ§9.295の直し（端数は広い列
    から0.1mmずつ散らして引く）が入っておらず、**いちばん広い列から一度に
    引く**古い形のまま残っていた（その列が切れる、と§9.295が名指しで禁じた形）。 */
 function shareMm(natural,budget){
  return WL.paper.shareMm(natural,budget,{min:MIN_COL_MM,step:0.1});
 }
 function withMm(keys,usableMm){
  const natural=keys.map(k=>Math.max(MIN_COL_MM,widthPxOf(k)*MM_PER_PX));
  const budget=usableMm-FRAME_MM;
  const total=natural.reduce((s,v)=>s+v,0);
  if(total<=budget)return {mm:natural.map(v=>Math.round(v*100)/100),fit:1,over:0};
  return {mm:shareMm(natural,budget),fit:Math.max(MIN_FIT,budget/total),over:total-budget};
 }
 /* ---------- 紙1枚のHTML ---------- */
 /* 紙の表の組み立て。**段組は横`UNITS`本の同じ幅のトラック**（盤の1マス＝紙の刷れる幅の1/UNITS）に
    `colspan`で置き、空いたマスは空のセル（詰めない＝盤で見たとおり）。1行構成は今までどおり
    ふだんの幅をmmへ配る（収まればそのまま・溢れたときだけ縮める・§9.236 ③）。 */
 function tableParts(opt){
  const usable=paperUsableMm(opt.paper);
  if(opt.plan){
   const U=WL.recordLayout.UNITS;
   const unit=Math.floor((usable.w-FRAME_MM)/U*100)/100;
   const lines=Array.from({length:opt.plan.lines},(_,i)=>WL.recordLayout.segments(opt.plan,i+1));
   return {tracks:Array(U).fill(unit),fit:1,lines};
  }
  const keys=opt.keys,w=withMm(keys,usable.w);
  return {tracks:w.mm,fit:w.fit,lines:[keys.map((k,i)=>({k,col:i,span:1}))]};
 }
 function pageHtml(page,opt,no,total){
  const T=tableParts(opt);
  const tableMm=T.tracks.reduce((s,v)=>s+v,0);
  const head=T.lines.map((segs,i)=>`<tr class="os-head-${i+1}${i?' os-head-sub':''}">`
   +segs.map(g=>g.k==null?`<th class="os-gap" colspan="${g.span}"></th>`
     :`<th colspan="${g.span}" data-k="${esc(g.k)}">${esc(labelOf(g.k))}</th>`).join('')+`</tr>`).join('');
  const cellHtml=(g,view)=>{
   if(g.k==null)return `<td class="os-gap" colspan="${g.span}"></td>`;
   /* 値は作り方の式を通す（§9.489・`rawOf()`の1本。以前は計算列のセルが空だった）。 */
   const raw=WL.cellFormat.rawOf(target(),view,g.k),c=columnOf(g.k);
   return `<td class="os-c${(c&&c.num)?' os-num':''}" colspan="${g.span}">`
    +esc(cellText(g.k,raw,view))+`</td>`;
  };
  const body=(page.rows||[]).map((x,i)=>{
   const view=rowView(x,(page.startNo||1)+i-1);
   /* 1件の最後の段に`os-rec-end`（件と件のあいだの太い線）。段の数は3・4もある（§9.553）。 */
   const last=T.lines.length>1?T.lines.length-1:-1;
   return T.lines.map((segs,j)=>`<tr data-row="${i}" class="os-row-${j+1}${j===last?' os-rec-end':''}">`
    +segs.map(g=>cellHtml(g,view)).join('')+`</tr>`).join('');
  }).join('');
  const dayLabel=page.day||'（日付なし）';
  const basisLabel=opt.basis==='cal'?'太陽暦':'現場歴';
  return `<section class="os-page" data-paper="${esc(opt.paper)}"`
   +(opt.borders===false?' data-borders="off"':'')
   +(opt.dense?' data-dense="on"':'')
   +` style="--os-fit:${T.fit}">`
   +`<header class="os-head">`
   +`<b class="os-title">操業データ表</b>`
   +`<span class="os-eq">${esc(opt.equipment||'すべての設備')}</span>`
   +`<span class="os-day">${esc(dayLabel)}<i>${esc(basisLabel)}</i></span>`
   +(opt.unit==='shift'?`<span class="os-shift">${esc(page.shift||'（直なし）')}</span>`:'')
   +`<span class="os-count">${(page.rows||[]).length}件`
   +((page.parts||1)>1?` <i>この${opt.unit==='shift'?'直':'日'}は全${page.total||0}件</i>`:'')
   +`</span></header>`
   +`<div class="os-table-wrap"><table class="os-table" style="width:${tableMm}mm">`
   +`<colgroup>${T.tracks.map(v=>`<col style="width:${v}mm">`).join('')}</colgroup>`
   +`<thead>${head}</thead><tbody>${body}</tbody>`
   +`</table></div>`
   +`<footer class="os-foot">`
   +`<span>${esc(opt.equipment||'すべての設備')} ／ ${esc(dayLabel)}`
   +(opt.unit==='shift'?' ／ '+esc(page.shift||'（直なし）'):'')+`</span>`
   +`<span>${no} / ${total}</span></footer></section>`;
 }

 function ensureArea(){
  let el=$id(AREA_ID);
  if(el)return el;
  el=document.createElement('div');el.id=AREA_ID;el.className='os-print-area';
  document.body.appendChild(el);
  return el;
 }
 /* ---------- 何枚になるかは「測って」決める（§9.115） ----------
    **定数で決め打ちにしないこと**——足りなければ最後の数件が次の紙へこぼれ、
    脚の「1 / 4」が嘘になる。**高さを固定しない**（flexの器で高さを決めると
    表が縮み、実際より多く入るように見える）。
    1件が2行のときも、**同じ`data-row`を1つの塊**として割るので割れない。 */
 function splitToSheets(pages,opt){
  const area=ensureArea();
  const keep=area.getAttribute('style');
  const paperW=paperSizeOf(opt.paper).w;
  const out=[];
  try{
   area.setAttribute('style',`display:block;position:fixed;left:-10000px;top:0;width:${paperW}mm;visibility:hidden`);
   (pages||[]).forEach(p=>{
    const total=(p.rows||[]).length;
    if(!total){out.push({...p,startNo:1,part:1,parts:1,total});return}
    area.innerHTML=pageHtml({...p,startNo:1,part:1,parts:1,total},opt,1,1);
    const pg=area.querySelector('.os-page'),foot=area.querySelector('.os-foot');
    const trs=[...area.querySelectorAll('tbody tr')];
    if(!pg||!foot||!trs.length){out.push({...p,startNo:1,part:1,parts:1,total});return}
    const cs=getComputedStyle(pg);
    const sheetH=parseFloat(cs.minHeight)||0;
    const padBottom=parseFloat(cs.paddingBottom)||0;
    const limit=pg.getBoundingClientRect().top+sheetH-padBottom-foot.offsetHeight-SHEET_SLACK_PX;
    const hs=trs.map(t=>t.getBoundingClientRect().height);
    const rowAt=trs.map(t=>t.dataset.row==null?null:Number(t.dataset.row));
    /* 1件が2行のときは**同じ`data-row`をまとめて1つの塊**にする
       （§9.235 ③）。割ると、測ったときの行数と刷り上がりが食い違う。 */
    const blocks=[];
    trs.forEach((t,i)=>{
     const last=blocks[blocks.length-1];
     if(last&&rowAt[i]!=null&&last.row===rowAt[i]){last.idx.push(i);last.h+=hs[i];return}
     blocks.push({row:rowAt[i],idx:[i],h:hs[i]});
    });
    const avail=limit-trs[0].getBoundingClientRect().top;
    const chunks=[];let cur=[],acc=0;
    blocks.forEach(b=>{
     if(cur.length&&acc+b.h>avail){chunks.push(cur);cur=[];acc=0}
     cur.push(b);acc+=b.h;
    });
    if(cur.length)chunks.push(cur);
    const pages2=chunks.map(list=>list.map(b=>b.row).filter(v=>v!=null))
                       .filter(list=>list.length);
    if(!pages2.length){out.push({...p,startNo:1,part:1,parts:1,total});return}
    /* **通し番号はその日の頭から続ける／件数はその日の合計のまま**（§9.115）。 */
    pages2.forEach((idx,i)=>out.push({...p,rows:idx.map(j=>p.rows[j]),
      startNo:idx[0]+1,part:i+1,parts:pages2.length,total}));
   });
  }finally{
   area.innerHTML='';
   if(keep==null)area.removeAttribute('style');else area.setAttribute('style',keep);
  }
  return out;
 }

 function printPages(sheets,opt,title){
  WL.printCore.printOnPage({
   area:ensureArea(),
   html:sheets.map((p,i)=>pageHtml(p,opt,i+1,sheets.length)).join(''),
   styleId:PAGE_STYLE_ID,paper:opt.paper,paperSizes:PAPER_SIZES,
   printClass:PRINT_CLASS,title:title});
 }

 /* ---------- プレビュー（§9.186「印刷はプレビューを先に出す」） ----------
    押したらすぐ今の条件の紙を出し、設定を触るとその場で刷り上がりが変わる。
    **組み立ては上の1本**（`buildPages`/`splitToSheets`/`pageHtml`）を通す
    ——プレビュー専用の組み立てを作らない（見たものと刷るものが違ったら
    意味が無い）。 */
 const pv={items:[],src:{},gap:'',defsMissed:false,opt:null,sheets:[],busy:false,again:false,basis:'work',from:'',to:'',onClose:null};
 /* 窓の骨組み。**作業でタブを分ける**（§9.575・5案＋複合案から H1）——「① 印刷する」は設定と紙、
    「② 配置を組み替える」は使うデータ・盤・紙の見本（大きく）。前は1枚に両方を積み、盤を開くと紙が
    0.53倍まで縮んでいた。 */
 function ensurePreview(){
  let el=$id('osPreview');if(el)return el;
  el=document.createElement('div');el.className='os-pv';el.id='osPreview';el.hidden=true;
  el.innerHTML=`<div class="os-pv-dialog" role="dialog" aria-modal="true" aria-labelledby="osPvTitle">
    <header class="os-pv-head">
     <div><small>測定実績</small><h2 id="osPvTitle">操業データ表</h2></div>
     <nav class="os-pv-tabs" id="osPvTabs" role="tablist" aria-label="すること">
      <button type="button" role="tab" data-tab="print" title="用紙・単位・載せる項目を決めて刷ります">① 印刷する</button>
      <button type="button" role="tab" data-tab="layout" title="1件ぶんの項目を、段・位置・幅で並べ替えます（紙の見出しを押しても選べます）">② 配置を組み替える</button>
     </nav>
     <button type="button" id="osPvClose" class="os-pv-x" aria-label="閉じる">×</button>
    </header>
    <div class="os-pv-body">
     <aside class="os-pv-side">
      <section><h3>① 1枚の単位</h3><div class="os-pv-seg" id="osPvUnit">
        <button type="button" data-unit="shift" title="日＋直ごとに1枚（既定）">直ごと（日＋直）</button>
        <button type="button" data-unit="date" title="日ごとに1枚">日ごと</button></div></section>
      <section><h3>② 1件の行数</h3><div class="os-pv-seg" id="osPvRows">
        <button type="button" data-rows="auto" title="入るなら1行、入らなければ段組（置いた位置があれば段組）">自動</button>
        <button type="button" data-rows="1" title="必ず1行。入りきらないときは列を細くして詰めます">1行</button>
        <button type="button" data-rows="2" title="1件を段に分けて出します（既定は2段・項目が多ければ最大4段）。位置は「② 配置を組み替える」で決められます">段組</button></div>
       <p class="os-pv-note" id="osPvRowsNote"></p></section>
      <section><h3>③ 用紙</h3>
       <!-- 大きさと向きは別の欄(§9.252)。掛け合わせて並べると用紙を1つ
            足すたびに札が2枚増える。 -->
       <div class="os-pv-sub">大きさ</div>
       <div class="os-pv-seg" id="osPvPaperKind">
        ${PAPER_KINDS.map(k=>`<button type="button" data-kind="${k.key}">${k.label}</button>`).join('')}
       </div>
       <div class="os-pv-sub">向き</div>
       <div class="os-pv-seg" id="osPvPaperOrient">
        ${PAPER_ORIENTS.map(o=>`<button type="button" data-orient="${o.key}">${o.label}</button>`).join('')}
       </div>
       <p class="os-pv-note" id="osPvPaperNow"></p></section>
      <section><h3>④ 載せる項目</h3><div class="os-pv-seg" id="osPvFilled">
        <button type="button" data-filled="on" title="この期間の全件で値の無い項目は紙に載せません（既定）">値のある項目だけ</button>
        <button type="button" data-filled="off" title="値の無い項目も、空の欄のまま載せます">すべて</button></div>
       <p class="os-pv-note" id="osPvFilledNote"></p></section>
      <section><h3>⑤ 見せ方</h3>
       <label class="os-pv-check"><input type="checkbox" id="osPvBorders">枠線を出す</label>
       <label class="os-pv-check"><input type="checkbox" id="osPvDense">高密度（文字と余白を詰める）</label>
       <button type="button" class="os-pv-btn" id="osPvColumns">列の見え方（名前・書式・読み替え）…</button>
      </section>
      <section class="os-pv-sum" id="osPvSum"></section>
     </aside>
     <div class="os-pv-main">
      <div class="os-pv-board" id="osPvBoard" hidden></div>
      <div class="os-pv-bar">
       <span id="osPvCount"></span><span class="os-pv-gap" id="osPvGap" role="status" hidden></span>
       <span class="os-pv-look" id="osPvLook" hidden>できあがり
        <span class="os-pv-seg" id="osPvLookSeg"><button type="button" data-look="paper" class="is-on">紙</button><button type="button" data-look="list">一覧（段組）</button></span></span>
       <span class="os-pv-grow"></span>
       <button type="button" class="os-pv-btn os-pv-btn--primary" id="osPvPrint">この内容で印刷</button>
      </div>
      <div class="os-pv-scroll" id="osPvScroll"><div class="os-pv-scale" id="osPvScale"></div></div>
      <div class="os-pv-listview" id="osPvList" hidden></div>
     </div>
    </div></div>`;
  document.body.appendChild(el);
  wirePreview(el);
  return el;
 }
 /* プレビューの操作を配線する（作るのは1回だけ・`ensurePreview()`が呼ぶ）。 */
 function wirePreview(el){
  $id('osPvClose').onclick=closePreview;
  $id('osPvPrint').onclick=doPrint;
  $id('osPvColumns').onclick=openColumnPanel;
  el.querySelectorAll('#osPvTabs [data-tab]').forEach(b=>b.onclick=()=>setTab(b.dataset.tab));
  el.querySelectorAll('#osPvLookSeg [data-look]').forEach(b=>b.onclick=()=>setLook(b.dataset.look));
  /* 組み替える間は**紙の見出しを押すと、その項目を盤で選ぶ**（§9.575）。盤と紙の同じ項目が光る。 */
  $id('osPvScale').addEventListener('click',e=>{
   const th=board.ctl&&e.target.closest('th[data-k]');
   if(th)board.ctl.select(th.dataset.k);
  });
  /* **設定はclickで受ける**（§9.90。`change`は`click`の後に飛ぶので、
     押した結果で作り直す作りだと反映されない）。 */
  el.querySelectorAll('#osPvUnit [data-unit]').forEach(b=>b.onclick=()=>{pref.unit=b.dataset.unit;afterPref()});
  el.querySelectorAll('#osPvRows [data-rows]').forEach(b=>b.onclick=()=>{pref.rows=b.dataset.rows;afterPref()});
  el.querySelectorAll('#osPvFilled [data-filled]').forEach(b=>b.onclick=()=>{pref.filled=b.dataset.filled==='on';afterPref()});
  el.querySelectorAll('#osPvPaperKind [data-kind],#osPvPaperOrient [data-orient]')
   .forEach(b=>b.onclick=()=>{
    pref.paper=paperKeyWith(pref.paper,b.dataset.kind||b.dataset.orient);afterPref();
   });
  $id('osPvBorders').onclick=()=>{pref.borders=$id('osPvBorders').checked;afterPref()};
  $id('osPvDense').onclick=()=>{pref.dense=$id('osPvDense').checked;afterPref()};
  /* **背景クリックでは閉じない**（§9.221 ①）。閉じる場所は×とEscだけ。 */
  if(WL.modal&&typeof WL.modal.keepOpen==='function')WL.modal.keepOpen(el);
  document.addEventListener('keydown',e=>{
   const box=$id('osPreview');
   if(!box||box.hidden)return;
   const esc=(WL.modal&&typeof WL.modal.escCloses==='function')
    ?WL.modal.escCloses(e):(e.key==='Escape'&&!e.isComposing&&e.keyCode!==229);
   if(esc)closePreview();
  });
 }
 function afterPref(){savePref();paintOptions();renderPreview()}
 function paintOptions(){
  const on=(sel,attr,val)=>document.querySelectorAll(sel).forEach(b=>
   b.classList.toggle('is-on',b.dataset[attr]===val));
  on('#osPvUnit [data-unit]','unit',pref.unit);
  on('#osPvRows [data-rows]','rows',pref.rows);
  on('#osPvFilled [data-filled]','filled',pref.filled===false?'off':'on');
  const cur=paperSizeOf(pref.paper);
  on('#osPvPaperKind [data-kind]','kind',cur.kind);
  on('#osPvPaperOrient [data-orient]','orient',cur.orient);
  /* **いまの用紙と刷れる範囲を文字で出す**（§9.252・§CLAUDE 6）
     ——余白を引く暗算をさせない。 */
  const now=$id('osPvPaperNow');
  if(now){
   const u=paperUsableMm(cur.key);
   now.textContent=`いまの用紙は ${cur.label} ${cur.w}×${cur.h}mm。`
    +`四辺 ${PAPER_MARGIN_MM}mm を空けるので、刷れる範囲は ${u.w}×${u.h}mm です。`;
  }
  const b=$id('osPvBorders');if(b)b.checked=pref.borders!==false;
  const d=$id('osPvDense');if(d)d.checked=pref.dense!==false;
 }
 function currentOpt(){
  const pk=paperKeys(pv.items),keys=pk.keys;
  const opt={paper:pref.paper,unit:pref.unit,rows:pref.rows,borders:pref.borders!==false,
             dense:pref.dense!==false,basis:pv.basis,equipment:activeEquipment,keys,dropped:pk.dropped,items:pv.items};
  /* 段組のときだけ答えを持つ（1行構成は`keys`の並びのまま）。 */
  opt.plan=usesStack(keys,opt)?stackPlan(keys,opt):null;
  return opt;
 }
 /* 「④ 載せる項目」の一言（外した数と名前・数は答えから作る）。 */
 function filledNote(opt){
  const n=opt.keys.length,d=opt.dropped;
  if(pref.filled===false)return `値の無い項目も載せます（${n}項目）。`;
  if(!d.length)return `どの項目にも値があります（${n}項目を載せる）。`;
  /* 名前は畳む（34項目並べると設定が画面の下へ押し出される）。 */
  return `${pv.items.length}件とも値の無い ${d.length}項目を外しています（${n}項目を載せる）。`
   +`<details class="os-pv-more"><summary>外した${d.length}項目</summary>${d.map(k=>esc(labelOf(k))).join('・')}</details>`;
 }
 function paintSummary(opt){
  const sum=$id('osPvSum');if(!sum)return;
  const w=tableParts(opt);
  sum.innerHTML=`<h3>いまの紙</h3><dl>`
   +`<div><dt>設備</dt><dd>${esc(activeEquipment||'すべての設備')}</dd></div>`
   +`<div><dt>期間</dt><dd>${esc(pv.from||'—')} 〜 ${esc(pv.to||'—')}</dd></div>`
   +`<div><dt>日付の数え方</dt><dd>${pv.basis==='cal'?'太陽暦':'現場歴'}</dd></div>`
   +`<div><dt>載せる列</dt><dd>${opt.keys.length}列</dd></div>`
   +(opt.plan?`<div><dt>幅</dt><dd>配置の盤の${WL.recordLayout.UNITS}マス＝紙の刷れる幅（1マス 約${w.tracks[0]}mm）</dd></div>`
     :`<div><dt>幅</dt><dd>${w.fit<1?`紙に入らないので ${Math.round(w.fit*100)}% に縮めています`:'画面で決めた幅をそのまま使っています'}</dd></div>`)
   +`</dl>`;
 }
 function renderPreview(){
  if(pv.busy){pv.again=true;return}
  pv.busy=true;
  try{
   const opt=currentOpt();
   pv.opt=opt;
   const pages=buildPages(pv.items,opt);
   pv.sheets=splitToSheets(pages,opt);
   const scale=$id('osPvScale');
   if(scale)scale.innerHTML=pv.sheets.map((p,i)=>pageHtml(p,opt,i+1,pv.sheets.length)).join('');
   const cnt=$id('osPvCount');
   if(cnt)cnt.textContent=`${pv.items.length}件 / ${pv.sheets.length}枚`;
   paintGap();
   const note=$id('osPvRowsNote');
   if(note)note.innerHTML=stackNote(opt);
   const fn=$id('osPvFilledNote');
   if(fn)fn.innerHTML=filledNote(opt);
   paintSummary(opt);
   if(board.on&&board.look==='list')paintPreviewList();
   markPick();
   fitPreview();
  }finally{
   pv.busy=false;
   if(pv.again){pv.again=false;renderPreview()}
  }
 }
 /* 読めていない物（実績・配置・項目）は、刷るボタンの横で言う（設定の列の下では、送らないと目に入らない・§9.904・§9.931）。 */
 const oddText=()=>[WL.columnLayout.unread(target())&&'この設備の配置',pv.defsMissed&&'操業データの項目'].filter(Boolean).join('と');
 function paintGap(){
  const gap=$id('osPvGap');if(!gap)return;
  const odd=oddText();
  gap.hidden=!pv.gap&&!odd;
  gap.innerHTML=(pv.gap?`<b>この紙に入っていない実績があります。</b>${esc(pv.gap)}`:'')
   +(odd?`<b>いつもの並びではありません。</b>${odd}を読めないため、既定の並びで載せています。<button type="button" class="os-pv-btn" id="osPvReread">もう一度読む</button>`:'');
  if(odd)$id('osPvReread').onclick=()=>reread().catch(WL.quiet('配置を読み直せない（既定の並びのまま）'));
 }
 /* 読めなかった配置・項目を読み直して、紙を組み直す。待つあいだに別の設備の紙になっていたら当てない。 */
 async function reread(){
  const opt=pv.src;
  if(pv.defsMissed&&typeof opt.readDefs==='function'){
   const got=await opt.readDefs();
   if(pv.src!==opt)return;
   pv.defsMissed=got.missed;opt.opDefs=got.defs;
  }
  await prepare(opt);
  if(pv.src===opt){paintOptions();renderPreview()}
 }
 /* 倍率は**幅と高さの両方**へ合わせる（§9.186。幅だけだと1枚が縦に切れ、
    紙に収まるかが分からない）。**組み替える間は幅だけ**（§9.575）——見出しを押して選ぶので、
    字が読める大きさが要る（縦は流して見る）。**`offsetWidth`で測る**——
    `getBoundingClientRect()`はtransform後の見かけなので、回を重ねるほど縮む。 */
 function fitPreview(){
  const box=$id('osPvScroll'),scale=$id('osPvScale');
  if(!box||!scale)return;
  const page=scale.querySelector('.os-page');
  if(!page)return;
  const w=page.offsetWidth,h=page.offsetHeight;
  if(!w||!h)return;
  const byW=(box.clientWidth-24)/w;
  const z=Math.max(.15,Math.min(board.on?byW:Math.min(byW,(box.clientHeight-24)/h),1));
  scale.style.setProperty('--os-zoom',String(z));
  /* `transform`は場所を空けないので、器の寸法はJSが入れる。 */
  scale.style.setProperty('--os-zoom-w',(w*z)+'px');
  scale.style.setProperty('--os-zoom-h',((h*z)+12)*Math.max(1,pv.sheets.length)+'px');
 }
 async function doPrint(){
  if(oddText())await reread();   // 読めるようになっていれば、いつもの並びで刷る
  if(!pv.sheets.length){
   showToast&&showToast('刷る紙がありません','この設備・期間には実績がありません。',4200);return;
  }
  printPages(pv.sheets,pv.opt,`操業データ表_${activeEquipment||'全設備'}`);
 }
 function closePreview(){
  if(board.on)closeBoard(true);
  const el=$id('osPreview');if(el)el.hidden=true;
  if(typeof pv.onClose==='function'){const f=pv.onClose;pv.onClose=null;f()}
 }

 /* ---------- ② 配置を組み替える（§9.553・§9.575） ----------
    盤は**このプレビューのタブ**（窓の中から窓を開かない・§9.368）。左に使うデータ、上に盤、下に紙の見本
    （幅いっぱい）——盤を触るたびに描き直し、**紙の見出しを押すと盤の同じ項目を選ぶ**。
    盤の中身は下書き（`columnLayout.stage`）——保存を押すまで保存済みは変わらない。 */
 const board={on:false,ctl:null,look:'paper',dirty:false};
 const GROUP_OF={lot:'ロットの情報',op:'操業データ'};
 function groupOf(k){
  const c=columnOf(k);
  if(!c)return '計算した列';
  return GROUP_OF[c.origin]||'基本情報';
 }
 /* タブの切り替えは1本（札の印・盤の出し入れ・押せる物）。保存していない配置は**黙って捨てない**
    ——印刷へ戻る前に「保存」か「やめる」を選んでもらう（盤の下の1行で言う）。 */
 function setTab(tab){
  if(tab==='layout'){if(!board.on)openBoard();}
  else if(board.on){
   if(board.dirty){board.ctl.say('保存していない配置があります。「この配置を保存」か「やめる（捨てる）」を押すと、印刷へ戻ります。');return}
   closeBoard(true);
  }
  paintTabs();
 }
 function paintTabs(){
  document.querySelectorAll('#osPvTabs [data-tab]').forEach(b=>{
   const on=(b.dataset.tab==='layout')===board.on;
   b.classList.toggle('is-on',on);b.setAttribute('aria-selected',String(on));
  });
  const pr=$id('osPvPrint');if(pr)pr.hidden=board.on;
 }
 /* 盤で選んだ項目を紙の見出しでも光らせる（盤が描くたび・紙を描き直すたび）。 */
 function markPick(){
  const sel=board.ctl?board.ctl.state.sel:'';
  document.querySelectorAll('#osPvScale th[data-k]').forEach(th=>th.classList.toggle('is-pick',!!sel&&th.dataset.k===sel));
 }
 function openBoard(){
  const host=$id('osPvBoard');if(!host)return;
  board.on=true;board.dirty=false;host.hidden=false;$id('osPvLook').hidden=false;
  $id('osPreview').classList.add('is-board');
  const t=target();
  board.ctl=WL.recordLayout.board(host,{
   target:t,
   keys:()=>allColumnKeys(),
   initialHidden:()=>{const l=WL.columnLayout.get(t)||{};const seed=initialHidden(allColumnKeys(),l);return seed||l.hidden||[]},
   labelOf,groupOf,naturalPx:k=>naturalOf(allColumnKeys(),pv.items,pref.dense!==false)(k),usablePx:()=>usablePx(pref.paper),lineHint:lineOf,minLines:()=>(pref.rows==='2'?2:1),
   mmPerUnit:()=>(paperUsableMm(pref.paper).w-FRAME_MM)/WL.recordLayout.UNITS,
   onPaint:markPick,
   /* 紙に載せない項目は盤にも載せない（盤と紙を同じにする・§9.575）。 */
   skip:k=>!!pv.opt&&pv.opt.dropped.includes(k),
   skipWhy:'この期間の全件で値が無いので、紙にも盤にも載せていません（「① 印刷する」の「載せる項目」で「すべて」にすると載ります）',
   onDraft:d=>{
    board.dirty=true;
    /* 段組の配置を決めている間は**段組で見せる**（1行のままだと盤を触っても紙が変わらない）。 */
    if(pref.rows==='1'){pref.rows='2';savePref();paintOptions()}
    WL.columnLayout.stage(t,{...WL.columnLayout.get(t),order:allColumnKeys(),hidden:d.hidden,places:d.places});
    renderPreview();
   },
   onSave:async d=>{
    try{
     await WL.columnLayout.patch(t,{order:allColumnKeys(),hidden:d.hidden,places:d.places});
     WL.columnLayout.discard(t);
     showToast&&showToast('段組の配置を保存しました','この設備の紙と、測定実績の一覧（段組）に同じ配置で出ます。',3200);
     closeBoard(false);paintTabs();
    }catch(e){showToast&&showToast('配置を保存できませんでした',e&&e.message||String(e),6000)}
   },
   onClose:()=>{closeBoard(true);paintTabs()},
  });
  paintTabs();
  renderPreview();
 }
 function closeBoard(discard){
  const host=$id('osPvBoard');
  if(discard)WL.columnLayout.discard(target());
  board.on=false;board.ctl=null;board.dirty=false;
  if(host){host.hidden=true;host.innerHTML=''}
  const look=$id('osPvLook');if(look)look.hidden=true;
  setLook('paper');
  $id('osPreview')?.classList.remove('is-board');
  renderPreview();
 }
 /* できあがりの一覧（段組）は紙と同じ項目で描く。 */
 function paintPreviewList(){
  const ls=$id('osPvList');
  if(ls)ls.innerHTML=listHtml({items:(pv.items||[]).slice(0,30),keys:pv.opt?pv.opt.keys:null});
 }
 function setLook(v){
  board.look=v==='list'?'list':'paper';
  document.querySelectorAll('#osPvLookSeg [data-look]').forEach(b=>b.classList.toggle('is-on',b.dataset.look===board.look));
  const sc=$id('osPvScroll'),ls=$id('osPvList');
  if(sc)sc.hidden=board.look==='list';
  if(ls)ls.hidden=board.look!=='list';
  if(board.look==='list')paintPreviewList();
  else fitPreview();
 }
 function openColumnPanel(){
  if(!WL.listColumns||typeof WL.listColumns.open!=='function'){
   console.error('列の設定パネル(WL.listColumns.open)がありません');return;
  }
  const eq=activeEquipment;
  WL.listColumns.open({
   key:'opsheet',eyebrow:'操業データ表',
   title:()=>`載せる列の設定（操業データ表：${eq||'共通'}）`,
   lead:'紙に載せる列と、並び・幅・表示名・書式・読み替えを決めます。'
       +'<b>段組のときの段・位置・幅</b>は、プレビューの「② 配置を組み替える」の盤で決めます（§9.553・§9.575）。',
   target:()=>targetOf(eq),
   savedToast:'操業データ表の列を保存しました',
   savedNote:'この設備の紙に同じ形で出ます',
   keys:()=>allColumnKeys(),
   healed:()=>null,
   initialHidden:(keys,l)=>initialHidden(keys,l),
   rows:()=>(pv.items||[]).slice(0,40).map((x,i)=>rowView(x,i)),
   valueOf:(row,k)=>(row?row[k]:undefined),
   /* この紙のデータの列か（§9.489）。式を持っても計算列ではない（元の値を式で作り直す列）。 */
   isData:k=>!!columnOf(k),
   virtual:()=>({'#':{label:'#（行番号）',note:'その日の先頭からの通し番号です。'}}),
   joined:()=>new Set(),joinFrom:()=>'',
   origins:()=>['source','calc'],
   originOf:k=>(k==='#'?'calc':'source'),
   noteOf:k=>{const c=columnOf(k);return (c&&c.origin==='op')?'操業データ項目マスタの項目です。':''},
   currentWidthOf:k=>widthPxOf(k),
   /* 紙の割り付けは**みんなで同じ**(§9.259)。人ごとに列が違うと、同じ名前の
      紙を2人が刷って中身が違う、が起きる。個人設定は「表示する一覧表」だけ。 */
   features:{formula:true,preset:true,width:true,format:true,rule:true,sort:false,
             personalScope:false},
   afterApply:()=>renderPreview(),
   save:null,
  });
 }

 /* ---------- 入口 ----------
    `prepare()`＝この紙の材料（設備・ロットの情報の項目・操業データの項目）を揃えて、配置設定を読む。
    **紙を開かずに使う道**（測定実績の一覧の2段組・§9.553）も同じ材料と同じ答えを読む。 */
 async function prepare(o){
  const opt=o||{};
  activeEquipment=String(opt.equipment||'').trim();
  lotFields=opt.lotFields||[];
  /* 操業データの列は**項目マスタの並び**。マスタに無い鍵（項目名を変えた
     後の古い記録）も落とさず後ろへ足す——落とすと記録があるのに紙に出せない。 */
  const seen=new Set(),keys=[];
  (opt.opDefs||[]).forEach(d=>{const n=String((d&&d.name)||'').trim();
    if(n&&!seen.has(n)){seen.add(n);keys.push(n)}});
  (opt.items||[]).forEach(x=>Object.keys(x.opData||{}).forEach(n=>{
    if(n&&!seen.has(n)){seen.add(n);keys.push(n)}}));
  opKeys=keys;
  /* 配置設定は**描く前に読む**（読めなくても既定の並びで紙は出る）。 */
  await Promise.all([WL.columnLayout.load(targetOf(activeEquipment),{say:false}).catch(WL.quiet('列の設定を取れない（既定の並びで出す）')),
                     (WL.displayRules&&WL.displayRules.load)?WL.displayRules.load().catch(WL.quiet('表示ルールを取れない（読み替え無しで出す）')):Promise.resolve()]);
 }
 async function open(o){
  const opt=o||{};
  pv.items=(opt.items||[]).slice();pv.gap=opt.gap||'';pv.src=opt;pv.defsMissed=!!opt.defsMissed;
  pv.basis=opt.basis==='cal'?'cal':'work';
  pv.from=opt.from||'';pv.to=opt.to||'';
  pv.onClose=typeof opt.onClose==='function'?opt.onClose:null;
  const el=ensurePreview();
  await prepare(opt);
  el.hidden=false;
  paintOptions();
  paintTabs();
  renderPreview();
  if(opt.board)setTab('layout');
 }
 /* ---------- 画面の2段組の一覧（§9.553） ----------
    紙と**同じ答え**（`stackPlan`）を`WL.recordLayout.gridHtml()`で描く。**段組は必ず使う**
    （一覧で2段組を選んだ人に1行を返さない）。先頭と末尾（選ぶ印・操作）は呼ぶ側が渡す。 */
 function listHtml(o){
  const keys=o.keys||visibleColumnKeys();
  const p=stackPlan(keys,{paper:pref.paper,rows:'2',items:o.items,dense:pref.dense!==false});
  const rows=(o.items||[]).map((x,i)=>{
   const view=rowView(x,i);
   return {cls:o.rowCls?o.rowCls(x):'',attrs:o.rowAttrs?o.rowAttrs(x):'',lead:o.lead?o.lead(x,i):String(i+1),tail:o.tail?o.tail(x):'',
    cell:k=>{
     const raw=WL.cellFormat.rawOf(target(),view,k),c=columnOf(k);
     return {html:esc(cellText(k,raw,view)),cls:(c&&c.num)?'rcl-num':'',title:raw==null?'':String(raw)};
    }};
  });
  return WL.recordLayout.gridHtml({plan:p,head:k=>esc(labelOf(k)),title:k=>labelOf(k),
   leadHead:o.leadHead||'#',tailHead:o.tailHead||'',rows})
   +(p.overflow.length?`<p class="rcl-over">盤に入らない ${p.overflow.length}項目は出していません（${p.overflow.map(k=>esc(labelOf(k))).join('・')}）。</p>`:'');
 }
 window.addEventListener('resize',()=>{
  const box=$id('osPreview');
  if(box&&!box.hidden)fitPreview();
 });

 WL.opSheet={open,close:closePreview,buildPages,splitToSheets,pageHtml,printPages,
             paperSizes:()=>PAPER_SIZES.slice(),
             /* 刷るときの`@page`(§9.252)。**名前ではなく実寸mm**で頼んで
                いることを網が直に見られるようにしておく。 */
             pageRule:pageRuleFor,
             withMm,stackPlan,usesStack,prepare,listHtml,setTab,paperKeys,
             columnKeys:allColumnKeys,visibleColumnKeys,targetOf,lineOf,
             pref:()=>({...pref}),sheets:()=>pv.sheets.slice(),
             render:renderPreview};
})();
