/* measure-progress.js —— 測定進捗の集計・表示と、完了時の全項目確認。

   背景: 完了検証(activeRequiredControls)は「いま画面に描かれているグリッド」
   だけを見るため、入力内容(8種)や丈位置を切り替えずに完了すると、未測定の
   ままでも登録できてしまう。作業時間も検証に含まれていない（画面の案内文
   とは食い違っていた）。

   このファイルは DOM ではなく S.measure の中身から全項目・全丈位置を集計し、
     - 中央ペイン「入力内容」を状態付きチップに置換 (常時見える)
     - 操作レールに全体サマリ (完了ボタンの真上)
     - 完了時に未測定項目を提示して確認 (ブロックはしない)
   を行う。必要な測定項目は製品の材質・用途・規格で変わるため機械判定はせず、
   作業者が「対象外」を明示する方式とする。対象外にする操作のときだけ、同じ
   用途コードの過去実績(何件中何件で測定されているか)を確認として提示する。

   既存関数は置き換えず、updateValidationVisuals / persistAndTransition を
   ラップして呼び出す。 */
(function(){

/* 入力内容の並びは #measureType の選択肢と同順にする(画面と対応を取るため)。
   scope はデータの持ち方の違い:
     mother   = 母材(ロットに1つ … m.mother)
     piece    = 丈ごと(縦割りした丈 … m.product.rows)
                **2つの項目**（§9.391、利用者の指示）。どちらも測定器を
                使わない手入力だが、面（カード）は1枚ずつに分けた。
     length   = 丈位置(頭/尾)ごと × 条ごと (m.measurements[key][丈位置][条]) */
const ITEM_DEFS=[
 {name:WL.measureItem.MATERIAL, scope:'mother'},
 {name:WL.measureItem.PIECE,    scope:'piece'},
 /* 板厚と板幅は**枠の数がまるで違う**（板厚は丈ごとに3点・板幅は条ごと）。§9.138 で別々の項目にしたのは、合算だと
    どちらが残っているか読めなかったから。§9.607 で1つの項目へ戻したが、**進みは鍵ごとに別々**に数えて言う（`byKey`）。 */
 {name:WL.measureItem.DIM,scope:'length',keys:WL.measureItem.DIM_KEYS},
 {name:'ラテラルボー',   scope:'length',keys:['lateral']},
 {name:'バリ',          scope:'length',keys:['burr']},
 {name:'テレスコープ',   scope:'length',keys:['telescope']},
 {name:'巻ずれ',        scope:'length',keys:['offset']},
 {name:'フラットネス',   scope:'length',keys:['flatness']},
];
/* 母材パネルの入力欄(data-mother)。**マスタで外した欄は数えない**（§9.232）
   ——数えると「どう頑張っても埋まらない1件」が残る（§9.227 ③と同じ罠）。
   ここに並べてあるのは**まだマスタが読めていないとき**の受け皿で、
   §9.232より前の8欄と同じ（黙って0件にすると進捗が消える）。 */
const MOTHER_FIELDS_FALLBACK=['manual','fullLength','minCard','maxCard','front','rear','frontCard','rearCard'];
const motherFields=()=>((window.WL&&WL.opData&&WL.opData.motherKeys&&WL.opData.motherKeys())
                        ||MOTHER_FIELDS_FALLBACK);
/* 揃い/肉厚/長さ で1丈を「入力済み」とみなす項目。**定義は1箇所**
   （`measure-view.js`の`PRODUCT_FILLED_KEYS`）——2つ持つと、項目を
   足したときに片方だけ直った状態が作れる。§9.203で4桁の揃いコードを
   廃止したので、`alignmentCode`だけを見ると新しく入力した行が1件も
   数えられない（旧データのために残してある）。
   **読むのは呼ばれたとき**——読み込み順に依存しないようにする。 */
const productFilledKeys=()=>WL.measureView.PRODUCT_FILLED_KEYS;

const filled=v=>String(v??'').trim()!=='';

function measureScopeOf(m){
 if(!m)return{excluded:[]};
 m.settings=m.settings||{};
 const s=m.settings.measureScope;
 if(!s||!Array.isArray(s.excluded))m.settings.measureScope={excluded:[],decidedAt:'',decidedBy:''};
 /* 保存済みレコードの「対象外」は旧名(母材／揃い/肉厚/長さ)で入っている。
    項目名で照合するので、**読んだ時点で今の名前へ寄せる**(§9.160)。
    寄せないと、対象外にしたはずの項目が未測定として数え直される。 */
 const list=m.settings.measureScope.excluded;
 const healed=[...new Set(list.map(x=>WL.measureItem.normalize(x)))];
 if(healed.length!==list.length||healed.some((x,i)=>x!==list[i]))
  m.settings.measureScope.excluded=healed;
 return m.settings.measureScope;
}
function isExcluded(m,name){return measureScopeOf(m).excluded.includes(name)}

/* 条数・丈数・丈位置数。丈位置は updateLengthOptions と同じく「縦割数+1」
   (1(頭)…N(頭) と N(尾))。保存済みレコードにも同じ計算を使うため、DOMでは
   なく settings から読む。 */
function countsOf(m){
 const st=m.settings||{};
 const vertical=Math.max(1,Math.min(9,Number(st.verticalCount)||1));
 const horizontal=Math.max(1,Math.min(40,Number(st.horizontalCount)||1));
 return{vertical,horizontal,lengthSlots:Math.min(WL.base.LENGTH_SLOTS,vertical+1)};
}

/* 1項目分の進捗。perLength は丈位置ごとの充足数(length scope のみ)。 */
function itemProgress(m,def){
 const c=countsOf(m),out={name:def.name,filled:0,total:0,perLength:[],byKey:{}};
 if(def.scope==='mother'){
  /* 母材の欄だけ（§9.391）。**丈と合算しない**——面が分かれたので、
     合算すると「どちらが残っているか」がチップの数字から読めない。 */
  const mother=m.mother||{};
  const fields=motherFields();
  out.total=fields.length;
  out.filled=fields.filter(k=>filled(mother[k])).length;
 }else if(def.scope==='piece'){
  const rows=(m.product&&Array.isArray(m.product.rows))?m.product.rows:[];
  out.total=c.vertical;
  out.filled=Array.from({length:c.vertical},(_,i)=>rows[i])
   .filter(r=>productFilledKeys().some(k=>filled(r&&r[k]))).length;
 }else{
  const ms=m.measurements||{};
  for(let li=0;li<c.lengthSlots;li++){
   let f=0,t=0;
   def.keys.forEach(key=>{
    const row=(ms[key]&&ms[key][li])||[];
    /* 板厚は条ごとではなく長さごとに3枠(OS/CL/DS)。他は条数分。 */
    const n=key==='thickness'?3:c.horizontal;
    const bk=out.byKey[key]||(out.byKey[key]={filled:0,total:0});
    t+=n;bk.total+=n;
    for(let j=0;j<n;j++)if(filled(row[j])){f++;bk.filled++}
   });
   out.perLength.push({filled:f,total:t});
   out.filled+=f;out.total+=t;
  }
 }
 out.state=out.total===0?'done':out.filled===0?'todo':out.filled>=out.total?'done':'part';
 return out;
}

/* ---------- 設備ごとに使わない入力内容（§9.392、利用者の指示） ----------
   「測定画面の入力内容を、設備ごとに使う使わないと切り替えられるように
    してください」

   出どころは**設備マスタの`[無効入力内容]`**（`/api/measurement/context`が
   `measure_items_off`で返し、`S.measure.settings.measureItemsOff`が持つ）。
   保存するのは「**使わない**ほう」なので、**触っていない現場は1つも
   変わらない**（`[無効機能]`と同じ作法・§9.302）。

   **書いた値がある項目は伏せない。** 設備の設定を変えたあとに古い記録を
   開くと、入力済みの項目が画面から消えてしまう——見えないものは直せない
   （§9.107「0件は『無い』とは限らない」の裏返し）。伏せるのは
   「外してあり、かつこの記録にまだ1件も入っていない」ものだけ。

   **答えはここ1箇所**（§9.163）——選択肢（`#measureType`）も進捗のチップも、
   同じ`hiddenItems()`を読む。2箇所で判断すると、片方だけ消えた状態が作れる。 */
function hiddenItems(m){
 if(!m)return new Set();
 const off=(m.settings&&m.settings.measureItemsOff)||[];
 if(!off.length)return new Set();
 const set=new Set();
 ITEM_DEFS.forEach(def=>{
  if(off.indexOf(def.name)<0)return;
  let filled=0;
  try{filled=itemProgress(m,def).filled}catch(e){filled=0}
  if(!filled)set.add(def.name);
 });
 return set;
}

/* 全項目の進捗。excluded は集計から外す。 */
function progressOf(m){
 if(!m)return null;
 const excluded=new Set(measureScopeOf(m).excluded);
 const hidden=hiddenItems(m);
 const items=ITEM_DEFS.filter(def=>!hidden.has(def.name)).map(def=>{
  const p=itemProgress(m,def);
  p.excluded=excluded.has(def.name);
  if(p.excluded)p.state='skip';
  return p;
 });
 const active=items.filter(x=>!x.excluded);
 return{
  items,
  doneCount:active.filter(x=>x.state==='done').length,
  activeCount:active.length,
  unmeasured:active.filter(x=>x.state!=='done'),
 };
}
function measureProgress(){return progressOf(S.measure)}

/* ---------- 公差外の集計（§9.125） ----------
   **画面ではなくデータから数える。** `WL.measureView.updateValidationVisuals()`が見るのは
   いま描かれているグリッドだけなので、別の丈位置・別の項目にある公差外は
   完了を押すまで誰も気づけない（進捗を全項目から数えているのと同じ理由）。
   判定式は`judgeInput`と同じ——値があって数として読めて、公差の外なら1件。
   公差が引けない項目は**判定しない**（「公差が無い＝合格」ではないので、
   合格として数えない）。フラットネスは〇/△/×なので対象外。 */
const NG_DEFS=ITEM_DEFS.filter(d=>d.scope==='length'&&d.name!=='フラットネス');
function outOfToleranceOf(m){
 if(!m||typeof WL.measureInput.toleranceDetail!=='function')return null;
 const excluded=new Set(measureScopeOf(m).excluded),c=countsOf(m),items=[],unjudged=[];
 let total=0;
 NG_DEFS.forEach(def=>{
  if(excluded.has(def.name))return;
  const hits=[];let judged=false,filledAny=false;
  def.keys.forEach(key=>{
   const n=key==='thickness'?3:c.horizontal;
   /* **条の位置ごとに引く**（§9.616）。分割ロットは条ごとに子ロットの公差が違うので、位置0の1つで
      全部の条を数えると1条目の子ロットで判定してしまう。範囲は丈によらないので条ごとに1回だけ引く。
      **項目名も渡す**——渡さないと画面でいま選ばれている項目の公差が全項目に当たる。 */
   const ranges=Array.from({length:n},(_,j)=>{
    try{return WL.measureInput.toleranceRangeAt(key,j,def.name)}
    catch(e){WL.quiet.note('公差を引けない（範囲なしとして数える）',e);return null}
   });
   if(ranges.some(Boolean))judged=true;
   const rows=(m.measurements||{})[key]||[];
   for(let li=0;li<c.lengthSlots;li++){
    const row=rows[li]||[];
    for(let j=0;j<n;j++){
     const raw=String(row[j]??'').trim();
     if(raw==='')continue;
     filledAny=true;
     const range=ranges[j];
     if(!range)continue;
     const num=Number(raw);
     if(!Number.isFinite(num))continue;
     if(num<range[0]||num>range[1])hits.push({key,length:li,index:j,value:raw});
    }
   }
  });
  if(hits.length){items.push({name:def.name,hits});total+=hits.length}
  /* 公差そのものが無い項目（バリ・テレスコープ・巻ずれ等。マスタに
     プラス・マイナスが登録されていない）は**「合格」に混ぜない**。
     値の件数ではなく項目名で言う——件数だと測るたびに増えて読まれなくなる。 */
  if(filledAny&&!judged)unjudged.push(def.name);
 });
 return{total,items,unjudged};
}

/* ---------- 表示 ---------- */

const STATE_LABEL={done:'済',part:'一部',todo:'未',skip:'対象外'};

/* 1枚のチップ。**中身の説明（`DETAIL`）を持つ項目だけ2行**にする（§9.396）
   ——条の7つは名前がそのまま量なので、書くと「条1〜9」を繰り返すだけになる。 */
function chipHtml(x,current){
 const cls=['type-chip','type-chip--'+x.state];
 if(x.name===current)cls.push('is-current');
 /* 鍵が2つ（板厚・板幅）なら数は2行目に鍵ごと（合算しない・§9.607）。 */
 const DIM_WORD={thickness:'板厚',width:'板幅'},ks=Object.keys(x.byKey||{}),split=ks.length>1;
 const st=x.excluded?'対象外':x.state==='done'?'済':split?'':`${x.filled}/${x.total}`;
 const unit=WL.measureItem.unitOf(x.name);
 const detail=split&&!x.excluded&&x.state!=='done'?ks.map(k=>`${DIM_WORD[k]||k} ${x.byKey[k].filled}/${x.byKey[k].total}`).join('・')
  :WL.measureItem.detailOf(x.name);
 const title=x.excluded
  ?`${x.name}: 対象外に設定しています。右クリックで対象に戻します`
  :`${x.name}（${unit}）: ${x.filled}/${x.total} 入力済み。右クリックで対象外にします`;
 const name=`<span class="type-chip-name">${esc(x.name)}</span><span class="type-chip-state">${esc(st)}</span>`;
 const body=detail
  ?`<span class="tc-top">${name}</span><span class="tc-sub">${esc(detail)}</span>`
  :name;
 if(detail)cls.push('type-chip--two');
 return `<button type="button" class="${cls.join(' ')}" data-type-chip="${esc(x.name)}" title="${esc(title)}">${body}</button>`;
}

/* 入力内容の並びは**3層**（§9.396）: 左のラベル列＝群（もの: 母材／製品）、
   右の小見出し＝単位（分け方: コイル1本ごと／丈ごと／丈位置 × 条ごと）、
   その下が量のボタン。**顔ぶれと並びは`WL.measureItem.GROUPS`の1箇所**が持つ
   ——ここで並べ直さない（2箇所に持つと、項目を足したとき片方だけ直る）。
   設備で伏せた項目（`hiddenItems`）が群ごと消えたら、**その小見出しも出さない**
   ——見出しだけが残ると「押せるものが無い行」ができる。 */
function chipsHtml(p){
 const current=WL.measureItem.normalize($('#measureType')?.value||'');
 const by=Object.create(null);p.items.forEach(x=>{by[x.name]=x});
 const parts=[];
 WL.measureItem.GROUPS.forEach(g=>{
  const units=g.units
   .map(u=>({unit:u.unit,items:u.items.map(n=>by[n]).filter(Boolean)}))
   .filter(u=>u.items.length);
  if(!units.length)return;
  /* いま開いている面がこの群の中にあるか。**選択中のチップの枠とは別の印**
     ——枠は1枚を指し、この縦線は「どの層に居るか」を言う。 */
  const here=units.some(u=>u.items.some(x=>x.name===current));
  if(parts.length)parts.push('<hr class="mt-sep">');
  parts.push(`<div class="mt-k${here?' is-here':''}"><b>${esc(g.group)}</b></div>`);
  parts.push('<div class="mt-v">'+units.map(u=>
    `<div class="mt-ug"><div class="mt-unit"><b>${esc(u.unit)}</b><i></i></div>`
    +u.items.map(x=>chipHtml(x,current)).join('')+'</div>').join('')+'</div>');
 });
 return `<div class="mt-rail">${parts.join('')}</div>`;
}

/* ヘッダーのミニ進捗バーは**廃止した**（§9.147、利用者の指示「役に立って
   いないので削除」）。割合しか言わないバーで、正確な数は段ナビ（`1/9 項目`）
   と③の完了前の確認が持っている——**同じことを別の表現でもう一度言うだけ**
   で、しかも粗い方が上に居た。`headProgressHtml()`も残さない（使われない
   組み立てが残ると、次に読む人が「どこかで使っているはず」と探す）。 */
function refreshMeasureProgress(){
 const m=S.measure;if(!m)return;
 const chipBox=$('#measureTypeChips'),select=$('#measureType');
 const p=progressOf(m);if(!p)return;
 if(chipBox&&select){
  chipBox.innerHTML=chipsHtml(p);
  chipBox.hidden=false;
  /* 元の<select>は display:none にせず、視覚的にだけ隠して操作可能なまま
     残す。キーボード操作・支援技術・既存の自動テストが #measureType を
     そのまま扱えるようにするため(display:none にすると操作できなくなる)。 */
  select.classList.add('visually-hidden-control');
  select.closest('label')?.classList.add('major-list--chips');
 }
 /* 操作レールの進捗ブロックは廃止した（§9.129）。同じ数字がヘッダー・
    段ナビ・ここの3箇所に出ており、③には完了前の確認表、②には丈位置
    くらべができて、レール側が担っていたものはすべて別の場所にある。
    `railHtml()`は残さない——使われない組み立てが残ると、次に読む人が
    「どこかで使っているはず」と探すことになる。 */
}

/* ---------- 対象外の切替 ---------- */

/* 同じ用途コードで完了済みのデータのうち、その項目が測定されている割合。
   必要な測定項目は材質・用途・規格で変わるため機械判定はしないが、対象外に
   しようとしたときだけ実績を示して確認する。 */
async function pastUsage(itemName){
 const m=S.measure,code=String(m?.basic?.purposeCode||'').trim();
 if(!code||typeof WL.records.reliableAll!=='function')return null;
 let all;
 try{all=await WL.records.reliableAll()}catch(e){return{unread:e?.message||String(e)}}
 const def=ITEM_DEFS.find(d=>d.name===itemName);if(!def)return null;
 const peers=all.filter(x=>x&&x.status==='完了'&&x.id!==m.id&&String(x.basic?.purposeCode||'').trim()===code);
 if(!peers.length)return null;
 const measured=peers.filter(x=>{
  try{return itemProgress(x,def).filled>0}catch(e){return false}
 }).length;
 return{code,total:peers.length,measured,pct:Math.round(measured/peers.length*100)};
}

async function toggleExcluded(name){
 const m=S.measure;if(!m)return;
 const sc=measureScopeOf(m),at=sc.excluded.indexOf(name);
 if(at>=0){
  sc.excluded.splice(at,1);
 }else{
  const p=itemProgress(m,ITEM_DEFS.find(d=>d.name===name));
  if(p.filled>0){
   showToast?.('対象外にできません',`「${name}」は既に ${p.filled}件 入力されています。入力を消してから対象外にしてください。`,5000);
   return;
  }
  const usage=await pastUsage(name);
  const lines=[`「${name}」を対象外にします。`,''];
  if(usage?.unread)lines.push(`この端末の記録を読めないため、過去の実績を確かめられません（${usage.unread}）。`,'');
  else if(usage)lines.push(`用途コード ${usage.code} の完了データ ${usage.total}件のうち、`
   +`${usage.measured}件(${usage.pct}%)でこの項目が測定されています。`,'');
  else lines.push('同じ用途コードの完了データがまだ無いため、過去の実績は表示できません。','');
  lines.push('対象外にすると、完了時の未測定の確認から外れます。','','よろしいですか？');
  if(!await confirmModal({message:lines.join('\n'),confirmLabel:'対象外にする'}))return;
  sc.excluded.push(name);
 }
 sc.decidedAt=new Date().toISOString();sc.decidedBy='manual';
 if(typeof markDirty==='function')markDirty();
 refreshMeasureProgress();
}

/* ---------- 結線 ---------- */

document.addEventListener('click',e=>{
 const chip=e.target.closest?.('[data-type-chip]');if(!chip)return;
 e.preventDefault();
 const select=$('#measureType');if(!select)return;
 select.value=chip.dataset.typeChip;
 select.dispatchEvent(new Event('change',{bubbles:true}));
 refreshMeasureProgress();
});
document.addEventListener('contextmenu',e=>{
 const chip=e.target.closest?.('[data-type-chip]');if(!chip)return;
 e.preventDefault();
 toggleExcluded(chip.dataset.typeChip);
});

/* 入力・描画のたびに呼ばれる updateValidationVisuals に相乗りして更新する。 */
WL.measureHooks.on('afterValidation',()=>{try{refreshMeasureProgress()}catch(e){console.warn('measure progress refresh failed',e)}});

/* 完了時、全項目・全丈位置と作業時間をまとめて確認する。必要な測定項目は
   製品によって変わるため、ここでブロックはせず「意図的に飛ばすのか」を
   確認して続行できるようにする。 */
function completionReview(){
 const m=S.measure;if(!m)return null;
 const p=progressOf(m);if(!p)return null;
 const notes=[];
 /* **公差外もここへ入れる**（§9.319、利用者の指示「測定値のエラーでNGが
    あっても測定は完了できるようにしてください」）。以前は公差外だけが別扱いで
    **完了そのものを断って**いた。止めないと決めた以上、確認は**この1つの
    ダイアログ**に集める——未入力とNGで2回聞くのは、2回とも読まれなくなる
    （§5「危ない操作は確認する」は、確認を増やせという意味ではない）。
    数えるのは`outOfToleranceOf()`の1箇所（§9.163。③確認のカードと同じ数）。 */
 let ng=null;try{ng=outOfToleranceOf(m)}catch(e){WL.quiet.note('公差外を数えられない（件数を出さないだけ）',e)}
 if(ng&&ng.total){
  ng.items.forEach(x=>{
   const w=(window.WL&&WL.measureItem&&WL.measureItem.limitWord)?WL.measureItem.limitWord(x.name):'公差';
   notes.push(`・${x.name} ${w}外 ${x.hits.length}件`);
  });
 }
 p.unmeasured.forEach(x=>{
  notes.push(`・${x.name}（${x.state==='todo'?'未入力':`${x.filled}/${x.total} 入力`}）`);
 });
 const wt=m.workTime||{};
 if(!wt.startAt||!wt.endAt)notes.push(`・作業時間（${!wt.startAt&&!wt.endAt?'開始・終了とも未記録':!wt.startAt?'開始が未記録':'終了が未記録'}）`);
 return{progress:p,notes,ngTotal:(ng&&ng.total)||0};
}
/* 完了前の確認は関門（gate）で。false を返すと保存しない（§9.352）。 */
WL.measureHooks.gate('persistAndTransition',async status=>{
  if(status==='完了'){
   /* **オペレータ/検査員の未選択だけは records-store 側で止まる**（§9.319）。
      確認を出してから止めると二度手間になるので、その場合は聞かずに委ねる。
      **公差外はもう止まらない**ので、ここで一緒に確認する。 */
   try{
    const v=WL.measureView.updateValidationVisuals();
    const identity=v.missing.filter(x=>x.el&&(x.el.id==='operator'||x.el.id==='inspector'));
    if(identity.length)return;  // records-store 側で止まるので、ここでは聞かない（次へ）
   }catch(e){console.warn('completion precheck failed',e)}
   let review=null;
   try{review=completionReview()}catch(e){console.warn('completion review failed',e)}
   if(review&&review.notes.length){
    const skipped=review.progress.items.filter(x=>x.excluded).map(x=>x.name);
    /* **見出しは事実に合わせる**（§CLAUDE 6）。公差外があるのに「測定して
       いない項目があります」とだけ出すと、画面が別のことを言うことになる。 */
    const head=review.ngTotal
     ?`公差・基準の外に出ている測定値が ${review.ngTotal}件 あります。`
     :'測定していない項目があります。';
    const text=[head,'',...review.notes,'',
     skipped.length?`対象外に設定した項目: ${skipped.join('、')}`:'',
     review.ngTotal?'このまま完了として登録しますか？（公差外・基準外があったことは記録に残ります）'
                   :'このまま完了として登録しますか？'].filter(x=>x!=='').join('\n');
    const ok=await confirmModal({message:text,confirmLabel:'完了として登録する'});
    if(!ok)return false;  // 断る
   }
  }
});

/* 新しく公開するものは名前空間へ入れる（素の`window.*`は上限固定）。 */
WL.measureReview={
 progress:()=>progressOf(S.measure),
 outOfTolerance:()=>outOfToleranceOf(S.measure),
 review:completionReview,
};

window.measureProgress=measureProgress;
window.refreshMeasureProgress=refreshMeasureProgress;
window.measureCompletionReview=completionReview;
window.toggleMeasureExcluded=toggleExcluded;
window.measureItemNames=()=>ITEM_DEFS.map(d=>d.name);
/* 設備で伏せる入力内容（§9.392）。選択肢を作る側（`measure-view.js`）も
   これを読む。 */
WL.measureReview.hiddenItems=m=>hiddenItems(m===undefined?S.measure:m);

})();
