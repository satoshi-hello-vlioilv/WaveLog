/* records-store.js: 端末内保存(IndexedDB+localStorageミラー)・保存/完了遷移・
   編集中/完了データ一覧・参照データ(コンテキスト)取得・使用設備/設備マスタ設定。
   **このファイルは閉じている**（§9.359・REVIEW 3-17）——外へ出す面は末尾の
   `WL.records`。 */
(function(){
"use strict";
/* **デモモードの記録は通常の記録と別の入れ物へ入れる**（§9.765）。デモは実データの写しで動くので、ロット番号（＝記録のID）が実運用と同じになる。
   同じ入れ物だと、デモで測った記録が通常へ戻ったあと「共有に無い・手元のほうが新しい」と読まれて実運用の共有を上書きする。
   印はサーバーが画面の骨組みへ埋める（`window.__wlDemo`・起動時の印）。入切は開き直しとひと続きなので、1つの画面のあいだは変わらない。 */
const DEMO_SFX=window.__wlDemo===true?'-demo':'';
const DB='MeasurementLocal'+DEMO_SFX,STORE='lots';function idb(){return new Promise((ok,no)=>{const r=indexedDB.open(DB,1);r.onupgradeneeded=()=>r.result.createObjectStore(STORE,{keyPath:'id'});r.onsuccess=()=>ok(r.result);r.onerror=()=>no(r.error)})}async function idbGet(id){const d=await idb();return new Promise((o,n)=>{const r=d.transaction(STORE).objectStore(STORE).get(id);r.onsuccess=()=>o(r.result);r.onerror=()=>n(r.error)})}async function idbPut(v){const d=await idb();return new Promise((o,n)=>{const r=d.transaction(STORE,'readwrite').objectStore(STORE).put(v);r.onsuccess=()=>o();r.onerror=()=>n(r.error)})}async function idbDelete(id){const d=await idb();return new Promise((o,n)=>{const r=d.transaction(STORE,'readwrite').objectStore(STORE).delete(id);r.onsuccess=()=>o();r.onerror=()=>n(r.error)})}
/* 端末内の保存容量（§9.129）。**普段は出さない。**「0.0MB / 上限目安 0.8GB」は
   測定中ずっと出ていても打つ手が無く、主要動線の面積を取るだけだった。
   保存できなくなる恐れが出たとき——半分を超えたとき——だけ言う
   （「できないことは、できないと書く」のは、実際にできなくなる側の話）。 */
const QUOTA_WARN_RATIO=0.5;
async function showQuota(){
 const el=$('#quota');if(!el)return;
 if(!navigator.storage?.estimate){el.hidden=true;el.textContent='';return}
 const q=await navigator.storage.estimate();
 const used=q.usage||0,cap=q.quota||0;
 if(!cap||used/cap<QUOTA_WARN_RATIO){el.hidden=true;el.textContent='';return}
 el.hidden=false;
 /* **見出しは1行に収める**（§9.234 ③）ので、本文は短く・数字は`title`へ。
    「出どころ・単位」（§CLAUDE 6）は`title`で残す。 */
 el.textContent='保存容量ひっ迫';
 el.title=`端末内の保存容量が残り少なくなっています（使用 ${(used/1048576).toFixed(1)}MB / 目安 ${(cap/1073741824).toFixed(1)}GB）`;
}
async function idbAll(){const d=await idb();return new Promise((o,n)=>{const r=d.transaction(STORE).objectStore(STORE).getAll();r.onsuccess=()=>o(r.result||[]);r.onerror=()=>n(r.error)})}
/* IndexedDB障害時もlocalStorageミラーで読み書きを継続する二重化層。 */
const MIRROR_KEY='MeasurementLocalMirrorV31'+DEMO_SFX;
function mirrorRead(){try{return JSON.parse(localStorage.getItem(MIRROR_KEY)||'{}')}catch(e){console.warn('mirror read failed',e);return {}}}
function mirrorWrite(record){const all=mirrorRead();all[record.id]=record;localStorage.setItem(MIRROR_KEY,JSON.stringify(all))}
function mirrorDelete(id){const all=mirrorRead();delete all[id];localStorage.setItem(MIRROR_KEY,JSON.stringify(all))}
/* 丸ごと持ち替えられる（§9.352 の `own`）。閉じたので外から関数を差し替える
   ことはできない——**持ち替えの口は登録表の1箇所**にする。網が「読み出しを
   種データに差し替える」「書き込みを遅らせる」を作るために要る。 */
async function reliableAll(){
 const own=WL.measureHooks.owner('reliableAll');
 return own?own():reliableAllCore();
}
async function reliablePut(record){
 const own=WL.measureHooks.owner('reliablePut');
 return own?own(record):reliablePutCore(record);
}
/* ---------- この端末の記録を読む1か所（§9.859） ----------
   置き場は3つ: 本体（IndexedDB）・写し（localStorage。およそ5MBで、いっぱいになると新しい記録が入らない）・端末の控え（この PC のファイル）。
   ふだんは本体と写しの**新しいほう**（本体への書込だけ失敗すると、本体に古い版が残る）。**本体を読めないときは写しだけを全部と思わず**、
   端末の控えで補う——前は「無い」と答えていて、測定を開くと同じIDの空の記録で上書きしていた。控えも読めなければ、無いとせず断る。 */
const LOCAL_RETRY_MS=200;
const recordStamp=x=>String(x?.updatedAt||'');
const newerRecord=(a,b)=>a&&(!b||recordStamp(a)>=recordStamp(b))?a:b;
let localReadErr='';
const spareRecords=new Map();   // 本体を読めないあいだに、控えから取った中身（読むたびに運び直さない）
/* 本体を読む。1回だけ間をあけて聞き直し、だめなら`null`（最初の1回だけ知らせる）。 */
async function fromIdb(read){
 try{
  const got=await read().catch(async e=>{if(localReadErr)throw e;await new Promise(ok=>setTimeout(ok,LOCAL_RETRY_MS));return read()});
  localReadErr='';spareRecords.clear();return{got};
 }catch(e){
  if(!localReadErr)showToast('ブラウザの保存領域を読めません','測定データは、この PC の控えから出しています。アプリを開き直しても続くときは、「ログ・診断」から報告してください。',9000);
  localReadErr=e&&e.message||String(e);WL.quiet.note('IndexedDBを読めない（写しと端末の控えで続ける）',e);return null;
 }
}
/* 端末の控えと見比べる（決まりは1つ）: 控えのほうが新しい記録と、控えで消した記録。 */
function compareSpare(remote,local){
 const want=[],gone=[];
 for(const r of remote){
  const mine=local.get(r.id),at=recordStamp(mine);
  if(r.deletedAt){if(mine&&at<=r.deletedAt)gone.push(r.id)}
  else if(!mine||r.updatedAt>at)want.push(r.id);
 }
 return{want,gone};
}
/* 写し（`local`）を端末の控えで補う。`only`＝1件だけ。 */
async function fillFromSpare(local,only){
 let remote=null,why=localReadErr;
 try{remote=await WL.terminalStore?.index?.()}catch(e){why+='・'+(e&&e.message||e)}
 if(!remote)throw Error(`この端末の測定データを読めません。アプリを開き直してください（${why}）`);
 for(const [id,x] of spareRecords)local.set(id,newerRecord(local.get(id),x));
 const {want,gone}=compareSpare(only?remote.filter(r=>r.id===only):remote,local);
 gone.forEach(id=>local.delete(id));
 for(const item of await WL.terminalStore.records(want))if(item.record){spareRecords.set(item.id,item.record);local.set(item.id,item.record)}
 return local;
}
async function reliableAllCore(){
 await terminalSettled();
 const merged=new Map(Object.entries(mirrorRead())),main=await fromIdb(idbAll);
 if(main)main.got.forEach(x=>merged.set(x.id,newerRecord(x,merged.get(x.id))));
 else await fillFromSpare(merged);
 return [...merged.values()].map(WL.measureView.ensureMeasureShape);
}
async function reliableGet(id){
 await terminalSettled();
 const copy=mirrorRead()[id],main=await fromIdb(()=>idbGet(id));
 const x=main?newerRecord(main.got,copy):(await fillFromSpare(new Map(copy?[[id,copy]]:[]),id)).get(id);
 return x?WL.measureView.ensureMeasureShape(x):null;
}
async function reliablePutCore(record){
 discarded.delete(record.id);
 let idbOK=false,mirrorOK=false;
 try{await idbPut(record);idbOK=true}catch(e){console.error('IndexedDB save failed',e)}
 try{mirrorWrite(record);mirrorOK=true}catch(e){console.error('mirror save failed',e)}
 if(!idbOK&&!mirrorOK)throw Error('端末内保存に失敗しました。ブラウザーの保存領域を確認してください。');
 /* 端末の控えへも書く（§9.545）。**待たない**——届かなくても、次に開いたときの
    突き合わせ（`reconcileTerminal()`）が手元の新しいほうを送り直す。 */
 WL.terminalStore?.putRecords([record])?.catch(WL.quiet('端末の控えへ書けない（次に開いたとき送り直す）'));
 return{idbOK,mirrorOK};
}
/* ---------- 端末の控えとの突き合わせ（§9.545） ----------
   ブラウザの保存領域はオリジン・ブラウザごとに別なので、ブラウザ版とデスクトップ版は
   互いの記録を見られない。開いたときに1回、端末の控え（手元のファイル）と記録IDごとに
   突き合わせ、**更新時刻（`updatedAt`）の新しいほう**を採る。
    ・控えのほうが新しい／手元に無い → 手元へ入れる（控えへは送り返さない）
    ・手元のほうが新しい／控えに無い → 控えへ送る（控えへ書けなかった保存の取り戻しも兼ねる）
    ・控えに「消した」印があり、手元の記録がそれより古い → 手元から消す
      （**共有のバックアップは消さない**——消したもう一方の窓が済ませている）
   一覧・1件の読み出しはこれが済むまで待つ（済む前に出すと、あとから記録が増えて見える）。 */
const TERMINAL_WAIT_MS=4000;
const TERMINAL_PUSH_CHUNK=10;
let terminalPromise=null;
async function reconcileTerminal(){
 if(!WL.terminalStore?.enabled())return{skipped:true};
 const remote=await WL.terminalStore.index();
 if(!remote)return{skipped:true};
 const local=new Map(Object.entries(mirrorRead()));
 try{(await idbAll()).forEach(x=>local.set(x.id,newerRecord(x,local.get(x.id))))}catch(e){WL.quiet.note('IndexedDBを読めない（写しで突き合わせる）',e)}
 const out={pulled:0,pushed:0,removed:0};
 const {want,gone}=compareSpare(remote,local);
 for(const id of gone){
  try{await idbDelete(id)}catch(e){WL.quiet.note('IndexedDBから消せない（写しからは消す）',e)}
  try{mirrorDelete(id)}catch(e){WL.quiet.note('写しから消せない（次に開いたとき再び消す）',e)}
  local.delete(id);out.removed++;
 }
 for(const item of await WL.terminalStore.records(want)){
  if(!item.record)continue;
  try{await idbPut(item.record)}catch(e){WL.quiet.note('IndexedDBへ入れられない（写しへは入れる）',e)}
  try{mirrorWrite(item.record)}catch(e){WL.quiet.note('写しへ入れられない',e)}
  local.set(item.id,item.record);out.pulled++;
 }
 const byId=new Map(remote.map(r=>[r.id,r]));
 const push=[...local.values()].filter(m=>{
  const r=byId.get(m.id),at=String(m.updatedAt||'');
  return !r||(r.deletedAt?at>r.deletedAt:at>r.updatedAt);
 });
 for(let i=0;i<push.length;i+=TERMINAL_PUSH_CHUNK){
  await WL.terminalStore.putRecords(push.slice(i,i+TERMINAL_PUSH_CHUNK));
  out.pushed+=Math.min(TERMINAL_PUSH_CHUNK,push.length-i);
 }
 return out;
}
/* 突き合わせが済むのを待つ（時間で見切る——控えが遅くても画面は止めない）。 */
function terminalSettled(){
 if(!terminalPromise)return Promise.resolve();
 return Promise.race([terminalPromise,new Promise(ok=>setTimeout(ok,TERMINAL_WAIT_MS))]);
}
terminalPromise=reconcileTerminal().catch(e=>{
 console.warn('端末の控えと突き合わせられませんでした（ブラウザの保存領域だけで続けます）',e);
 return{error:String(e&&e.message||e)};
});
/* 端末内データの削除。**バックアップ(records.sqlite3)からも必ず消す**。
   以前は端末内(IndexedDB+ミラー)だけを消していたため、バックアップに行が
   残り続けた。作業スケジュールの実績突合はバックアップを見るので、
   「データ一覧には何も無いのに、スケジュールには作業中(開始だけで終了が
   無い)が並ぶ」という食い違いが起きていた(§9.52)。
   サーバーへ届かなかった分は端末に控えて次回まとめて消す(削除は端末側で
   既に済んでおり、ここで失敗を握りつぶすと残骸が永久に残るため)。 */
const PENDING_BACKUP_DELETE_KEY='WaveLogPendingBackupDeleteV1'+DEMO_SFX;
function pendingBackupDeletes(){
 try{const v=JSON.parse(localStorage.getItem(PENDING_BACKUP_DELETE_KEY)||'[]');return (Array.isArray(v)?v:[]).map(x=>typeof x==='string'?{id:x,at:''}:x)}
 catch(e){return []}
}
function setPendingBackupDeletes(list){
 const byId=new Map(list.map(x=>[x.id,x]));
 try{localStorage.setItem(PENDING_BACKUP_DELETE_KEY,JSON.stringify([...byId.values()].slice(0,500)))}
 catch(e){WL.quiet.note('保存できなくても削除自体は続ける',e)}
}
/* バックアップの行を消す。→ `done`（消えた）／`later`（届かない・消し切れたと言えない＝控えて後で消し直す）／
   `denied`（権限不足・不正な要求。何度試しても変わらないので控えない）。`at`は消した時刻: **消し直しのときだけ**渡し、
   それより新しい行は消さない——記録IDはロットから決まるので、同じロットを測り直した記録が同じIDを持つ（§9.846）。 */
async function deleteBackupRows(ids,at='',blanks={}){
 const list=[...new Set((ids||[]).filter(Boolean))];
 if(!list.length)return{state:'done',why:''};
 try{
  await api('/api/measurement/backup/delete',{method:'POST',headers:{'Content-Type':'application/json'},
   body:JSON.stringify({ids:list,...(at?{notAfter:at}:{}),blanks})});
  return{state:'done',why:''};
 }catch(e){
  const why=String(e?.message||e);
  if(e&&e.status>=400&&e.status<500){
   console.warn('バックアップを削除できません(再試行しても変わらないため控えません)',e.status,why);
   return{state:'denied',why};
  }
  console.warn('バックアップの削除に失敗(次回まとめて再試行します)',e);
  const when=at||new Date().toISOString();
  setPendingBackupDeletes([...pendingBackupDeletes(),...list.map(id=>({id,at:when}))]);
  return{state:'later',why};
 }
}
/* 前回消せなかったバックアップ行を消す。起動時・データ一覧を開いたとき・未送信の送り直しと同じ回に走る。 */
async function flushPendingBackupDeletes(){
 const all=pendingBackupDeletes();
 if(!all.length)return;
 for(const at of new Set(all.map(x=>x.at))){
  let ids=all.filter(x=>x.at===at).map(x=>x.id);
  /* 前の版の控えは時刻を持たない。この端末に在る記録は測り直した物なので消さない。 */
  if(!at){const here=await Promise.all(ids.map(id=>reliableGet(id).catch(()=>null)));ids=ids.filter((_,i)=>!here[i])}
  /* 片付いてから控えを外す（往復の途中で窓が閉じても、控えごと失わない）。 */
  if((await deleteBackupRows(ids,at)).state!=='later')setPendingBackupDeletes(pendingBackupDeletes().filter(x=>x.at!==at));
 }
}
/* 「あとで消す」と言う字の1箇所。 */
function sayDeleteLater(){
 showToast('この端末からは消しました','保存先（共有の置き場）を確かめられないので、つながったら自動で消します。それまで、作業スケジュールやほかのPCの一覧に残ることがあります。',9000);
}
window.flushPendingBackupDeletes=flushPendingBackupDeletes;
/* この画面で消した記録（§9.873）。送っている途中だった分を、送り終えてから書き戻さないために覚える。測り直して保存したら外す。 */
const discarded=new Set();
/* この PC からだけ消す（共有は触らない）。端末の控えにも「消した」印を残す（§9.545）——もう一方の窓から記録が戻らないように。
   `at`＝消した時刻（省くといま）。 */
async function forgetLocal(id,at){
 try{await idbDelete(id)}catch(e){console.warn(e)}
 try{mirrorDelete(id)}catch(e){console.warn(e)}
 WL.terminalStore?.deleteRecords([id],at)?.catch(WL.quiet('端末の控えへ消した印を残せない（次に開いたとき、控えの記録が戻ることがある）'));
}
async function reliableDelete(id){
 discarded.add(id);
 /* 何も入っていない版は、戻す物が無いので中身を控えに残さない（§9.881）。その後に別の PC が書いた版なら、サーバーが中身を残す。 */
 const m=await reliableGet(id).catch(WL.quiet('この端末の記録を読めない（中身は控えに残す）'));
 await forgetLocal(id);
 const gone=await deleteBackupRows([id],'',m&&!hasInput(m)?{[id]:recordStamp(m)}:{});
 if(gone.state==='later')sayDeleteLater();
 // 実績が消えたのでスケジュールの予定キャッシュも捨てる(次に開いたときに
 // 作業中の表示が残らないようにする)。
 if(typeof window.invalidateSchedulePlanCache==='function')window.invalidateSchedulePlanCache();
 return gone;
}
/* ---------- 「選べる候補」だけを当てる（§9.229 ④、利用者の指示
      「操業データの選択肢の部分のマスタを変えても、連動してくれていません」）
   ----------
   控え（`m.snapshot.context`）には**性質の違う2種類**が同居している:
     ・その時の**ロットの事実**（公差・品質情報・取引先・コース）
       …測ったときの値なので**凍らせるのが正しい**
     ・**マスタの設定**（オペレータ・機器・内径・スプール・バリ揃え・
       コイル止め・最大条数・設備区分）…**今のマスタが正しい**
   以前は再開時に控えを丸ごと当てていたので、記録を1件作ったあとは
   **選択肢マスタを何度直しても、その記録では永久に古い候補のまま**だった
   （実機で「マスタは変わっているのに連動しない」と報告）。ここを分けて、
   再開のときは候補だけ取り直す。**取れなければ控えのまま**——オフラインでも
   開けることが最優先（控えを持っている理由そのもの）。 */
function applyContextChoices(x){
 const m=S.measure;if(!m||!x)return;
 /* **選択肢を並べる前に使用回数を渡す**(§9.133)。順序が逆だと、最初の
    1回だけマスタ順のまま出て、次に開いたときから並びが変わる。 */
 WL.choiceUsage.set(x.choice_usage);
 /* **記録済みの値は候補から落とさない**。`optionFill`は候補に無い現在値を
    黙って捨てるので（§9.204）、取り直した候補にその人・その機器がもう
    居ないと、**記録が空になる**。足してから渡す（内径と同じ扱い）。 */
 const keep=(list,cur)=>{
  const out=[...(list||[])];
  const v=String(cur==null?'':cur).trim();
  if(v&&!WL.optionBlank(v)&&!out.includes(v))out.push(v);
  return out;
 };
 /* **いま画面に入っている値を落とさない**（§9.286 ⑤、利用者の指示）。
    `applyInitials()`（マスタの`[初期値]`）は**組み込みの欄では画面へ入れる
    だけで`settings`へ書かない**約束（§9.229 ③。保存は`WL.measureView.collect()`が`#<キー>`
    から拾う）なので、`settings`だけを見て候補を作り直すと**入れたばかりの
    初期値が消える**——これが「マスタで初期値を決めても効かない」の正体で、
    `-`を値として持っていたことと合わせて2つで一組の原因だった。
    記録された値があればそちらが勝つ（順番が決まっている・§9.204と同じ）。 */
 const now=id=>{const el=document.getElementById(id);return el?String(el.value||''):''};
 const cur=(id,v)=>{const s=String(v==null?'':v).trim();return WL.optionBlank(s)?now(id):s};
 const fill=(id,list,v)=>{const c=cur(id,v);WL.base.optionFill(id,keep(list,c),c)};
 fill('operator',x.operators,m.settings.operator);
 fill('inspector',x.inspectors||x.operators,m.settings.inspector);
 fill('thicknessGauge',x.thickness_gauges,m.settings.thicknessGauge);
 fill('widthGauge',x.width_gauges,m.settings.widthGauge);
 /* 内径は**仕掛由来のプリセット**(§9.204)が入りうる。 */
 fill('innerDiameter',x.inner_diameters,m.settings.innerDiameter);
 fill('spool',x.spools,m.settings.spool);
 if(WL.innerDiameter)WL.innerDiameter.refresh();
 /* バリ揃え・コイル止めはマスタ化前まで画面へ直接書かれていた選択肢なので、
    マスタが空(未作成・全件無効化)でも選べる値が消えないよう既定を持つ。
    先頭の'-'は付けない——「指定なし」が既にその意味の選択肢のため。 */
 WL.optionList('burr',x.burr_types?.length?x.burr_types:['上バリ揃え','下バリ揃え','指定なし'],m.settings.burr);
 WL.optionList('coilStop',x.coil_stops?.length?x.coil_stops:['内巻両面テープ','指定なし'],m.settings.coilStop);
 /* この設備で割れる最大条数(設備マスタ)。横割数の入力上限と条割の上限確認に
    使う。取得できない場合は触らない(既定=構造上の上限40で動く)。 */
 if(Number.isFinite(Number(x.max_strips))&&Number(x.max_strips)>=1){
  m.settings.maxStrips=Math.min(40,Math.round(Number(x.max_strips)));
  if(typeof WL.measureView.applyMaxStripsToInputs==='function')WL.measureView.applyMaxStripsToInputs();
 }
 /* 設備の区分(コイル／板)。板丈の公差は板の設備でだけ意味を持つ(§9.157)。
    **未設定('')はそのまま持つ**——「板」と決め付けると、コイルの設備で
    出どころの分からない公差が並ぶ。 */
 if(typeof x.equipment_kind==='string')m.settings.equipmentKind=x.equipment_kind;
 /* この設備で**使わない入力内容**(設備マスタ。§9.392)。**配列が来たときだけ
    差し替える**——取れなかったときに空で潰すと、伏せていた項目が一瞬出る。 */
 if(Array.isArray(x.measure_items_off)){
  m.settings.measureItemsOff=x.measure_items_off.slice();
  if(typeof WL.measureView.applyMeasureItemOptions==='function')
   WL.measureView.applyMeasureItemOptions();
 }
 /* **打った値を印へ届ける**——`.value`への代入では`change`が飛ばないので、
    選ばせ方を被せている欄はボタンの選択状態が古いまま残る（§9.223 ③）。 */
 if(window.WL&&WL.opData&&WL.opData.syncWidgets)WL.opData.syncWidgets();
}
/* 控えのうち**マスタの設定**にあたるもの。取り直したらここだけ差し替える。 */
const CONTEXT_CHOICE_KEYS=['choice_usage','operators','inspectors','packers',
  'thickness_gauges','width_gauges','inner_diameters','spools','burr_types',
  'coil_stops','max_strips','equipment_kind','measure_items_off'];
/* 参照データの不足を**画面に出るところで1箇所**が覚える（§9.317）。
   記録（`S.measure`）へは入れない——`WL.measureView.collect()`が保存するので、その場限りの
   事情がロットの記録として残ってしまう。 */
function noteContextProblem(msg){
 S.measureContextError=String(msg||'');
 if(typeof WL.measureView.paintQualityInfo==='function')WL.measureView.paintQualityInfo();
}
/* 品質情報を**確かめられた答えか**（§9.845）。読めたときだけサーバーが`quality_other_casting`（0でも）を入れる。 */
const qualityRead=x=>!!(x?.quality?.length||(x?.diagnostics&&'quality_other_casting' in x.diagnostics));
/* 答えの品質情報を、記録・欄・札・注記へ当てる1箇所。**確かめられなかったら「異常情報なし」と書かない**（測定は止めないので、
   サーバーは0件＋理由で返してくる）。前に出ていた異常は、読めなかったことを理由に消さない。 */
function applyQuality(x){
 const m=S.measure,d=x.diagnostics||{},{QUALITY_NONE,QUALITY_UNKNOWN}=WL.base;
 const none=!m.qualityInfo||[QUALITY_NONE,QUALITY_UNKNOWN].includes(m.qualityInfo);
 if(x.quality?.length)m.qualityInfo=WL.base.qualityText(x.quality);
 else if(!qualityRead(x)){if(none)m.qualityInfo=QUALITY_UNKNOWN}
 else if(none||d.quality_other_casting)m.qualityInfo=QUALITY_NONE;   // 前に出ていたのは、鋳造番号の違う別のコイルの物
 $('#qualityInfo').value=m.qualityInfo;
 noteContextProblem(d.quality_error?`品質情報を読み込めませんでした（測定は続けられます）: ${d.quality_error}`
  :d.quality_waiting?`品質情報をまだ確かめられていません。確かめられたら自動で出します（測定は続けられます）。${d.quality_waiting}`:'');
 if(d.quality_waiting)askQualityLater();
}
/* 写し待ちのあいだ、写し終えるまで聞き直す（開いている記録・測定画面が替わったらやめる）。読めない理由が別にあるときは、
   2分ごとの新旧の確かめ（`WL.masterDiff`）が拾う。 */
const QUALITY_RETRY_MS=5000;
let qualityTimer=null;
function askQualityLater(){
 clearTimeout(qualityTimer);
 const m=S.measure;
 qualityTimer=setTimeout(async()=>{
  if(!m||S.measure!==m||$('#measureModal')?.hidden)return;
  const x=await api(contextUrl(m)).catch(WL.quiet('品質情報を聞き直せない（次の回で聞く）'));
  if(S.measure!==m)return;
  if(x)takeLateQuality(x);else askQualityLater();
 },QUALITY_RETRY_MS);
}
/* 開いたときに確かめられなかった品質情報を、後から聞いた答えで当て直す（読めていれば何もしない）。
   もう次の作業に移っているので、異常が見つかったら知らせる。受信欄には触らない（§9.122）。 */
function takeLateQuality(x){
 const m=S.measure,known=qualityRead(x);
 if(!m||(m.qualityInfo!==WL.base.QUALITY_UNKNOWN&&!S.measureContextError))return;
 const kept=m.snapshot?.context;
 if(kept){
  const only=(d,want)=>Object.fromEntries(Object.entries(d||{}).filter(([k])=>k.startsWith('quality_')===want));
  kept.quality=x.quality||[];kept.diagnostics={...only(kept.diagnostics,false),...only(x.diagnostics,true)};
  applyQuality(kept);
 }else if(known){keepContext(m,x);applyContextSnapshot(x)}   // 材料ごと読めていなかった
 if(!known)return;
 markDirty();
 if(x.quality?.length)showToast('品質情報が届きました',`異常 ${x.quality.length}件。基本情報の「品質情報」で確かめてください。`,9000);
}
function keepContext(m,x){
 m.snapshot=m.snapshot||{};m.snapshot.context=structuredClone(x);m.snapshot.source=structuredClone(m.source||{});m.snapshot.basic=structuredClone(m.basic||{});
 m.snapshot.loadedAt=new Date().toISOString();m.snapshot.schema='v32-full';
}
function applyContextSnapshot(x){
 const m=S.measure;if(!m||!x)return;
 applyContextChoices(x);
 applyQuality(x);
 $('#masterDiagnostic').textContent=JSON.stringify(x.diagnostics||{},null,2);
}
/* 測定画面の材料を頼む問い合わせの1箇所。**品質情報はロット番号と鋳造番号の両方で引く**（§9.830）——
   ロット番号は使い回されるので、番号だけだと別のコイルの異常まで出る。 */
function contextUrl(m){
 return '/api/measurement/context?'+new URLSearchParams({lot:m.basic.lotNo||'',casting:m.basic.castingNo||'',
  equipment:currentConfiguredEquipment()||m.basic.equipment||''});
}
/* 届いた答えが、選択肢を読めなかった物なら知らせる（§9.905）。`state`は、いま候補がどうなっているか。 */
function choicesUnread(x,state){
 const why=x?.diagnostics?.operation_choices_error;
 if(why)showToast('選択肢を読めませんでした',`「選ぶ」欄の候補は、${state}（測定は続けられます）。この測定を開き直すと読み直します。続くときはメンテナンス者へ連絡してください。\n理由: ${why}`,12000);
 return !!why;
}
/* 控えで開いたあと、**候補だけ**を今のマスタで取り直す（§9.229 ④）。
   **失敗は黙って捨てる**（控えのままで開けている）。**開いている記録が
   入れ替わっていたら当てない**——往復のあいだに別の記録へ移れる。 */
async function refreshContextChoices(){
 const m=S.measure;if(!m||!m.basic)return;
 const id=m.id;
 try{
  const x=await api(contextUrl(m));
  if(!S.measure||S.measure.id!==id)return;
  S.measure.snapshot=S.measure.snapshot||{};
  const snap=S.measure.snapshot.context;
  if(!choicesUnread(x,'前に読めたときの物です')){          // 読めなかった答えの空の候補で、控えを消さない
   if(snap){CONTEXT_CHOICE_KEYS.forEach(k=>{if(k in x)snap[k]=x[k]});delete snap.diagnostics?.operation_choices_error}
   applyContextChoices(x);
  }
  takeLateQuality(x);
 }catch(e){WL.quiet.note('候補を取り直せない（控えの候補で続ける）',e)}
}
/* 仕掛・品質・マスタの参照データを取得し、スナップショットとして保存データへ
   同梱する(再開時はスナップショットを優先し、オフラインでも復元できる)。 */
async function loadMeasurementContext(force=false){
 updateWaiting('仕掛・品質・マスタを取得中','公差、品質等級、取引先、コース、マスタ候補を読み込んでいます');
 const m=S.measure;if(!m)return;
 if(m.snapshot?.context&&!force){
  applyContextSnapshot(m.snapshot.context);setState('保存済み参照データを復元');
  /* **候補だけは今のマスタで上書きする**（§9.229 ④）。画面は待たせない。 */
  refreshContextChoices();
  return m.snapshot.context;
 }
 try{
  setState('仕掛・品質・マスタ読込中');const x=await api(contextUrl(m));
  keepContext(m,x);
  if(S.measure!==m)return x;                // 待つあいだに別の記録を開いた。そちらへ当てると、別のロットの公差・品質情報になる（§9.852）
  applyContextSnapshot(x);choicesUnread(x,'空のままです');setState(`初期参照データを格納済み / 品質情報 ${qualityRead(x)?`${x.quality?.length||0}件`:'未確認'}`);return x;
 }catch(e){
  /* **参照データが読めなくても測定は始められる**（§9.317、利用者の指示
     「いずれにしても編集モードでの測定作業に影響がないようにしてほしい」）。
     以前はここで投げており、`openMeasurementCore()`の続き——**記録の初回
     保存（`reliablePut`）と共有への登録**——が丸ごと走らなかった。
     つまり共有が一瞬読めないだけで、測定そのものが始められなかった。
     **黙って続けない**（§4）——理由を画面に残し、1度だけ知らせる。 */
  if(S.measure!==m)return null;
  setState('参照データ読込エラー');$('#masterDiagnostic').textContent=e.stack||e.message;
  noteContextProblem(`参照データを読み込めませんでした（測定は続けられます。公差・品質情報・選択肢が出ないことがあります）: ${e&&e.message||e}`);
  showToast('参照データを読み込めませんでした','測定は続けられます。公差・品質情報・選択肢が出ないことがあります。',9000);
  return null;
 }
}
function encodePayload(m){return JSON.stringify(m)}
/* 共有DBから受け取った1件を元の形へ戻す(§9.91)。encodePayloadと対で、
   codec='json-full-v32'のときだけ使える。 */
function decodePayload(text){return JSON.parse(text)}
function showSaveOverlay(title,detail){$('#saveOverlayTitle').textContent=title;$('#saveOverlayDetail').textContent=detail;$('#saveOverlay').hidden=false}
function hideSaveOverlay(){$('#saveOverlay').hidden=true;setWaitingStep(0)}
/* ステップ表示(1/2・2/2)。以前は「N/3」という文言を進捗テキストへ埋め込む
   だけだったため、各ステップの間に描画を挟む猶予(nextPaint)が無い呼び出し
   ではステップ2の表示が一瞬も画面に出ないまま次のステップへ上書きされ、
   実質「1番目と3番目しか見えない」状態になっていた。ステップ数は実際に
   目視できる2段階に整理し、進捗テキストとは独立したドット表示で示す
   (呼び出し側がstepを渡さない単発処理では非表示のまま)。 */
function setWaitingStep(step){
 const wrap=$('#waitingSteps');if(!wrap)return;
 if(!step){wrap.hidden=true;return}
 wrap.hidden=false;
 wrap.querySelectorAll('.waiting-step').forEach(el=>{const n=+el.dataset.step;el.classList.toggle('done',n<step);el.classList.toggle('active',n===step)});
}
/* 共有へ送る。`how`＝`restored`（控えから戻す版・§9.868。入れ替わる側をいつも控える）／`aside`（いまの記録を動かさず、控えへ入れるだけ・§9.874）。 */
async function backupRecord(m,how={}){
 // [設備]列には、ロットの設計設備(m.basic.equipment)ではなく、この端末に
 // 登録されている実際の使用設備(registeredEquipment)を記録する。
 // どの設備設定で測定・登録されたデータかを後から区別できるようにするため。
 const equipment=m.registeredEquipment||m.settings?.registeredEquipment||currentConfiguredEquipment()||m.basic.equipment;
 /* 「誰が・どの端末で入力を始めたか」を**列としても**渡す(§9.180)。
    ペイロードの中にも入っているが、一覧(backup/summary)はペイロードを
    開かないので、列に無いと他のPCのデータで空欄になる。
    **更新側は送らない**——保存したのはこの端末なので、サーバーが自分の
    ホスト名で埋めるほうが確か(画面が嘘を送れないようにする)。 */
 const x={id:m.id,equipment,lotNo:m.basic.lotNo,inspectionNo:m.basic.inspectionNo,castingNo:m.basic.castingNo,status:m.status,codec:'json-full-v32',payload:encodePayload(m),
          created_by:m.createdBy||'',created_pc:m.createdPc||'',created_at:m.createdAt||'',
          /* **レコード自身の更新時刻をそのまま渡す**(§9.208 ⑤)。共有側の
             [更新日時]はサーバーが押す現地時刻なので、画面の`updatedAt`
             (UTCのISO)とは物差しが違い、そのまま比べると「新しい版あり」が
             嘘になる。同じ物差しの列を1本持たせて、そちらで比べる。 */
          updated_at_iso:m.updatedAt||'',
          /* どの版から続きを書いたか（§9.867）。共有の行がこれと違えば、別の PC が間に書いた版なので、サーバーが控えへ移してから入れ替える。
             前の版で保存した記録は分からないので送らない（空を「何も知らない」と読ませない）。 */
          ...(m.sharedAt?{base_updated_at:m.sharedAt}:{}),...how,
          user_id:(typeof currentUserId==='function'&&currentUserId())||''};
 const r=await api('/api/measurement/backup',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(x)});
 if(how.aside)return r;
 m.sharedAt=x.updated_at_iso;   // 送っているあいだに直した分（`m.updatedAt`）は、まだ共有に無い
 if(r?.kept?.length&&!how.restored)tellSwapped(m,r.kept);
 return r;
}
/* 別の PC の記録と入れ替わったことを知らせる（§9.867）。**2回目からは、2台が同じロットを開いたままだと言い、1台に絞るよう促す**
   （§9.872）——自動保存は手を止めるたびに走るので、2台で開いているあいだは入れ替わり続ける。知らせはロットごとに1枚。 */
const swapped=new Map();
function tellSwapped(m,kept){
 const n=(swapped.get(m.id)||0)+1;swapped.set(m.id,n);
 const who=`ロット ${m.basic.lotNo}: ${kept.map(keptText).join('、')}`;
 if(n===1)showToast('別の PC の記録と入れ替わりました',`${who}。前の記録は控えに残っています。測定データ一覧の「入れ替わり」から比べられます。`,12000,null,'swapped:'+m.id);
 else showToast('別の PC も同じロットを保存しています',`${who}と、また入れ替わりました（${n}回目）。測定を続けるのは1台だけにしてください。前の記録は控えに残っています。`,12000,null,'swapped:'+m.id);
}
/* 控えた1件を「どの PC・誰・いつ・状態」で言う。 */
const keptText=k=>`${k.pc||'端末不明'}${k.by?`（${k.by}）`:''}が ${recordLocalStamp(k.at)||'時刻不明'} に保存した「${WL.base.statusLabel(k.status)}」の記録`;
/* ---------- Access同期の未完了キューと再送 ----------
   backupRecord()の失敗はこれまでトースト(数秒で消える)にしか出ておらず、
   syncStateがどこにも保存されていなかったため、次に開いたときには成否が
   分からず、再送する手段も無かった(工場の共有フォルダが不安定だと、端末内
   には有るのにAccess側には無いデータが静かに溜まる)。
   backupRecord成功時はsyncState.status='synced'、失敗時は'failed'として
   端末へ保存し、データ一覧・サイドバーで未同期件数を可視化したうえで、
   まとめて再送できるようにする。 */
function markSyncResult(m,ok,error){
 const prevAttempts=m.syncState?.attempts||0;
 m.syncState={status:ok?'synced':'failed',lastAttempt:new Date().toISOString(),lastError:ok?'':String(error?.message||error||''),attempts:prevAttempts+1};
 return m.syncState;
}
/* backupRecordを呼び、結果をsyncStateへ反映して端末へ保存し直す
   (呼び出し元が既にreliablePut済みのmを渡す想定。ここでの再保存は
   syncStateだけが変わった差分を確実に永続化するため)。 */
/* 保存する版に「まだ送れていない」と付ける（§9.874）。前の版を送れた印のまま保存すると、送る前に窓が閉じたとき、送り直しの対象から漏れる。 */
function waiting(m){m.syncState={...(m.syncState||{}),status:'pending',lastError:''};return m}
/* 送り直しの対象か（§9.621）。`withdrawn`＝データ引継ぎの「バックアップから消す」で利用者が共有から外した記録
   ——手元には残すが、送り直して戻さない（次に保存し直したら送る）。 */
const unsent=x=>!['synced','withdrawn'].includes(x&&x.syncState&&x.syncState.status);
/* 一覧の印と「同期」の列が言う字と理由。**共有から外した記録を「まだ送っていない」と言わない**——送り直しの対象ではなく、待っても届かない（§9.879）。 */
const syncSay=x=>({synced:['送信済み',''],withdrawn:['共有なし','データ引継ぎの「バックアップから消す」で共有から外した記録です。この PC にだけ残っています。保存し直すと、また共有へ送ります。'],
 failed:['未同期','バックアップDBへの送信に失敗しました: '+(x?.syncState?.lastError||'')]})[x?.syncState?.status]||['未同期','バックアップDBへまだ送信していません'];
/* 中身がこの PC にしか無いか（まだ送れていない・共有から外した）。上書きする前に控えへ入れる相手（§9.879）。 */
const onlyHere=x=>x?.syncState?.status!=='synced';
/* **送る番は記録ごとに1つ**（§9.873）: 同じ記録を2本同時に送ると、古いほうが後に着いて新しいほうを消す。番が来たら、渡された版（`at`）が
   まだいちばん新しいかを確かめ、消された・直された後なら送らない（直した側が自分で送る）。送った後も同じで、端末の記録を古い中身へ書き戻さない。 */
const sendTurn=new Map();
function backupAndTrackSync(m){
 const at=recordStamp(m),mine=(sendTurn.get(m.id)||Promise.resolve()).then(()=>sendVersion(m,at));
 sendTurn.set(m.id,mine);
 return mine.finally(()=>{if(sendTurn.get(m.id)===mine)sendTurn.delete(m.id)});
}
/* 渡された版より後に、消された・直されたか。端末の記録を読めないときは「されていない」として送る（送らないほうが失う）。 */
async function overtaken(id,at){
 if(discarded.has(id))return true;
 try{return recordStamp(await reliableGet(id))>at}
 catch(e){WL.quiet.note('端末の記録を確かめられない（渡された版を送る）',e);return false}
}
/* 共有を読めないあいだに開いた、**値の無い記録**は、別の PC が測った記録に譲る（§9.877）。送ると、測定済みの記録が空と入れ替わる。
   開いている画面は足元から差し替えず、値が入るまで送らない（入れば送り、前の記録は控えに残る）。戻り値の`true`は、譲った。
   譲った記録はこの PC から片付ける——共有の版で置き換えると、端末の控えに残る空の記録（時刻は新しい）が次に開いたとき戻ってくる。 */
async function gaveWay(m){
 if(m.sharedAt||recordHasAnyInput(m))return false;
 const item=await sharedRecord(m.id);
 if(!item)return false;
 const theirs=item.codec==='json-full-v32'?fromShared(item):null;
 if(theirs&&theirs.status!=='完了'&&!recordHasAnyInput(theirs))return false;   // どちらも開いただけ
 const modal=$('#measureModal');
 if(!theirs||(S.measure?.id===m.id&&modal&&!modal.hidden))throw Error('このロットは別の PC で測った記録が共有にあります。値を入れるまで送りません。');
 const prepared=hasInput(m);
 if(prepared)await backupRecord(m,{aside:true});   // オペレータ・操業データだけ入っている
 await forgetLocal(m.id,recordStamp(m));
 showToast('別の PC で測った記録を残しました',`ロット ${m.basic?.lotNo||m.id}: この PC で開いただけの記録（測った値なし）は片付けました。${prepared?'準備で入れた分は控えに残っています。':''}`,9000);
 return true;
}
async function sendVersion(m,at){
 if(await overtaken(m.id,at))return false;
 try{
  if(await gaveWay(m))return true;
  await backupRecord(m);markSyncResult(m,true);
  /* 作業スケジュールの実績突合はサーバーのバックアップを見る(§9.52)。保存で
     その中身が変わったので、スケジュール側の予定キャッシュを捨てて次に開いた
     ときに取り直させる。捨てないと「作業を始めた/終えたのにスケジュールが
     前のまま」になる。削除(reliableDelete)は以前から捨てており、
     **保存側だけ抜けていた**。 */
  if(typeof window.invalidateSchedulePlanCache==='function')
   window.invalidateSchedulePlanCache(m.registeredEquipment||m.settings?.registeredEquipment||undefined);
 }
 catch(e){markSyncResult(m,false,e)}
 if(!await overtaken(m.id,at)){try{await reliablePut(m)}catch(e){console.warn('syncState保存失敗',e)}}
 else if(discarded.has(m.id))await deleteBackupRows([m.id],at);   // 送っているあいだに消された。いま送った版だけを共有からも消す
 return m.syncState.status==='synced';
}
/* 未同期(pending/failed)のレコードだけを対象に、順に再送する。
   1件ごとに端末へ保存するため、途中で中断しても進んだ分は残る。
   進捗はトーストではなく待機オーバーレイで示す(件数が多いと数秒かかり得るため)。 */
let syncingPending=false;
async function syncPendingRecords({silent}={}){
 if(syncingPending)return{total:0,ok:0,skipped:true};
 syncingPending=true;
 try{
  const all=await reliableAll();
  const targets=all.filter(unsent);
  if(!targets.length){
   if(!silent)showToast('未同期のデータはありません','',3000);
   return{total:0,ok:0};
  }
  if(!silent)showSaveOverlay('バックアップDBへ送信しています',`未同期 ${targets.length}件`);
  let ok=0;
  for(let i=0;i<targets.length;i++){
   if(!silent)updateWaiting(`${i+1}/${targets.length}件目: ${targets[i].basic?.lotNo||targets[i].id}`,'バックアップDBへ送信しています');
   /* 順番を待つあいだに消された・直して送れた記録は、もう送らなくてよい。中身は送る直前に読み直す（§9.873）。 */
   await sendTurn.get(targets[i].id);
   const now=await reliableGet(targets[i].id).catch(()=>targets[i]);
   if(!now||!unsent(now)||await backupAndTrackSync(now))ok++;
  }
  if(!silent)hideSaveOverlay();
  await refreshDraftCount();
  if(typeof refreshSyncStatusUI==='function')refreshSyncStatusUI();
  /* 15分ごとの自動同期（1319行）からも来る。列幅を掴んでいる最中に一覧を
     作り直すと取っ手ごと入れ替わるので待たせる（§9.211 ①）。 */
  if($('#recordModal')&&!$('#recordModal').hidden){
   if(silent)WL.columnResize.defer('records:sync',()=>{refreshRecordList().catch(WL.quiet('データ一覧を描き直せない（次に開いたときに追いつく）'))});
   else await refreshRecordList();
  }
  if(!silent)showToast(ok===targets.length?'すべて同期しました':'一部同期できませんでした',`${ok}/${targets.length}件`,6000);
  return{total:targets.length,ok};
 }finally{syncingPending=false}
}
/* 未同期件数の表示。サイドバーのデータ一覧バッジへ警告ドットを出し、
   データ一覧のツールバーに件数と「今すぐ再送」ボタンを表示する。 */
async function refreshSyncStatusUI(preloaded){
 // preloaded: 呼び出し元が既に全件を読んでいるときは渡してもらう。
 // refreshDraftCount()は保存・削除・同期のたびに走る経路で、そこから
 // 無条件に呼ばれるため、渡さないと同じ全件読みが毎回2回走る。
 let pendingCount=0;
 try{
  const all=Array.isArray(preloaded)?preloaded:await reliableAll();
  pendingCount=all.filter(x=>unsent(x)&&!sendTurn.has(x.id)).length;   // いま送っている途中の物は「未送信」と騒がない
 }catch(e){return}
 const badge=$('#homeDraftSyncWarn');
 if(badge){badge.hidden=pendingCount===0;badge.title=pendingCount?`バックアップDBへ未送信のデータが${pendingCount}件あります`:''}
 const bar=$('#recordSyncBar'),count=$('#recordSyncCount');
 if(bar){bar.hidden=pendingCount===0}
 if(count)count.textContent=String(pendingCount);
}
window.syncPendingRecords=syncPendingRecords;
window.refreshSyncStatusUI=refreshSyncStatusUI;
// Explicit, staged waiting feedback for the two perceived slow routes.
function showWaiting(title,detail,progress,step){showSaveOverlay(title,detail);const p=$('#waitingProgress');if(p)p.textContent=progress||'処理を開始しています';setWaitingStep(step||0)}
function updateWaiting(detail,progress,step){if(detail)$('#saveOverlayDetail').textContent=detail;const p=$('#waitingProgress');if(p&&progress)p.textContent=progress;if(step)setWaitingStep(step)}
/* ---------- 時間のかかる読み込みへ共通でWAITING表示を出すラッパー ----------
   マスタ管理・作業スケジュール・カレンダー・分析は、ネットワーク共有上の
   Access/SQLiteを読むため数秒かかることがある。無反応に見えて二度押しされる
   のを防ぐため、読み込み中はこのラッパーでオーバーレイを出す。

   守っている約束:
   - **速い処理ではそもそも出さない**。delayMs(既定350ms)を超えたときだけ
     表示する。ローカルのマスタは大半が一瞬で返るため、毎回スピナーが
     瞬いてかえって不安にさせるのを避ける。
   - **二重に出さない**。既に外側の処理が表示中なら内側は何もしない
     (表示の主導権は外側が持ち、内側が勝手に閉じない)。list-view.jsの
     load()のように直接showWaiting()する既存経路とも、タイマー発火時に
     オーバーレイの状態を見直すことで衝突しない。
   - **必ず閉じる**。fnが例外を投げてもfinallyで片付ける。
   fnには進捗更新用の関数を渡す: fn(report) → report({detail,progress,step})。 */
let waitingBusy=false;
async function withWaiting(opts,fn){
 const o=typeof opts==='string'?{title:opts}:(opts||{});
 const overlay=$('#saveOverlay');
 const owned=!!overlay&&!waitingBusy&&overlay.hidden;
 let timer=null,shown=false;
 if(owned){
  waitingBusy=true;
  timer=setTimeout(()=>{
   // 待っている間に他の処理がオーバーレイを出していたら譲る(閉じもしない)
   if(!overlay.hidden)return;
   shown=true;
   showWaiting(o.title||'読み込んでいます',o.detail||'',o.progress||'サーバーからデータを取得しています',o.step||0);
  },o.delayMs===undefined?350:o.delayMs);
 }
 const report=u=>{if(shown&&u)updateWaiting(u.detail,u.progress,u.step)};
 try{return await fn(report)}
 finally{
  if(timer)clearTimeout(timer);
  if(owned){waitingBusy=false;if(shown)hideSaveOverlay()}
 }
}
window.withWaiting=withWaiting;
/* **公差外のまま完了したことは記録に残す**（§9.319）。画面で確認しただけでは
   後から読めない——帳票にもデータ一覧にも「ふつうの完了」としか出なくなる。
   中身は`WL.measureReview.outOfTolerance()`の1箇所から作る（§9.163。③確認の
   カードと同じ数を出す。ここで数え直すと、画面と記録が食い違いうる）。
   **直したら消す**——外れていた記録が残り続けると、直した完了まで疑わせる。 */
function noteCompletedWithNg(m){
 if(!m)return;
 let ng=null;
 try{ng=window.WL&&WL.measureReview&&WL.measureReview.outOfTolerance()}catch(e){WL.quiet.note('公差外を数えられない（件数を出さないだけ）',e)}
 m.settings=m.settings||{};
 if(!ng||!ng.total){delete m.settings.completedWithNg;return}
 m.settings.completedWithNg={at:new Date().toISOString(),total:ng.total,
   items:ng.items.map(x=>({name:x.name,count:x.hits.length}))};
}
/* 保存/完了登録。**完了で止めるのはオペレータ/検査員の未選択だけ**（§9.319）。
   公差外は完了前の確認（measure-progress.js）で1回聞いてから通す。 */
async function persistAndTransition(status){
 if(await WL.measureHooks.through('persistAndTransition',status)===false)return;  // 完了前の確認（関門・§9.352）
 WL.measureView.updateValidationVisuals();
 /* **止めるのは「誰が測ったか」だけ**（§9.319、利用者の指示「測定値のエラーで
    NGがあっても測定は完了できるようにしてください」）。
    以前は公差外があると完了そのものを断っていたが、**公差外は測った事実**で
    あって入力の誤りとは限らない——外れたまま完了して次の工程へ渡す判断は
    現場のものなので、アプリが握ってはいけない（§4の「できないと書く」は
    **本当にできないとき**の話で、ここは「してよいか」の判断）。
    **止める代わりに、黙って通さない**——完了前の確認（measure-progress.js の
    ラッパー）が件数と項目を出して1回だけ聞き、通したら`completedWithNg`として
    記録に残す。オペレータ/検査員は**どの製品でも必須**なので今までどおり止める
    （誰が測ったか分からない記録は、あとから意味を持てない）。
    測定項目の未入力も止めない——必要な項目は製品の材質・用途・規格で変わる。 */
 if(status==='完了'){
  const result=WL.measureView.updateValidationVisuals();
  const identity=result.missing.filter(x=>x.el&&(x.el.id==='operator'||x.el.id==='inspector'));
  if(identity.length){WL.measureView.showValidationMessage({missing:identity,ng:[]});return}
 }
 showSaveOverlay(status==='完了'?'完了登録しています':'一時保存しています','入力内容と初期参照データを端末へ保存中');
 try{
  const m=WL.measureView.collect();m.status=status;m.snapshot=m.snapshot||{};
  m.snapshot.source=structuredClone(m.source||{});m.snapshot.basic=structuredClone(m.basic||{});m.snapshot.savedAt=m.updatedAt;m.snapshot.schema='v32-full';
  if(status==='完了')noteCompletedWithNg(m);
  const result=await reliablePut(waiting(m));
  const accessOK=await backupAndTrackSync(m);
  if(!accessOK)console.warn('Access backup failed',m.syncState?.lastError);
  WL.base.measureDirty=false;
  cancelAutoSave();
  await refreshDraftCount();refreshSyncStatusUI();$('#measureModal').hidden=true;hideSaveOverlay();
  /* **公差外のまま完了したなら、そう言う**（§9.319・§3）。「完了登録しました」
     だけだと、外れていた事実が押した瞬間に画面から消える。 */
  const withNg=(m.settings&&m.settings.completedWithNg)||null;
  showToast(status==='完了'?(withNg?`完了登録しました（公差外・基準外 ${withNg.total}件を含みます）`:'完了登録しました'):'一時保存しました',
            `${m.basic.lotNo||''} / IndexedDB ${result.idbOK?'OK':'代替保存'} / バックアップ ${accessOK?'OK':'未送信（後で自動的に再送します）'}`,6500);
  await openRecords(status==='完了'?'履歴':'編集中');
 }catch(e){hideSaveOverlay();setState('保存エラー');await alertModal('保存できませんでした: '+e.message)}
}
/* 端末内への保存。条数ロック→回収→IndexedDB保存→件数バッジ更新。
   IndexedDB単独ではなくreliablePutを使う(IndexedDB障害時もlocalStorage
   ミラーへ確実に残すため。以前はここだけidbPutを直接呼んでおり、私用
   端末のプライベートブラウジング等でIndexedDBが使えない場合にNG登録
   ("測定値NG")が無警告で失われ得た)。 */
/* 保存のあとに足す（作業時間の比較カード等）は `afterSave` へ登録（§9.352）。 */
async function saveLocal(status='編集中'){const r=await saveLocalCore(status);WL.measureHooks.run('afterSave',status,r);return r}
async function saveLocalCore(status='編集中'){
 WL.measureView.lockCounts();
 const m=WL.measureView.collect();m.status=status;
 await reliablePut(waiting(m));WL.base.measureDirty=false;
 /* **①に入った／②はこれから**を分けて書く(§9.202)。以前は
    「端末保存済み」だけで、DBへ送れているかは画面に出ていなかった。 */
 setState(status==='完了'?'完了・端末に保存（DBへ送信中）':'端末に保存（DBへ送信中）');
 /* **途中経過も共有DBへ送る(§9.91)。** 以前はここが端末内だけで終わって
    おり、別のPCからは同じロットの続きがまったく見えなかった(子ロット
    データもレコードの中(settings.splitSourcesCache)なので同じ)。
    画面は待たせない——送信の成否は syncState に残り、失敗しても
    既存の再送(syncPendingRecords)が拾う。 */
 shareRecord(m);
 await refreshDraftCount();
 return m;
}
/* 端末内保存のあとに共有DBへ送る(待たない)。続けて保存したときは、送っているあいだに来た
   **いちばん新しい1件**だけを次に送る（`sharing`＝IDごとの次の1件）。 */
const sharing=new Map();
function shareRecord(m){
 if(!m||!m.id)return;
 if(sharing.has(m.id)){sharing.set(m.id,m);return}
 (async()=>{
  try{
   for(let next=m;next;next=sharing.get(m.id)){
    m=next;sharing.set(m.id,null);
    await backupAndTrackSync(m);
   }
  }catch(e){WL.quiet.note('syncStateへ記録済み。ここで画面を止めない',e)}
  finally{sharing.delete(m.id);
   if(typeof refreshSyncStatusUI==='function')refreshSyncStatusUI();
   /* 送信が終わったら、開いている測定の状態欄も言い直す(§9.202)。
      **「送信中」のまま残さないこと**——終わったのか失敗したのかが
      分からないと、利用者は保存できたのかを確かめる手立てを失う。 */
   try{
    const modal=$('#measureModal');
    if(modal&&!modal.hidden&&S.measure&&S.measure.id===m.id&&!WL.base.measureDirty){
     const ok=(m.syncState&&m.syncState.status)==='synced';
     const done=S.measure.status==='完了'?'完了・':'';
     setState(ok?`${done}端末＋DBに保存`:`${done}端末に保存（DBへ未送信・あとで自動再送）`);
    }
   }catch(e){WL.quiet.note('状態欄の言い直しに失敗しても保存そのものは済んでいる',e)}}
 })();
}
window.shareRecord=shareRecord;
/* 「NGが発生した」を記録する。**回数と時刻は保存の前に入れる**（§9.876）——保存の後で足すと、端末の控えに回数が届かず、
   時刻（15分に1回までの制限・`ngGuard()`）はどこにも残らない。保存できなければ入れる前へ戻す。 */
async function registerNg(){
 const m=S.measure,st=m.settings,was={ngCount:st.ngCount,ngLastAt:st.ngLastAt},status=m.status;
 try{
  Object.assign(st,{ngCount:(st.ngCount||0)+1,ngLastAt:new Date().toISOString()});
  await saveLocal('測定値NG');setState(`NGロット ${st.ngCount}回目を保存`);
 }catch(e){Object.assign(st,was);m.status=status;await alertModal('NG登録を保存できませんでした: '+e.message)}
}
async function refreshDraftCount(){
 // 全件読みは1回だけにして、未同期件数の表示へも同じ配列を渡す。
 let all=null;
 const b=$('#homeDraftCount');
 try{
  all=await reliableAll();
  b.textContent=all.filter(x=>x.status!=='完了').length;
  b.removeAttribute('title');b.classList.remove('is-bad');
 }catch(e){
  /* **黙って捨てない**（§9.328・§9.450）。以前は`!`の1文字だけで、
     **何が起きたのか・次に何をすればよいのかがどこにも出ていなかった**
     ——画面にも記録にも残らないので、あとから追えない。
     状態は色だけで伝えない（§CLAUDE 3）ので、印と一緒に理由の字を置く。 */
  b.textContent='!';b.classList.add('is-bad');
  b.title='編集中の件数を数えられませんでした: '+((e&&e.message)||e)
        +'\nこの端末の測定データ（ブラウザ内）を読めていません。'
        +'\nページを開き直すか、「ログ・診断」で記録を見てください。';
  console.warn('編集中データの件数を数えられませんでした',e);
 }
 refreshSyncStatusUI(all);
}
async function findDraftForRow(row){
 const all=await reliableAll(),targetLot=WL.base.normalizedLot(pick(row,'lotNo')),targetInspection=WL.base.normalizedLot(pick(row,'inspectionNo')),targetCasting=WL.base.normalizedLot(pick(row,'castingNo'));
 const drafts=all.filter(x=>x.status!=='完了'&&WL.base.normalizedLot(x.basic?.lotNo)===targetLot).sort((a,b)=>String(b.updatedAt||'').localeCompare(String(a.updatedAt||'')));
 return drafts.find(x=>targetInspection&&WL.base.normalizedLot(x.basic?.inspectionNo)===targetInspection)||drafts.find(x=>targetCasting&&WL.base.normalizedLot(x.basic?.castingNo)===targetCasting)||drafts[0]||null;
}
/* 再開のあとに足す（分割データの補完等）は `afterResumeStoredMeasure`。核が途中で
   例外を投げても走る（被せの finally と同じ）。 */
async function resumeStoredMeasure(saved,row=null){try{return await resumeStoredMeasureCore(saved,row)}finally{await WL.measureHooks.runAsync('afterResumeStoredMeasure')}}
async function resumeStoredMeasureCore(saved,row=null){S.current=row||saved.source||saved.snapshot?.source||null;S.measure=WL.measureView.ensureMeasureShape(saved);WL.measureView.renderMeasurement();$('#recordModal').hidden=true;$('#measureModal').hidden=false;requestAnimationFrame(()=>$('#deviceInput').focus());await loadMeasurementContext(false);requestAnimationFrame(()=>$('#deviceInput').focus())}
/* 測定画面を開く本処理: 同一ロットの編集中データがあれば直接再開、なければ
   新規作成して参照データ取得→初回保存まで行う。端末内検索(高速・ローカル)
   →仕掛等の参照データ取得(Access経由・低速)という実際の所要時間の境目に
   合わせて、ここで待機表示をステップ2へ切り替える(呼び出し元のopenMeasurement
   がステップ1を出している)。 */
/* このロットのいちばん新しい記録（§9.616）。**記録IDはロットから決まる**（`lotKey()`）ので、在るのに空の記録を作ると
   同じIDで上書きになる——以前は手元の未完了しか探さず、**別の PC で完了した記録を空の「編集中」で共有へ送り、
   完了がまるごと消えていた**（この PC で完了した記録も同じ）。手元（未完了→同じID）と共有の1件を比べ、新しいほうを返す
   （共有が新しければこの端末へ取り込む＝一覧から開くときと同じ道）。共有が読めなければ手元の分で決める。 */
async function latestRecordFor(row){
 const draft=await findDraftForRow(row);
 return latestRecordById(draft?.id||WL.base.lotKey(row),draft||undefined,startUnsure);
}
/* 共有の記録を確かめられないまま測定を開くとき（§9.864）。**手元に何も無ければ人に聞く**——記録IDはロットから決まるので、
   別の PC で測定済みのロットを空の記録で始めると、その記録に取って代わる。手元の続きがあれば知らせて開く。 */
async function startUnsure(e,mine){
 const why=e?.message||String(e);
 if(mine){showToast('共有の記録を確かめられません',`${why}。この端末に保存されている続きから開きます。`,8000);return true}
 return confirmModal({title:'このロットが測定済みか確かめられません',confirmLabel:'新しく測り始める',danger:true,
  message:`${why}。\n別の PC で測定済みのロットを新しく測り始めると、その記録に取って代わります。\n少し待ってから開き直すと、確かめられることがあります。`});
}
/* 共有の1件。**`null`は「無い」だけ**——読めていない設備があるあいだは「無い」と言い切れないので投げる（§9.864）。 */
async function sharedRecord(id){return (await sharedAnswer(id)).item||null}
async function sharedAnswer(id){
 const r=await api('/api/measurement/backup/get?id='+encodeURIComponent(id));
 const why=r?.item?'':unreadText(r?.unread);
 if(why)throw Error(why);
 return r||{};
}
/* ---------- 別の PC で消した記録（§9.878） ----------
   手元の写しは、共有に無いと「まだ届いていない」と読んで送り直す（§9.621）。消した記録まで戻さないよう、共有のファイルに残る
   「削除」の跡（サーバーの`deleted`）を先に当てる。**片付けるのは、消された版そのものか、それより前の写しだけ**——
   この PC で直していてまだ送れていない分は触らない（送って戻る）。測定画面で開いている記録も、続きを入れれば保存されて戻る。共有からだけ外した記録（`sharedOnly`）は手元に残し、送り直さない。
   戻り値は、片付けた記録のID。 */
async function applyDeleted(local,marks,shared){
 const byId=new Map((marks||[]).map(d=>[d.id,d])),out=new Set(),told=[];
 for(const m of local){
  const d=byId.get(m.id);
  if(!d||shared.has(m.id)||!erased(m,d))continue;
  if(d.sharedOnly){
   const now=await reliableGet(m.id);
   if(now&&!unsent(now)){m.syncState=now.syncState={...now.syncState,status:'withdrawn',lastError:''};await reliablePut(now)}
   continue;
  }
  await forgetLocal(m.id,recordStamp(m));out.add(m.id);told.push(d);
 }
 if(told.length)showToast('別の PC で消した記録を片付けました',told.slice(0,3).map(d=>`ロット ${d.lotNo||d.id}: ${d.pc||'端末不明'}${d.by?`（${d.by}）`:''}が ${recordLocalStamp(d.at)||'時刻不明'} に削除`).join('\n')
  +(told.length>3?`\nほか ${told.length-3}件`:''),9000,null,'erased');
 return out;
}
/* 手元の写し`m`は、消した版`d`に含まれるか。まだ送れていない記録は、消した版と同じ物のときだけ。 */
const erased=(m,d)=>unsent(m)?!!d.record_updated_at&&m.updatedAt===d.record_updated_at:!(d.record_updated_at?m.updatedAt>d.record_updated_at:Date.parse(m.updatedAt||'')>localStampMs(d.updated_at)+REMOTE_NEWER_SLACK_MS);
/* 読めていない設備と理由の1文（サーバーの`unread`）。全部読めていれば空。 */
function unreadText(unread){
 const list=Array.isArray(unread)?unread:[];
 if(!list.length)return '';
 return `${list.map(u=>u.equipment).join('・')} の測定の記録を読めていません（${[...new Set(list.map(u=>u.say))].join('／')}）`;
}
/* 記録IDのいちばん新しい版（§9.616・§9.623）。手元（`mine`・渡さなければこの端末の保存から読む）と共有の1件を比べ、
   共有が新しければこの端末へ取り込んで返す。測定画面を開くときも帳票を開くときもここを通る——帳票だけが手元の古い版を
   描くと、一覧は「完了」なのに紙は「編集中」（中身も古い版）になる。 */
async function latestRecordById(id,mine,unsure){
 /* 読めないのを「無い」とみなして共有の版を取り込むと、まだ送っていない手元の版を上書きする（§9.859）。読めなければ断る。 */
 if(mine===undefined)mine=await reliableGet(id);
 let head=null;
 try{
  const r=await sharedAnswer(id);head=r.item||null;
  if(!head&&mine&&(await applyDeleted([mine],r.deleted,new Set())).size)return null;
 }
 catch(e){
  WL.quiet.note('共有の記録を確かめられない（この端末の分で開く）',e);
  if(unsure&&!await unsure(e,mine))return undefined;   // 開くのをやめた（`null`＝どこにも無い、と分ける）
 }
 if(head&&(!mine||remoteIsNewer(head,mine)))return importRemoteRecord(id,head);
 return mine||null;
}
async function openMeasurementCore(row){
 if(!row)throw Error('対象データがありません');S.current=row;const found=await latestRecordFor(row);
 if(found===undefined)return;
 const lot=pick(row,'lotNo')||'選択ロット';
 updateWaiting(`ロット ${lot} の仕掛情報を取得中`,'仕掛・公差・品質等級・品質情報を読み込んでいます',2);
 await WL.base.nextPaint();
 /* 完了した記録は一覧から開くときと同じく、再編集するかを先に聞く（断れば何も書かない）。 */
 if(found&&found.status==='完了'&&!await unlockCompletedForEdit(found))return;
 if(found){await resumeStoredMeasure(found,row);showToast(found.status==='測定値NG'?'NG登録データを直接再開しました':'編集中データを直接再開しました',`${found.basic?.lotNo||pick(row,'lotNo')} / ${found.updatedAt?new Date(found.updatedAt).toLocaleString('ja-JP'):''}`);return}
 const m=WL.measureView.blankMeasure(row);m.id=WL.base.lotKey(row)||WL.base.newId();S.measure=WL.measureView.ensureMeasureShape(m);WL.measureView.renderMeasurement();$('#measureModal').hidden=false;requestAnimationFrame(()=>$('#deviceInput').focus());await loadMeasurementContext(true);
 const first=WL.measureView.collect();await reliablePut(first);
 // 作った時点で共有DBにも置く(§9.91)。ここで置いておかないと、測定を
 // 始めた事実そのものが他のPCから見えない。
 shareRecord(first);
 await refreshDraftCount();requestAnimationFrame(()=>$('#deviceInput').focus())
}
/* 測定画面を開く入口: 使用設備の登録/一致チェック→待機表示→本処理→
   登録設備の記録。待機表示は実際に目視できる2段階(端末内検索→参照データ
   取得)に整理し、それぞれの表示に確実に1フレーム以上の猶予(nextPaint)を
   与える。以前は3段階だったが、間に描画の猶予が無い箇所があり中間の
   ステップが画面に一切表示されないまま次のステップへ上書きされていた。 */
/* 開く前の関門（編集モードか・子ロットなら親へ読み替える）は `gate('openMeasurement')`、
   開いたあとに足すのは `afterOpenMeasurement`（途中で例外でも走る）。§9.352 */
async function openMeasurement(row){
 const gated=await WL.measureHooks.through('openMeasurement',row);
 if(gated===false)return;
 try{return await openMeasurementGated(gated[0])}
 finally{await WL.measureHooks.runAsync('afterOpenMeasurement')}
}
async function openMeasurementGated(row){
 if(!requireEquipmentBeforeMeasurement(row))return;
 const lot=pick(row,'lotNo')||'選択ロット';
 showWaiting('測定画面を準備しています',`ロット ${lot} の保存データを確認中`,'端末内の編集中データを確認しています',1);
 await WL.base.nextPaint();
 let result;
 try{result=await openMeasurementCore(row)}finally{hideSaveOverlay();if(typeof WL.measureView.refreshScheduleInfo==='function')WL.measureView.refreshScheduleInfo()}
 if(S.measure){S.measure.settings=S.measure.settings||{};S.measure.settings.registeredEquipment=currentConfiguredEquipment();S.measure.registeredEquipment=currentConfiguredEquipment();updateCourseGuard()}
 return result;
}
// v32 final navigation controller
function bindV32Navigation(){
 const open=async status=>{try{await openRecords(status)}catch(e){console.error(e);await alertModal('保存データ一覧を開けません: '+e.message)}};
 [['homeDrafts','編集中']].forEach(([id,status])=>{const b=$('#'+id);if(b){b.onclick=null;b.addEventListener('click',e=>{e.preventDefault();e.stopPropagation();open(status)})}})
}
/* データ一覧(#recordModal)。半透明のモーダルなので、他の画面を閉じずに
   開くと下の画面が透けて重なる(実績カレンダー表示中に開いて実際に起きた)。
   閉じ方をここで登録し、他画面へ移るときはenterView()が呼んでくれる。 */
WL.registerView({key:'records',nav:'homeDrafts',bodyClass:'rec-mode',toolbar:'#recordSearchBar',
 exit:()=>{closeRecordColumnPanel();
           document.getElementById('recordModal')?.setAttribute('hidden','')}});
/* 一覧を開く(読み込み中表示→エラー時は再試行ボタン)。 */
async function openRecordsSafe(status='編集中'){
 WL.enterView('records');
 showWaiting(status==='履歴'?'完了データを取得しています':'編集中データを取得しています','この端末の保存領域を確認中','IndexedDBと代替保存領域を照合しています');
 // 一覧を開くのは「端末内に何があるか」を確かめる操作。ここでも未処理の
 // バックアップ削除を片付けて、一覧とバックアップの食い違いを縮める(§9.52)。
 flushPendingBackupDeletes().catch(e=>console.warn('バックアップ削除の再試行に失敗',e));
 try{
 const modal=$('#recordModal'),list=$('#recordList');
 // 画面名はヘッダー(#fileName)が持つ。パネル側に同じ文字を出すと二重になる。
 WL.base.setHeaderContext(status==='履歴'?'完了データ一覧':'編集中データ一覧','この端末に保存された測定データ');
 list.innerHTML='<div class="record-loading">保存データを読み込んでいます...</div>';
 modal.hidden=false;
 try{await openRecords(status)}catch(error){
  console.error('record list error',error);
  list.innerHTML=`<div class="record-empty"><b>保存データを表示できませんでした。</b><div class="save-result">${esc(error?.message||String(error))}</div><button id="retryRecordList" type="button">再読込</button></div>`;
  $('#retryRecordList').onclick=()=>openRecordsSafe(status);
 }
 }finally{hideSaveOverlay()}
}
// Capture phase keeps the navigation working even if another handler fails or is overwritten.
document.addEventListener('click',event=>{
 const button=event.target.closest('[data-open-records],#homeDrafts');
 if(!button)return;
 event.preventDefault();event.stopImmediatePropagation();
 const status=button.dataset.openRecords||'編集中';
 openRecordsSafe(status);
},true);
$('#saveDraft').onclick=()=>persistAndTransition('編集中');
$('#complete').onclick=()=>persistAndTransition('完了');
/* ---------- DBへは裏で書く（§9.320-G、利用者の指示） ----------
   「DBへの保存は変更があるたびごとに裏でやっているはずなので特に意識する
    必要もないと思いますが、DBに保存していることがわかるように右上の
    バッジをうまく使って表示をしてほしいです」

   **その前提は事実ではなかった**——測定値は「保存して一覧へ」か「測定を
   完了」を押すまでDBへ入らず、15分ごとのタイマーは**保存済みで送信に
   失敗した分の再送**だけだった。ボタン（旧`#backupNow`）を消すだけでは、
   測定を続けながらDBへ入れる唯一の手立てが消え、バッジは最後まで
   「未保存」と言い続けることになる（画面が嘘をつく・§CLAUDE 6）。
   利用者の指示で**前提のほうを本当にした**。

   **測定中の転送に触らないこと**（§9.122）——ここでするのは値を書くことと
   バッジの文字だけで、`renderMeasureGrid()`も`#deviceInput`も触らない。
   **`WL.measureView.lockCounts()`は呼ばない**——`saveLocal()`は条数・丈数を固定するので、
   裏で走らせると**打ち始めた瞬間に条数を変えられなくなる**（利用者が
   保存を押した意思とは別のことをすることになる）。
   **落ち着いてから1回**（打つたびに往復すると共有越しで数秒かかる・§9.273）。

   **この端末へは待たない**（§9.889）。落ち着くのを待つだけだと、1.5秒より短い間隔で測り続けるあいだ1度も書かれず、
   画面が落ちると全部失われた。変わったら`KEEP_MS`のうちに本体（IndexedDB）へだけ書き、共有と写しへは落ち着いてから、
   続けて測っていても`AUTO_SAVE_MAX_MS`ごとに書く。 */
const AUTO_SAVE_IDLE_MS=1500,AUTO_SAVE_MAX_MS=10000,KEEP_MS=300;
let autoSaveTimer=null,autoSaveFrom=0,keepTimer=null,autoSaveRunning=false,autoSaveAgain=false;
function cancelAutoSave(){clearTimeout(autoSaveTimer);clearTimeout(keepTimer);autoSaveTimer=keepTimer=null;autoSaveFrom=0}
function scheduleAutoSave(){
 if(!S.measure)return;
 /* 画面を閉じたあとは書かない（閉じる側が完全な保存を済ませている）。 */
 if($('#measureModal')?.hidden)return;
 const now=Date.now();
 if(!autoSaveFrom)autoSaveFrom=now;
 clearTimeout(autoSaveTimer);
 autoSaveTimer=setTimeout(()=>{autoSaveTimer=null;autoSaveFrom=0;runAutoSave()},Math.max(0,Math.min(AUTO_SAVE_IDLE_MS,autoSaveFrom+AUTO_SAVE_MAX_MS-now)));
 if(!keepTimer)keepTimer=setTimeout(()=>{keepTimer=null;keepHere()},KEEP_MS);
}
/* この端末にだけ、いまの中身を書く。**旗（`measureDirty`）も状態の字も変えない**——共有へはまだなので、このあとの保存が仕上げる。
   写し（localStorage）は全部の記録を書き直すので、本体へ書けないときだけ使う。 */
async function keepHere(){
 if(!S.measure||!WL.base.measureDirty||$('#measureModal')?.hidden)return;
 const m=waiting(WL.measureView.collect());m.status=m.status||'編集中';
 try{await idbPut(m)}
 catch(e){try{mirrorWrite(m)}catch(x){WL.quiet.note('この端末へまだ書けていない（このあとの保存が、書けなければ画面で言う）',x)}}
}
async function runAutoSave(){
 if(!S.measure||!WL.base.measureDirty)return;
 if($('#measureModal')?.hidden)return;
 if(autoSaveRunning){autoSaveAgain=true;return}
 autoSaveRunning=true;
 const id=S.measure.id;
 try{
  do{
   autoSaveAgain=false;
   /* **触った回数を控えてから写す**（§9.320-G の追補、§9.312と同じ数え方）
      ——旗だけで見ると、往復から戻った側が「往復のあいだに打たれた1文字」の
      旗まで下ろし、**まだ書けていないのに「DBへ保存済み」と出る**
      （画面が嘘をつく・§CLAUDE 6）。**値そのものは落ちない**——写しは
      測定値の配列を実体で共有し、`backupAndTrackSync()`の`finally`が
      もう一度書くため（実測。`base.js`の`WL.base.measureEditSeq`の注記）。 */
   const seq=WL.base.measureEditSeq;
   const m=WL.measureView.collect();
   /* **状態は変えない**——完了済みのデータを開いて直しているときに
      「編集中」へ落とすと、一覧の分類が押した覚えなく変わる。 */
   m.status=S.measure.status||'編集中';
   setState('DBへ保存しています…');
   await reliablePut(waiting(m));
   /* **開いている記録が変わったら止める**（§9.229 ④と同じ罠）——往復の
      あいだに別のロットへ移っていたら、そのロットの状態を上書きしない。 */
   if(!S.measure||S.measure.id!==id)return;
   /* 往復のあいだに打たれていたら**旗は下ろさない**。打った側が
      `markDirty()`で次の保存を必ず予約しているので、そちらが書く。 */
   if(WL.base.measureEditSeq===seq)WL.base.measureDirty=false;
   const ok=await backupAndTrackSync(m);
   if(!S.measure||S.measure.id!==id)return;
   refreshSyncStatusUI();
   /* **どこまで入ったかを書く**（§9.202の3か所のうち①②）。失敗も
      黙らない——「後で再送します」まで書けば、打つ手が無いことも読める。
      **触られていたら「保存済み」と言わない**——`markDirty()`が出した
      「未保存（画面の中だけ）」を、まだ書けていない値の上から塗り替えない。 */
   if(WL.base.measureEditSeq===seq)
    setState(ok?'DBへ保存済み':'この端末に保存済み（DBへは後で自動的に再送します）');
  }while(autoSaveAgain);
 }catch(e){
  /* **画面の値は消えない**ことを書く（§4）。次の入力でまた試す。 */
  if(S.measure&&S.measure.id===id)setState('保存できませんでした（画面の値は残っています）');
  console.warn('auto save failed',e);
 }finally{autoSaveRunning=false}
}
window.WL=window.WL||{};
window.WL.autoSave={schedule:scheduleAutoSave,cancel:cancelAutoSave,now:runAutoSave,
  idleMs:()=>AUTO_SAVE_IDLE_MS,maxMs:()=>AUTO_SAVE_MAX_MS};
$('#discard').onclick=async()=>{if(await confirmModal({title:'この測定データを削除しますか？',message:'共有からも消え、ほかの PC の一覧からもなくなります。'+eraseWord(S.measure),confirmLabel:'削除する',danger:true})){cancelAutoSave();WL.base.measureDirty=false;await reliableDelete(S.measure.id);await refreshDraftCount();$('#measureModal').hidden=true;WL.refreshScheduleIfOpen?.()}};
/* NGの記録は**③の確認カードから呼ぶ**（§9.242 ⑥）。操作レールのボタンは
   外したので、ここで配線する相手はもう居ない。**素の`window.*`を増やさず**
   名前空間で公開する（呼び出し側で、どのファイルの機能かが読める）。 */
window.WL=window.WL||{};
WL.measureNg={register:registerNg};
{const btn=$('#recordSyncNowBtn');if(btn)btn.onclick=()=>syncPendingRecords({silent:false})}
/* 測定画面はスケジュール画面の上に重なって開く。閉じたときに下の
   スケジュールを描き直さないと、作業を始めた/終えた結果が反映されないまま
   前の並びが残る(キャッシュを捨てるだけでは、既に描かれている行は変わらない)。 */
async function closeMeasureModal(){
 /* **閉じる前に書き切る**（§9.320-G）。裏の保存は入力が落ち着いてから
    1回なので、直後に閉じると最後のぶんがまだ書けていない。
    **書けたなら聞かない**——保存する手立てがあるのに「破棄しますか」と
    聞くのは、押した人に要らない判断をさせること（§5は確認を増やせという
    意味ではない）。書けなかったときだけ、破棄かどうかを聞く。 */
 if(WL.base.measureDirty){cancelAutoSave();try{await runAutoSave()}catch(e){WL.quiet.note('自動保存に失敗（このあと破棄してよいかを聞く）',e)}}
 if(WL.base.measureDirty&&!(await confirmModal({message:'DBへ保存できていない変更があります。破棄して閉じますか？',confirmLabel:'破棄して閉じる',danger:true})))return;
 cancelAutoSave();
 $('#measureModal').hidden=true;
 WL.refreshScheduleIfOpen?.();
}
$('#closeModal').onclick=closeMeasureModal;$('.shade').onclick=closeMeasureModal;
/* 編集中データ一覧と完了データ一覧は1つの統合リストとして表示する。
   statuses.editing/doneはそれぞれ独立したトグルで、両方ONにすると
   編集中＋完了を同時に確認できる。既定は編集中のみON。 */
/* notice/emptyHtml/sourceNote は**この一覧を開いた側が入れる説明文**(§9.107)。
   編集モード以外でここを開くと、読めるのは共有された閲覧用データだけで、
   この端末のIndexedDBにある編集中データは開けない。そのとき
   「表示できるデータがありません」とだけ出すと**データが無い**と誤読される
   (スケジュールモードで「データがあるのに見えない」と実機から報告された)。
   一覧の描画はここが1箇所で持ち続け、**理由の文言は開いた側(access-mode.js)
   から受け取る**——モードの判定・権限の有無はあちらが持っているため。 */
let recordListState={statuses:{editing:true,done:false},items:[],query:'',sort:'updated-desc',
 notice:'',emptyHtml:'',sourceNote:'',
 /* 一覧に入っていない物: 読めていない設備（サーバーの`unread`）と、中身が壊れていて出せない記録のロット番号（§9.864） */
 unread:[],broken:[],
 /** 他の PC の分も入っているか（分からなければ null・§9.616） @type {boolean|null} */
 shared:null,
 /* 選んだ1件（§9.558）。操作は下の帯がこの1件に対して出す */
 selected:null};
/* ---------- 実施した設備で見せる範囲を絞る（§9.248 ⑥、利用者の指示） ----------
   「データ一覧や実績データ、作業スケジュール表については、実施した設備ごとに
    見せる範囲を変えたいです。設備設定を変えても他の設備の情報が表示されて
    いたら混乱してしまいデータも混ざってしまうと問題になるため修正を
    お願いします。」

   データ一覧は**端末内＋共有DBの全件**を出していた（`mergedRecords()`に
   設備の条件が1つも無かった）。共有DBは全設備ぶんが入るので、設備Aの端末で
   開いても設備Bの測定が並ぶ。

   **既定はこの端末の使用設備だけ**。ただし:
    ・使用設備が未登録の端末では**絞れない**ので、絞らずにそう書く（§4）
    ・設備の記録が無い古いデータは**どの設備のものとも言えない**ので隠さない
      （隠すと「消えた」と読まれる。§9.107「0件は無いとは限らない」）
    ・**切り替えは同じ場所に置き、隠している件数を文字で出す**（§3・§8）
   置き場は**この端末**（読み方の好みなのでPCごと・§9.199）。 */
const RECORD_SCOPE_KEY='MeasurementRecordScopeV1';
function recordScope(){
 try{return localStorage.getItem(RECORD_SCOPE_KEY)==='all'?'all':'mine'}catch(e){return 'mine'}
}
function setRecordScope(v){
 try{localStorage.setItem(RECORD_SCOPE_KEY,v==='all'?'all':'mine')}catch(e){WL.quiet.note('端末の覚えを書けない（次に開くと既定へ戻るだけ）',e)}
}
/* その記録が「どの設備で実施されたか」。**測ったPCの登録設備**が正で、
   仕掛の設計設備ではない（§9.91の`[設備]`列と同じ考え方）。
   分からないときは空文字＝**どの設備のものとも言えない**。 */
function recordEquipmentOf(x){
 return String(x.registeredEquipment||x.settings?.registeredEquipment
               ||x.remoteEquipment||x.basic?.equipment||'').normalize('NFKC').trim();
}
/* いま絞り込みに使う設備。未登録なら空＝絞らない。 */
function recordScopeEquipment(){
 if(recordScope()==='all')return '';
 return String(currentConfiguredEquipment()||'').normalize('NFKC').trim();
}
function recordMatchesScope(x){
 const eq=recordScopeEquipment();
 if(!eq)return true;
 const own=recordEquipmentOf(x);
 /* **設備の分からない記録は隠さない**——古い版で保存されたものは
    設備を持たないことがあり、隠すと戻す手立てが画面から消える。 */
 return !own||own===eq;
}
/* 編集モードの経路(openRecords)へ戻ったときに、閲覧モードで入れた説明が
   残っていると嘘になる。開き直すたびに必ず消す。 */
function clearRecordListNotice(){recordListState.notice='';recordListState.emptyHtml='';recordListState.sourceNote='';recordListState.broken=[]}
/* 一覧に入っていない物の1文。全部入っていれば空（一覧の頭・帳票の左の一覧が読む）。 */
function recordGapText(){
 const bad=recordListState.broken,names=bad.slice(0,3).join('・')+(bad.length>3?' ほか':'');
 return [unreadText(recordListState.unread),bad.length?`中身が壊れていて読めない記録が ${bad.length}件あります（${names}）`:''].filter(Boolean).join('。');
}
/* 一覧の頭に出す、入っていない物の帯（無ければ空）。 */
function recordGapHtml(){
 const gap=recordGapText();
 return gap?`<div class="record-mode-notice" role="status"><p class="rmn-body"><b>この一覧に入っていない記録があります。</b>${esc(gap)}。</p></div>`:'';
}
function recordMatchesStatusFilter(x){const done=x.status==='完了';return done?!!recordListState.statuses?.done:!!recordListState.statuses?.editing}
function recordSearchText(x){return [x.basic?.lotNo,x.basic?.inspectionNo,x.basic?.castingNo,x.basic?.equipment,x.settings?.registeredEquipment,x.registeredEquipment,x.status].map(v=>String(v||'').normalize('NFKC').toLowerCase()).join(' ')}
/* 状態と検索の絞り込み。**設備の絞り込みとは別に呼べること**——切替ボタンが
   「他N件」を数えるとき、この2つは効かせたまま数えないと、**押しても増えない
   件数**を出してしまう（状態や検索で既に落ちている行まで「伏せている」と
   書くことになる。§CLAUDE 8「同じ数字が食い違わない」）。 */
function recordMatchesView(x){
 return recordMatchesStatusFilter(x)
   &&recordSearchText(x).includes(recordListState.query.normalize('NFKC').toLowerCase());
}
function sortedFilteredRecords(){let items=recordListState.items.filter(x=>recordMatchesScope(x)&&recordMatchesView(x));items=[...items];if(recordListState.sort==='updated-asc')items.sort((a,b)=>String(a.updatedAt||'').localeCompare(String(b.updatedAt||'')));else if(recordListState.sort==='lot-asc')items.sort((a,b)=>String(a.basic?.lotNo||'').localeCompare(String(b.basic?.lotNo||''),'ja'));else items.sort((a,b)=>String(b.updatedAt||'').localeCompare(String(a.updatedAt||'')));return items}
/* statusは呼び出し元からの既定プリセット('編集中'/'履歴')。省略時、あるいは
   トグル操作後の再読込時は直前のトグル状態(recordListState.statuses)を
   維持する。 */
function updateRecordListTitle(){
 // 見出しはヘッダーだけが持つ(パネル側の見出しは廃止)。絞り込みの切替に
 // 追随させたいのはこのヘッダー表示のほう。
 if(!document.body.classList.contains('rec-mode'))return;
 const st=recordListState.statuses||{};
 // 副題は「どこのデータを見ているか」。閲覧用バックアップを見ている間も
 // 「この端末に保存された測定データ」と出すと、見えない理由が分からなくなる。
 WL.base.setHeaderContext(st.editing&&st.done?'データ一覧（編集中＋完了）':st.done?'完了データ一覧':'編集中データ一覧',
  recordListState.sourceNote||'この端末に保存された測定データ');
}
function syncStatusFilterButtons(){
 const st=recordListState.statuses||{};
 document.querySelectorAll('.status-filter-btn').forEach(b=>b.classList.toggle('active',!!st[b.dataset.statusFilter]));
}
/* ---------- 端末内＋共有DB のマージ(§9.91) ----------
   データ一覧は長らく端末内(IndexedDB+localStorageミラー)だけを読んでいた。
   そのため**別のPCで測っている途中のロットが一覧に出ず**、続きを引き継げ
   なかった。共有DB(records.sqlite3)の見出しだけを重ねて出し、中身は
   開くときに1件だけ取りに行く(全件のペイロードを毎回運ばないため)。

   同じIDが両方にあるときは**更新日時の新しいほうを採る**。共有側だけに
   あるものは`remoteOnly`の印を付け、一覧では「別のPC」として見せる。
   **共有側が読めなくても一覧は端末内のぶんで必ず出す**(fail-open)。 */
/* ---------- 「新しい版あり」は同じ物差しで比べる（§9.208 ⑤） ----------
   自分の端末で保存しただけのデータに印が付く、と報告された。原因は
   **比べていた2つの時刻の物差しが違ったこと**。
     ・画面(IndexedDB)の`updatedAt` … `toISOString()`＝**UTC**の
       `2026-08-19T05:12:33.123Z`
     ・共有(records.sqlite3)の[更新日時] … サーバーの`Now()`＝**現地時刻**の
       `2026-08-19 14:12:33.123456`
   これを文字列で比べると、10桁目が`' '`(0x20)と`'T'`(0x54)なので、ふつうは
   常に「共有のほうが古い」＝**本物の別PC更新を見落とし**、現地の日付が
   UTCの日付を追い越す時間帯（JSTなら0〜9時）は**常に「共有のほうが新しい」**
   ＝身に覚えのない印、という**両方向に壊れた**状態だった。

   直し方は**同じ物差しの列を1本足す**こと（[更新時刻ISO]＝レコード自身の
   `updatedAt`）。古い行にはその列が無いので、そのときだけ現地時刻を
   **日付として**読み、往復のぶん（`REMOTE_NEWER_SLACK_MS`）は同じ版として
   扱う——サーバーが押す時刻は画面が`updatedAt`を決めてから数百ms後になる。 */
const REMOTE_NEWER_SLACK_MS=5000;
/* 共有側の現地時刻文字列（`2026-08-19 14:12:33.123456`）をミリ秒にする。
   **サーバーはこの端末で動いている**ので、地方時として読んでよい。 */
function localStampMs(v){
 const t=String(v||'').trim();
 if(!t)return NaN;
 const m=t.match(/^(\d{4})-(\d{2})-(\d{2})[ T](\d{2}):(\d{2})(?::(\d{2})(?:\.(\d+))?)?/);
 if(!m)return NaN;
 const ms=Number(String(m[7]||'0').slice(0,3).padEnd(3,'0'));
 return new Date(+m[1],+m[2]-1,+m[3],+m[4],+m[5],+(m[6]||0),ms).getTime();
}
function remoteIsNewer(row,mine){
 const mineIso=String(mine&&mine.updatedAt||'');
 const remoteIso=String(row&&row.record_updated_at||'');
 /* 同じ物差しがそろっているときは、それだけで決める（文字列比較でよい
    ——どちらもUTCのISOで桁がそろっている）。 */
 if(remoteIso&&mineIso)return remoteIso>mineIso;
 const remoteMs=localStampMs(row&&row.updated_at),mineMs=Date.parse(mineIso);
 /* どちらかが読めなければ**印を付けない**——「分からない」を「新しい」と
    同じに扱うと、また身に覚えのない印が出る。 */
 if(!Number.isFinite(remoteMs)||!Number.isFinite(mineMs))return false;
 return remoteMs>mineMs+REMOTE_NEWER_SLACK_MS;
}
/* 保存する版の時刻（§9.875）。**続きの版は、知っている版（いまの中身・書き始めた元の版）より必ず後**——版の新旧はこの時刻で決めるのに、
   時刻を付けるのは保存した PC の時計なので、時計の遅れた PC で書いた続きが元の版より「古い」ことになり、開き直すと消えていた。 */
function nextStamp(...known){
 const last=Math.max(...known.flatMap(m=>[m?.updatedAt,m?.sharedAt]).map(v=>Date.parse(v||'')).filter(Number.isFinite),0);
 return new Date(Math.max(Date.now(),last+1)).toISOString();
}
WL.recordVersion={remoteIsNewer,localStampMs,nextStamp};
/* 一覧から、別の PC で消した記録を除く。共有へ届かないあいだにこの端末のファイルへ保存した行（`inShare`でない）も、消した版ならここで消す。 */
async function clearErased(local,remote,marks){
 const until=new Map(marks.filter(d=>!d.sharedOnly&&d.record_updated_at).map(d=>[d.id,d.record_updated_at]));
 const left=remote.filter(r=>r.inShare===false&&until.has(r.id)&&(r.record_updated_at||'')<=until.get(r.id));
 for(const r of left)await deleteBackupRows([r.id],until.get(r.id));
 remote=remote.filter(r=>!left.includes(r));
 const gone=await applyDeleted(local,marks,new Set(remote.map(r=>r.id)));
 return{local:local.filter(m=>!gone.has(m.id)),remote};
}
async function mergedRecords(){
 let local=(await reliableAll()).map(WL.measureView.ensureMeasureShape);
 let remote=[],answered=false;
 try{
  const r=await api('/api/measurement/backup/summary');
  remote=(r&&r.items)||[];answered=true;recordListState.unread=(r&&r.unread)||[];
  recordListState.shared=typeof r?.shared==='boolean'?r.shared:null;
  /* 消した跡を当ててから、届いていない物を数える。跡か記録を読めていないファイルがあるあいだは、どちらもしない。 */
  if(!r?.deleted)answered=false;
  else if(!recordListState.unread.length)({local,remote}=await clearErased(local,remote,r.deleted));
 }catch(e){recordListState.shared=null;recordListState.unread=[];WL.quiet.note('共有が読めなくても端末内のぶんは出す',e)}
 /* 突き合わせはサーバーが答えたときだけ（読めなかったのを「無い」と取り違えて全部を送り直さない）。 */
 if(!remote.length){if(answered)markUnshared(local,remote);return local}
 const byId=new Map(local.map(x=>[x.id,x]));
 for(const row of remote){
  const mine=byId.get(row.id);
  if(mine){
   // 共有側のほうが新しければ、一覧では共有側の更新日時と状態で見せる
   // (中身は開くときに取り込む)。
   if(remoteIsNewer(row,mine)){
    /* **状態も共有側で見せる**（§9.616）。以前は印と時刻だけ足して状態は手元のまま——別の PC で完了した記録が
       この PC では「編集中」の側に入り、完了の一覧に出なかった。一覧の中の写しだけを変える（開くときは
       取り込んでから・`resumeRecordFromList`。手元の保存は書き換えない）。 */
    if(row.status)mine.status=row.status;
    mine.remoteNewer=true;mine.remoteUpdatedAt=row.record_updated_at||row.updated_at;
    mine.remoteEquipment=row.equipment||'';
    mine.remoteUpdatedBy=row.updated_by||'';mine.remoteUpdatedPc=row.updated_pc||'';
   }
   /* 「誰が・どの端末で」(§9.180)は**共有側の列から補う**。端末内のレコードが
      古い版で作られていて`createdBy`を持たないことがあり、そのときは共有の
      行が唯一の手掛かりになる。**上書きはしない**——レコード自身が持つ値の
      ほうが「始めた端末」として確か。 */
   mine.sharedCreatedBy=row.created_by||'';mine.sharedCreatedPc=row.created_pc||'';
   mine.sharedUpdatedBy=row.updated_by||'';mine.sharedUpdatedPc=row.updated_pc||'';
   mine.sharedCreatedAt=row.created_at||'';
   continue;
  }
  byId.set(row.id,WL.measureView.ensureMeasureShape({
   /* 更新時刻は**レコード自身の物差し**を優先する（§9.208 ⑤）。無い古い行は
      サーバーの現地時刻しか無いので、そのまま出す（`recordLocalStamp`は
      どちらも読める）。 */
   id:row.id,status:row.status||'編集中',updatedAt:row.record_updated_at||row.updated_at||'',
   basic:{lotNo:row.lotNo||'',inspectionNo:row.inspectionNo||'',castingNo:row.castingNo||''},
   registeredEquipment:row.equipment||'',
   remoteOnly:true,remoteCodec:row.codec||'',
   /* 他のPCのぶんは、見出しだけで「誰が・どの端末で」が読めるようにする
      (§9.180)。中身(ペイロード)は開くときに1件だけ取る決まりなので、
      ここでは列の値をそのまま持たせる。 */
   createdBy:row.created_by||'',createdPc:row.created_pc||'',createdAt:row.created_at||'',
   sharedCreatedBy:row.created_by||'',sharedCreatedPc:row.created_pc||'',
   sharedUpdatedBy:row.updated_by||'',sharedUpdatedPc:row.updated_pc||'',
   sharedCreatedAt:row.created_at||'',
   syncState:{status:'synced'},
  }));
 }
 if(answered)markUnshared(local,remote);
 return [...byId.values()];
}
/* ---------- 共有に届いていない手元の記録を送り直す（§9.621、利用者の指摘） ----------
   「送れた（synced）」と控えた記録でも、共有に無いことがある——共有の置き場を決める前に保存した記録は、その PC の
   db/records.sqlite3 にしか無い（他の PC から見えない）。送った先のファイルを入れ替えた・消えた場合も同じ。
   一覧を開いたとき、サーバーの答え（`inShare`＝その版が共有の置き場にあるか）と突き合わせ、
   ①サーバーに無い ②共有に無い（この端末のファイルだけ） ③手元のほうが新しい、の記録を未送信へ戻して裏で送る。
   未送信の数はデータ一覧の帯・左のバッジがいつもどおり言う。手元より新しい版が共有にあるものは触らない。 */
let unsharedKick=false;
async function markUnshared(local,remote){
 const byRemote=new Map(remote.map(r=>[r.id,r]));
 const behind=local.filter(m=>{
  if(!m||!m.id||m.remoteOnly||m.remoteNewer||(m.syncState&&m.syncState.status)!=='synced')return false;
  const r=byRemote.get(m.id);
  return (!r&&!recordListState.unread.length)||r?.inShare===false||!!(r?.record_updated_at&&m.updatedAt&&m.updatedAt>r.record_updated_at);
 });
 if(!behind.length)return 0;
 for(const one of behind){
  /* 一覧の写しは状態を共有側へ書き換えていることがあるので、保存は取り直した実物へ（§9.616）。 */
  const m=await reliableGet(one.id);
  if(!m)continue;
  m.syncState={...(m.syncState||{}),status:'pending',lastError:'共有に届いていません（この端末にだけあります）'};
  await reliablePut(m);
 }
 console.info(`共有に届いていない測定データ ${behind.length}件を送り直します`);
 refreshSyncStatusUI();
 if(!unsharedKick){
  unsharedKick=true;
  syncPendingRecords({silent:true}).catch(WL.quiet('送り直しに失敗（未送信のまま残り、次に開いたとき・15分ごとの同期で送る）')).finally(()=>{unsharedKick=false});
 }
 return behind.length;
}
/* 共有の1件をこの端末の記録の形にする。**共有に在る版そのものなので「送れた」**（§9.874）——中身に入っている送信の印は
   書いた PC の物で、そのまま持つと「未送信」に数えられ、見ただけの記録を送り直して、相手が進めた続きと入れ替わる。 */
function fromShared(item){
 const m=WL.measureView.ensureMeasureShape(decodePayload(item.payload));
 m.id=item.id;
 m.sharedAt=item.record_updated_at||m.updatedAt||'';   // この版から続きを書く（§9.867）
 markSyncResult(m,true);
 return m;
}
/* 人が入れた値が1つでもあるか（開いただけの空の記録は、控えに残さない・消すときに聞かない）。 */
const hasInput=x=>recordHasAnyInput(x)||[x.settings?.operator,x.settings?.inspector,...Object.values(x.settings?.opData||{})].some(v=>String(v??'').trim()!=='');
/* 共有のほうが新しい1件を、この端末へ取り込む。取り込んでから開く(取り込まないと編集の保存先が無い)。
   **この PC にしか無い入力があれば、先に共有の控えへ入れる**（§9.874・§9.879）。控えに入れられなければ取り込まず、この PC の分を返す。 */
async function importRemoteRecord(id,got){
 if(sendTurn.has(id)){await sendTurn.get(id);got=null}   // 送っている途中なら、済んでから見比べる
 const item=got||await sharedRecord(id);
 if(!item)throw Error('共有データに見つかりませんでした。');
 if(item.codec!=='json-full-v32')
  throw Error(`この形式(${item.codec||'不明'})は取り込めません。`);
 const mine=await reliableGet(id);
 if(mine&&!remoteIsNewer(item,mine))return mine;
 if(mine&&onlyHere(mine)&&hasInput(mine)){
  const lot=mine.basic?.lotNo||id,[title,what]=unsent(mine)?['この PC で入れた分','この PC でまだ送れていなかった入力']:['共有から外していた記録','共有から外して、この PC にだけ残していた記録'];
  try{await backupRecord(mine,{aside:true})}
  catch(e){
   showToast('この PC の続きから開きます',`ロット ${lot}: 別の PC の新しい記録がありますが、${what}を控えに残せませんでした（${e?.message||e}）。`,12000);
   return mine;
  }
  showToast(`${title}を控えに残しました`,`ロット ${lot}: 別の PC の新しい記録を開きます。${what}は、測定データ一覧の「入れ替わり」から比べられます。`,12000);
 }
 const m=fromShared(item);
 await reliablePut(m);
 return m;
}
window.importRemoteRecord=importRemoteRecord;
/* いまの記録と控えを入れ替える（§9.868）。いまの記録は控えへ移り、また入れ替えられる。
   **この PC にしか無い入力があれば、先に送る**——送れば控えに残る。送れなければ入れ替えない（手元の入力を失わない）。 */
async function restoreKept(k){
 const mine=await reliableGet(k.id);
 if(mine&&onlyHere(mine)&&!await backupAndTrackSync(mine))
  throw Error(`この PC で入れた分を、まだ共有へ送れていません（${mine.syncState.lastError||'理由は分かりません'}）。送れるようになってから入れ替えてください。`);
 const r=await api('/api/measurement/backup/kept?id='+encodeURIComponent(k.id));
 const x=(r.items||[]).find(v=>v.pc===k.pc&&v.at===k.at);
 if(!x)throw Error('この控えは、もう入れ替えられています。開き直してください。');
 if(x.codec!=='json-full-v32')throw Error(`この形式(${x.codec||'不明'})は入れ替えられません。`);
 const m=WL.measureView.ensureMeasureShape(decodePayload(x.payload));
 /* 戻した版は、いま共有に在る版・この端末の版より後（§9.875）。 */
 const live=await sharedRecord(k.id).catch(e=>{WL.quiet.note('共有のいまの版の時刻を確かめられない（この端末の版と控えより後にする）',e);return null});
 m.id=x.id;m.updatedAt=nextStamp(m,mine,{updatedAt:x.at},{updatedAt:live?.record_updated_at});
 await backupRecord(m,{restored:{pc:x.pc,at:x.at}});
 markSyncResult(m,true);
 await reliablePut(m);
 if(typeof window.invalidateSchedulePlanCache==='function')window.invalidateSchedulePlanCache(x.equipment||undefined);
 return m;
}
async function refreshRecordList(){
 const [items]=await Promise.all([mergedRecords(),WL.recordKept.load()]);
 recordListState.items=items;
 renderRecordListRows();
}
/* 一覧に何が入っているか（§9.616）。**置き場が未設定ならこの端末の分だけ**——「共有」と名乗ると、
   他の PC の完了が無いのを「同期されていない」と読むことになる。直す場所も一緒に言う。分からなければ言い切らない。 */
function recordSourceText(shared){
 if(shared===true)return 'この端末と共有の測定データ（全設備・他の PC の分も）';
 if(shared===false)return 'この端末で測ったぶんだけ（他の PC の分は 共通設定 > 置き場 >「測定データ（共有）」を決めると届きます）';
 return 'この端末の測定データ（共有を読めませんでした）';
}
async function openRecords(status){
 const gated=await WL.measureHooks.through('openRecords',status);  // 閲覧モードは関門が別の一覧を開く（§9.352）
 if(gated===false)return;
 status=gated[0];
 clearRecordListNotice();
 if(status==='編集中')recordListState.statuses={editing:true,done:false};
 else if(status==='履歴')recordListState.statuses={editing:false,done:true};
 else if(!recordListState.statuses)recordListState.statuses={editing:true,done:false};
 /* 列の設定（§9.162）と読み替えルールを先に読む。**描いてから読むと、
    一度既定の15列で出てから組み替わる**（ちらつくうえ、設定が効いて
    いないように見える）。読めなくても既定の形で一覧は出す。 */
 await Promise.all([
  WL.columnLayout.load(RECORD_LIST_TARGET).catch(WL.quiet('列の設定を取れない（既定の並びで出す）')),
  WL.displayRules.load().catch(WL.quiet('表示ルールを取れない（読み替え無しで出す）')),
  WL.recordKept.load(),
 ]);
 const allRecords=await mergedRecords();
 recordListState.items=allRecords;recordListState.query='';recordListState.sort='updated-desc';
 // 未同期件数の表示にも今読んだ配列を渡す(渡さないと全件読みがもう1回走る)
 updateRecordListTitle();syncStatusFilterButtons();$('#recordModal').hidden=false;refreshSyncStatusUI(allRecords);
 WL.base.setHeaderContext('測定データ一覧',recordSourceText(recordListState.shared));
 const search=$('#recordSearch'),sort=$('#recordSort');if(search){search.value='';search.oninput=()=>{recordListState.query=search.value;renderRecordListRows()}}if(sort){sort.value='updated-desc';sort.onchange=()=>{recordListState.sort=sort.value;renderRecordListRows()}}
 bindRecordColumnsBtn();
 renderRecordListRows();requestAnimationFrame(()=>search?.focus())
}
document.querySelectorAll('.status-filter-btn').forEach(b=>b.onclick=()=>{
 const key=b.dataset.statusFilter;recordListState.statuses[key]=!recordListState.statuses[key];
 syncStatusFilterButtons();updateRecordListTitle();renderRecordListRows();
});
/* 完了済みデータは一度完了させた記録のため、そのまま無条件に編集状態へ
   戻すと誤って内容を変更してしまう事故につながる。再編集しようとした
   場合は先に警告を出し、ユーザーが承認して初めて状態を「編集中」へ
   戻して保存し、以降の編集を受け付けるようにする(ロック解除の一手間)。 */
async function unlockCompletedForEdit(x){
 if(!(await confirmModal({message:`このデータ(${x.basic?.lotNo||x.id})はすでに完了しています。\n再編集すると「編集中」の状態に戻り、内容を変更できるようになります。\nよろしいですか？`,confirmLabel:'再編集する'})))return false;
 x.status='編集中';x.updatedAt=nextStamp(x);
 await reliablePut(waiting(x));shareRecord(x);   // ほかの PC にも「編集中」と見せる（§9.876）
 return true;
}
// データ一覧からの再開もAccess経由の参照データ取得(loadMeasurementContext)を
// 伴うため、以前は待機表示が一切出ないまま無音で待たされていた。他の
// 測定画面オープン経路と同様に待機表示を出す(こちらは検索を伴わない
// 単発の読込のためステップ表示は使わない)。
function resumeRecordFromList(x){return async()=>{
 if(await WL.measureHooks.through('resumeRecordFromList',x)===false)return;  // 関門（編集モードか）§9.352
 try{
  /* 他のPCで保存された続き(§9.91)。**開く前にこの端末へ取り込む**
     ——取り込まないと編集した内容の保存先が無い。共有側のほうが新しい
     場合も同じで、古い手元の内容で上書きしてしまわないよう取り直す。 */
  if(x.remoteOnly||x.remoteNewer){
   showWaiting('別のPCで保存された内容を取り込んでいます',
     `ロット ${x.basic?.lotNo||x.id}`,'共有データベースから取得しています');
   await WL.base.nextPaint();
   try{
    x=await importRemoteRecord(x.id);
    if(!unsent(x))showToast('別のPCの続きを取り込みました',String(x.basic?.lotNo||x.id),4000);
   }catch(e){
    hideSaveOverlay();
    showToast('取り込めませんでした',e?.message||String(e),8000);return;
   }
  }
  if(!requireEquipmentBeforeMeasurement(x.source||x.snapshot?.source||null))return;
  if(x.status==='完了'&&!await unlockCompletedForEdit(x))return;
  showWaiting('編集画面を準備しています',`ロット ${x.basic?.lotNo||x.id} の内容を復元中`,'保存済みの参照データを読み込んでいます');
  await WL.base.nextPaint();
  S.measure=WL.measureView.ensureMeasureShape(x);S.current=x.source||x.snapshot?.source||null;WL.measureView.renderMeasurement();
  const recordModal=$('#recordModal'),measureModal=$('#measureModal');if(recordModal)recordModal.hidden=true;if(measureModal)measureModal.hidden=false;
  await loadMeasurementContext(false);updateCourseGuard();
  showToast('編集中データを再開しました',String(x.basic?.lotNo||x.id));
 }catch(error){console.error('resume failed',error);showToast('再開できませんでした',error?.message||String(error),8000)}
 finally{hideSaveOverlay()}
}}
/* **測った値**（測定値・丈別データ・母材入力・作業時間）が1つでもあるか。オペレータ・操業データまで数えるのは`hasInput()`。 */
function recordHasAnyInput(x){
 const meas=x.measurements||{};
 if(Object.values(meas).some(grid=>Array.isArray(grid)&&grid.some(row=>Array.isArray(row)&&row.some(v=>String(v??'').trim()!==''))))return true;
 if((x.product?.rows||[]).some(r=>r&&Object.values(r).some(v=>String(v??'').trim()!=='')))return true;
 if(Object.values(x.mother||{}).some(v=>String(v??'').trim()!==''))return true;
 if(x.workTime?.startAt||x.workTime?.endAt)return true;
 return false;
}
/* 聞かずに消してよいのは、**何も入っていないと分かっている**記録だけ（仕掛を開いただけで自動保存された物・§9.881）。
   操業データだけでも入っていれば聞く。別の PC が続きを入れた記録（`remoteNewer`）は、この PC の中身が空でも聞く。 */
const eraseFreely=x=>!hasInput(x)&&!x.remoteNewer;
/* 間違えて消したときの戻し方（§9.880）。共有に在った中身だけが、消した後も控えとして残る。 */
const eraseWord=x=>x&&onlyHere(x)?'共有に送れていない入力があります。その分は、消すと戻せません。'
 :'間違えて消したときは、測定データ一覧でロット番号を検索すると、控えから戻せます。';
function confirmDeleteRecord(x){
 const summary=`<div class="delete-confirm-summary"><div class="delete-confirm-row"><span>ロット番号</span><b>${esc(x.basic?.lotNo||x.id)}</b></div><div class="delete-confirm-row"><span>状態</span><b>${esc(x.status||'編集中')}</b></div><div class="delete-confirm-row"><span>検査番号</span><b>${esc(x.basic?.inspectionNo||'-')}</b></div><div class="delete-confirm-row"><span>更新日時</span><b>${esc(x.updatedAt?new Date(x.updatedAt).toLocaleString('ja-JP'):'-')}</b></div></div><p class="delete-confirm-warning">入力済みの測定値も含めて削除します。共有からも消え、ほかの PC の一覧からもなくなります。${eraseWord(x)}</p>`;
 return confirmModal({title:'この測定データを削除しますか？',bodyHtml:summary,confirmLabel:'削除する',danger:true});
}
/* ---------- 「⋯」の中の削除(§9.221 ⑤、利用者の指示) ----------
   「『帳票』と『削除』が近く、かなり危ないです。削除ボタンは完了品からは
    消して、編集中のものは削除に行くまでにプルダウン的な2クリック必要な
    安全設計されたボタンに変更してください」。

   以前は`[続きから再開][帳票][削除]`が**隣り合って常時出ていた**。
   帳票は日に何度も押すもの、削除は取り消せないものなので、
   **危ない操作を主要動線に置かない**（§5）に反していた。

   いまは操作列は`[開く][帳票][⋯]`で、削除は`⋯`の中の1段目——**2クリック
   必要**になる。**押せるのに何も起きないボタンは残さない**（§4）ので、
   消せない行では削除を`disabled`にし、**理由を文字で**添える
   （スケジュールの行メニューと同じ作法・§9.207）。 */
let recordRowMenuEl=null;
/* 閉じる道は`WL.popMenu`の1本（§9.448）。外クリック・Escの配線は土台が持ち、
   ここは**控えを空へ戻して器を消す**だけ。
   **持ち主の`⋯`の上では閉じない**のも土台の`owner`が受け持つ——ここで
   閉じると直後の`click`がそのまま開き直すので、`openRecordRowMenu()`の
   「同じボタンなら閉じる」分岐へ一度も入らない（押した本人には
   「もう一度押しても閉じない」と見える）。 */
function closeRecordRowMenu(){
 if(!recordRowMenuEl)return;
 const el=recordRowMenuEl,owner=el._owner;
 recordRowMenuEl=null;
 if(owner)owner.setAttribute('aria-expanded','false');
 WL.popMenu.close();
 el.remove();
}
/* 削除できない理由。**判定は1箇所**——ボタンの出し分けと、押したときの
   断りが別々だと片方だけ直った状態が作れる。 */
function recordDeleteBlockReason(x){
 if(WL.base.inBrowser())return '測定データを消せるのは、サーバー役の PC の画面だけです。';
 if((window.accessMode?.mode||'edit')!=='edit')return '閲覧モードでは端末内のデータを消せません。';
 if(x.remoteOnly)return '別のPCで保存された内容です。この端末には実体が無いので、消す場合はそのPCから操作してください。';
 if(x.status==='完了')return '完了したデータはこの一覧からは消せません。測り直すときは「内容を開く」から再開してください。';
 return '';
}
function openRecordRowMenu(btn,x){
 if(recordRowMenuEl&&recordRowMenuEl._owner===btn){closeRecordRowMenu();return}
 closeRecordRowMenu();
 const why=recordDeleteBlockReason(x);
 const el=document.createElement('div');
 el.className='wl-menu rec-row-menu';
 /* 削除が押せないときは器そのものへ焦点を移す（理由を読ませたい）。
    **`tabindex`が無いと`focus()`は何もしない**ので、器にも受け口を置く。 */
 el.tabIndex=-1;
 el.innerHTML=`<div class="rrm-head">${esc(x.basic?.lotNo||x.id)}</div>
  <button type="button" class="rrm-item is-danger" role="menuitem"${why?' disabled':''}>この測定データを削除
   ${why?`<small class="rrm-why">${esc(why)}</small>`:`<small class="rrm-why">${eraseFreely(x)?'何も入っていないので、聞かずに消します。':'次の画面でもう一度確かめます。'}</small>`}</button>`;
 document.body.append(el);
 /* **開いた器を必ず控える。** ここを書き忘れると`recordRowMenuEl`はnullの
    ままなので、`closeRecordRowMenu()`は先頭の`if(!recordRowMenuEl)return`で
    引き返し、外クリック・Esc・自ボタンの**どれでも閉じられない**——
    しかも押すたびにDOMへ積み上がる（実機で「どうやっても消えない」と
    報告された。実測: `⋯`を2回押すと`.rec-row-menu`が2枚）。
    **`tests/test_recdel.js`は素通りしていた**——開いたことしか見ておらず、
    2回目を開く前に自分で`remove()`していたため。開いた控えと画面の器が
    同じものかは、**閉じる操作で確かめること**。 */
 recordRowMenuEl=el;
 el._owner=btn;btn.setAttribute('aria-expanded','true');
 /* 置き場所・外クリック・Esc・矢印キー・`role`は`WL.popMenu`の1箇所（§9.448）。
    **器の外(body直下)へ`fixed`で出す**（§9.201。一覧は`overflow:auto`なので
    中に置くと切り落とされる）。 */
 WL.popMenu.open(el,{anchor:btn,owner:btn,onClose:closeRecordRowMenu});
 const del=el.querySelector('.rrm-item');
 if(!why)del.onclick=async ev=>{
  ev.stopPropagation();closeRecordRowMenu();
  const proceed=eraseFreely(x)||await confirmDeleteRecord(x);
  if(proceed){await reliableDelete(x.id);await refreshDraftCount();await refreshRecordList()}
 };
 (why?el:del).focus?.();
}
/* 分割(条割変更)が実際に行われたかどうか: splitGroupsが2ロット以上に
   分かれている場合のみ「分割あり」とする(単一ロットのデフォルト値は分割なし扱い)。 */
function recordSplitLabel(x){return Array.isArray(x.settings?.splitGroups)&&x.settings.splitGroups.length>1?'あり':'-'}

/* ============================================================
   データ一覧の列（§9.162）
   ------------------------------------------------------------
   **列の設定は仕掛一覧・タイムラインの内容欄と同じパネルで触る**
   （§9.120の差し替え口）。設定画面を新しく作らない——覚えることが2倍に
   なり、片方にしか無い機能ができる。並び・出す/出さない・幅・表示名・
   書式・読み替え・計算式は、すべて**列レイアウトマスタ**（対象
   `records:list`）に乗る。

   列の鍵は**画面に出ている日本語の項目名**にする（仕掛一覧と同じ作法）。
   英字のキーにすると、計算式が`[lotNo]`のようになって書いた本人以外に
   読めない。**同じ名前を2つ作らないこと**（§9.113。列は名前で引く）。

   既定で出す15列と並びは**今までと同じ**。残り28列は候補として並ぶだけ
   なので、設定を保存していない端末の見え方は1つも変わらない。
   ============================================================ */
const RECORD_LIST_TARGET='records:list';
/* 日付時刻は**その端末の時計の値**を`yyyy-MM-dd HH:mm:ss`にしてから渡す。
   保存値はISO（末尾Z＝協定世界時）なので、生のまま書式へ渡すと時差のぶん
   ずれた時刻が出る。ここで地方時へ寄せておけば、書式・読み替えのどちらも
   画面に出ている時刻そのものを見られる。 */
function recordLocalStamp(v){
 if(!v)return '';
 const d=new Date(v);
 if(Number.isNaN(d.getTime()))return String(v);
 const p=n=>String(n).padStart(2,'0');
 return `${d.getFullYear()}-${p(d.getMonth()+1)}-${p(d.getDate())} `
      +`${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
}
const RECORD_DT_FORMAT={kind:'datetime',pattern:'yyyy/MM/dd HH:mm:ss'};
/* 1行＝1列。
     k     …列の名前（＝鍵）           def  …既定で出すか
     track …自動のときの幅（CSSの1マス） get  …生の値（書式・読み替えはこれに当たる）
     fmt   …既定の書式（利用者が指定したらそちらが勝つ）
     cell  …生の値だけでは足りない列の描き方   note …出どころ・作り方の一言 */
const RECORD_COLUMNS=[
 {k:'状態',k2:'status',def:1,track:'minmax(168px,.5fr)',cell:'status',
  get:x=>WL.base.statusLabel(x.status),short:x=>WL.base.statusShortLabel(x.status),
  note:'未同期・別のPCの印もこの列に出ます（この列を消すと印も出ません）。'},
 {k:'ロット番号',def:1,track:'minmax(104px,1fr)',cell:'lot',cls:'primary',
  get:x=>x.basic?.lotNo||x.id,note:'押すとLotDspをこのロット番号で開きます。'},
 {k:'検査番号',def:1,track:'minmax(78px,.7fr)',get:x=>x.basic?.inspectionNo},
 {k:'製造材質',def:1,track:'minmax(72px,.7fr)',get:x=>x.basic?.mfgMaterial},
 {k:'製造板厚',def:1,track:'minmax(68px,.6fr)',cls:'secondary',
  get:x=>x.basic?.mfgThickness,fmt:{kind:'number',decimals:3}},
 {k:'用途名',def:1,track:'minmax(84px,1fr)',cls:'secondary',get:x=>x.basic?.purposeName},
 {k:'コース',def:1,track:'minmax(84px,.9fr)',cls:'secondary',origin:'calc',
  get:x=>x.basic?.residualCourse||x.basic?.course||x.basic?.designCourse,
  note:'残仕掛→実績→設計の順に、値のあるものを出します（3つとも別の列として選べます）。'},
 {k:'オペレータ',def:1,track:'minmax(78px,.8fr)',cls:'secondary',get:x=>x.settings?.operator},
 {k:'検査員',def:1,track:'minmax(70px,.7fr)',cls:'secondary',get:x=>x.settings?.inspector},
 {k:'作業人数',def:1,track:'minmax(68px,.4fr)',cls:'secondary',
  get:x=>{const v=x.settings?.crewSize;return v&&v!=='-'?v:''},fmt:{kind:'text',suffix:'名'}},
 {k:'分割',def:1,track:'minmax(58px,.4fr)',cls:'secondary',origin:'calc',
  get:x=>recordSplitLabel(x)==='あり'?'あり':'',note:'子ロットが2つ以上あるとき「あり」。'},
 {k:'作業開始時刻',def:1,track:'minmax(160px,0)',tag:'time',
  get:x=>recordLocalStamp(x.workTime?.startAt),fmt:RECORD_DT_FORMAT},
 {k:'更新日時',def:1,track:'minmax(160px,0)',tag:'time',
  get:x=>recordLocalStamp(x.updatedAt),fmt:RECORD_DT_FORMAT},
 {k:'実作業時間',def:1,track:'minmax(84px,.5fr)',cls:'record-duration',origin:'calc',
  get:x=>{const ms=WL.base.durationMs(x);return ms==null?'':WL.base.formatDuration(ms)},
  note:'作業開始時刻と終了時刻の差。どちらかが未記録なら空欄です。'},
 /* ---- ここから下は既定で出さない候補 ---- */
 /* 「どのPC・どのIDが編集したデータか」(§9.180)。**入力を始めた人・端末と、
    最後に保存した人・端末を別の列にする**——測定は別のPCで続きを開ける
    (§9.91)ので、1つにまとめると誰の作業か分からなくなる。
    出どころは分類「計算・操作」（元データの項目ではなく、この画面が
    記録している値）。 */
 {k:'入力開始者',track:'minmax(84px,.8fr)',cls:'secondary',origin:'calc',
  get:x=>x.createdBy||x.sharedCreatedBy||'',
  note:'この測定データを最初に作った利用者ID。別のPCで続きを開いても変わりません。'},
 {k:'入力開始端末',track:'minmax(96px,.9fr)',cls:'secondary',origin:'calc',
  get:x=>x.createdPc||x.sharedCreatedPc||'',
  note:'この測定データを最初に作った端末（PC）名。'},
 {k:'入力開始日時',track:'minmax(160px,0)',tag:'time',origin:'calc',
  get:x=>recordLocalStamp(x.createdAt||x.sharedCreatedAt),fmt:RECORD_DT_FORMAT,
  note:'この測定データを最初に作った日時。'},
 {k:'最終更新者',track:'minmax(84px,.8fr)',cls:'secondary',origin:'calc',
  get:x=>x.sharedUpdatedBy||'',
  note:'共有DBへ最後に保存した利用者ID（共有された記録から読みます）。'},
 {k:'最終更新端末',track:'minmax(96px,.9fr)',cls:'secondary',origin:'calc',
  get:x=>x.sharedUpdatedPc||'',
  note:'共有DBへ最後に保存した端末（PC）名。'},
 {k:'作業終了時刻',track:'minmax(160px,0)',tag:'time',
  get:x=>recordLocalStamp(x.workTime?.endAt),fmt:RECORD_DT_FORMAT},
 {k:'鋳造番号',get:x=>x.basic?.castingNo},
 {k:'引当番号',get:x=>x.basic?.allocationNo},
 {k:'オーダー番号',get:x=>x.basic?.orderNo},
 {k:'オーダー材質',get:x=>x.basic?.orderMaterial},
 {k:'オーダー調質',get:x=>x.basic?.orderTemper},
 {k:'オーダー板厚',get:x=>x.basic?.orderThickness},
 {k:'オーダー板幅',get:x=>x.basic?.orderWidth},
 {k:'オーダー板丈',get:x=>x.basic?.orderLength},
 {k:'製造調質',get:x=>x.basic?.mfgTemper},
 {k:'製造板幅',get:x=>x.basic?.mfgWidth},
 {k:'製造板丈',get:x=>x.basic?.mfgLength},
 {k:'用途コード',get:x=>x.basic?.purposeCode},
 {k:'取引先',track:'minmax(96px,1fr)',get:x=>x.basic?.customer},
 {k:'納入先',track:'minmax(96px,1fr)',get:x=>x.basic?.delivery},
 {k:'設計_設備ｺｰｽ',get:x=>x.basic?.designCourse},
 {k:'実績_設備ｺｰｽ',get:x=>x.basic?.course},
 {k:'残仕掛設備ｺｰｽ',get:x=>x.basic?.residualCourse},
 {k:'BOX設計_設備名',get:x=>x.basic?.equipment},
 /* 仕掛の列の名前の列は**仕掛の値**（測定画面で元幅を直しても、ここは取り込んだ設計値・§9.637）。 */
 {k:'BOX実績_板幅',get:x=>x.settings?.designBase?.originalWidth??x.basic?.originalWidth},
 {k:'BOX設計_横割数',get:x=>x.basic?.boxHorizontalCount},
 {k:'BOX設計_縦割数',get:x=>x.basic?.boxVerticalCount},
 {k:'使用設備',track:'minmax(96px,.8fr)',
  get:x=>x.registeredEquipment||x.settings?.registeredEquipment||'',
  note:'測定したPCに登録されている設備名です（仕掛データの設備ではありません）。'},
 {k:'入力内容',track:'minmax(120px,.8fr)',get:x=>x.settings?.measureType},
 {k:'条数（設定）',get:x=>x.settings?.horizontalCount,
  note:'測定画面の①準備で決めた条数です。'},
 /* 設計値を直した記録（§9.637）。字は`WL.designFix.textOf()`の1箇所（帳票の「設計値の変更」と同じ答え）。 */
 {k:'設計値の変更',get:x=>WL.designFix?WL.designFix.textOf(x):'',
  note:'測定画面で丈数・条数・元幅を設計（仕掛の値）から変えたときの「設計→使った値（理由）」です。'},
 {k:'NG回数',get:x=>{const n=Number(x.settings?.ngCount||0);return n>0?String(n):''},
  fmt:{kind:'text',suffix:'回'}},
 /* **通した完了は、あとからも読めること**（§9.319-A）。押した瞬間のトーストは
    消えるので、記録へ残した印をここへ出す——読める場所が無い印は、残して
    いないのと同じ（§4）。**既定では出さない**（`def`を付けない）——いま見て
    いる一覧を勝手に1列増やさない（§9.132）。 */
 {k:'完了時の公差外',track:'minmax(140px,1fr)',origin:'calc',
  get:x=>{const w=x.settings?.completedWithNg;
   return w&&w.total?`${w.total}件（${(w.items||[]).map(i=>i.name).filter(Boolean).join('、')}）`:''},
  note:'公差・基準の外に出ている値があることを確認したうえで完了した記録です。'
       +'直してから完了し直すと消えます。'},
 {k:'同期',origin:'calc',get:x=>syncSay(x)[0],
  note:'バックアップDB（db/records.sqlite3）へ送れているかです。'},
 {k:'データID',track:'minmax(150px,0)',get:x=>x.id,
  note:'この測定データの内部の識別子です。'},
];
const RECORD_COL_BY_KEY=new Map(RECORD_COLUMNS.map(c=>[c.k,c]));
/* 値を持たない列。仕掛一覧の`#`・ボタン列と同じ扱い。 */
const RECORD_VIRTUAL={
 '#':{label:'#（行番号）',head:'#',note:'絞り込んだあとの並びで数えた番号です。'},
};
/* 操作の列は持たない（§9.558、利用者の指示「変更内容はCが良いです。1つずつしか選ばない工程でもあり、
   選ぶ→操作したい内容が表示という流れで特に迷うことはないので」）。行を押して選び、選んだ1件の操作は
   一覧の下の帯（`#recordActionBar`・`renderRecordActionBar()`）が大きく出す——行の高さはそのまま、
   列が器より広くなるのは表示列を増やしたときだけになる。保存済みの並びに残る`__actions__`は
   候補に無いので読み飛ばす（`recordAllColumnKeys()`の`known`）。 */
const RECORD_VIRTUAL_TRACK={'#':'minmax(44px,0)'};
/* 既定の並びと、既定で出す列。**今までの15列から操作の列を除いた14列**（§9.558）。 */
const RECORD_DEFAULT_ORDER=['#',...RECORD_COLUMNS.map(c=>c.k)];
const RECORD_DEFAULT_VISIBLE=new Set(RECORD_COLUMNS.filter(c=>c.def).map(c=>c.k));

/* 候補の全列。**同じ名前を2つ並べない**（§9.113）ので、ここで1回だけ落とす。 */
function recordAllColumnKeys(){
 const l=WL.columnLayout.get(RECORD_LIST_TARGET),seen=new Set(),out=[];
 const known=k=>RECORD_COL_BY_KEY.has(k)||!!RECORD_VIRTUAL[k]||!!(l.formulas||{})[k];
 const push=k=>{if(k&&!seen.has(k)){seen.add(k);out.push(k)}};
 (l.order||[]).forEach(k=>{if(known(k))push(k)});
 RECORD_DEFAULT_ORDER.forEach(push);
 Object.keys(l.formulas||{}).forEach(push);
 return out;
}
/* **一度も保存していない端末の「隠す列」**。列レイアウトマスタのhiddenは
   空なので、そのまま使うと候補44列が全部出る。判定は
   ①一覧（recordVisibleColumnKeys）②設定パネル（initialHidden）
   ③見出しから初めて保存する瞬間（recordPersistColumns）の3箇所が見るので、
   **1つの関数が答える**——別々に書くと、幅を1回引いただけで見覚えの無い
   29列が並ぶ、という形でずれが出る。 */
function recordInitialHidden(keys,l){
 const v=l||WL.columnLayout.get(RECORD_LIST_TARGET);
 return (v.order||[]).length?(v.hidden||[])
        :(keys||recordAllColumnKeys()).filter(k=>!RECORD_DEFAULT_VISIBLE.has(k));
}
/* いま出す列。**一度も保存していない端末は既定の15列**。 */
function recordVisibleColumnKeys(){
 const l=WL.columnLayout.get(RECORD_LIST_TARGET),keys=recordAllColumnKeys();
 const hide=new Set(recordInitialHidden(keys,l));
 return keys.filter(k=>!hide.has(k));
}
/* いま画面に出ている見出しの幅。設定パネル（幅を「手で決める/固定」へ
   切り替えるときの初期値）と右クリックメニュー（いまの幅で固定する）の
   両方が同じものを見る。 */
function recordHeadCellWidth(k){
 const el=document.querySelector(`#recordList .record-list-head [data-col="${CSS.escape(k)}"]`);
 return el?el.getBoundingClientRect().width:0;
}
/* 見出しからの保存（列幅・右クリックメニュー）。**触った項目だけを送る**
   （§9.212 ②③）ので、渡していない設定は消えない。材料は**保存済み**から
   取ること——`get()`は列の設定パネルの未保存の下書きを含む。
   `hidden`は`recordInitialHidden()`を通す——並びを初めて保存する瞬間に
   種まきしないと、次の描画から候補44列が全部並ぶ。 */
async function recordPersistColumns(patch){
 const cur=WL.columnLayout.saved(RECORD_LIST_TARGET);
 const keys=recordAllColumnKeys();
 const known=(cur.order||[]).filter(k=>keys.includes(k));
 await WL.columnLayout.patch(RECORD_LIST_TARGET,{
  order:[...known,...keys.filter(k=>!known.includes(k))],
  hidden:recordInitialHidden(keys,cur),...patch});
}
function recordColumnLabel(k){
 const n=(WL.columnLayout.get(RECORD_LIST_TARGET).names||{})[k];
 if(n)return n;
 if(RECORD_VIRTUAL[k])return RECORD_VIRTUAL[k].head||RECORD_VIRTUAL[k].label;
 return k;
}
/* CSSグリッドのトラック。引いている最中だけ、掴んだ列を実寸へ差し替える。 */
function recordTracksCss(keys,liveKey,liveWidth){
 return keys.map(k=>(k===liveKey?liveWidth+'px':recordColumnTrack(k))).join(' ');
}
/* 右クリックメニューに出す呼び名。見出しは狭いので`#`のような短い字を
   使うが、メニューでは「#（行番号）」のように何の列かが分かる側を出す。 */
function recordColumnFullLabel(k){
 const n=(WL.columnLayout.get(RECORD_LIST_TARGET).names||{})[k];
 if(n)return n;
 return RECORD_VIRTUAL[k]?RECORD_VIRTUAL[k].label:k;
}
function recordColumnTrack(k){
 const w=WL.columnLayout.width(RECORD_LIST_TARGET,k);
 if(w)return w+'px';
 const c=RECORD_COL_BY_KEY.get(k);
 if(k==='状態'&&WL.recordKept.pendingIds().length)return 'minmax(248px,.5fr)';   // 「入れ替わり」の札の席
 return (c&&c.track)||RECORD_VIRTUAL_TRACK[k]||'minmax(96px,.7fr)';
}
/* 1件を「列名→生の値」の平らな形にする。計算式もこの形の上で動くので、
   式は`[製造板厚] * 2`のように**画面に出ている項目名**で書ける。 */
function recordRowView(x,index){
 const v={};
 RECORD_COLUMNS.forEach(c=>{v[c.k]=c.get(x)});
 if(index!=null)v['#']=String(index+1);
 return v;
}
/* 1セルの文字。**読み替え→書式→生の値**の順は一覧と同じ関数が持つ。
   利用者が書式を指定していないときだけ、列が持つ既定の書式を使う。 */
function recordCellText(k,raw,view){
 const fmt=WL.columnLayout.format(RECORD_LIST_TARGET,k);
 const rule=WL.columnLayout.rule(RECORD_LIST_TARGET,k);
 const c=RECORD_COL_BY_KEY.get(k);
 /* 表示の値で見る読み替え（§9.474）にも効くよう、列の見え方を渡す（§9.479）。書式が無い列は列の既定。 */
 return WL.cellFormat.cell({raw,format:fmt||(c&&c.fmt)||null,rule,row:view,column:k,
  view:WL.cellFormat.viewOf(RECORD_LIST_TARGET,{format:kk=>(RECORD_COL_BY_KEY.get(kk)||{}).fmt||null})});
}

function renderRecordListRows(){
 const list=$('#recordList'),items=sortedFilteredRecords();
 if(!list)return;
 /* **描き直す前に行メニューを閉じる**（§9.222 ①）。一覧は15分ごとの
    自動同期でも作り直されるので、開いたままだと控えの`_owner`が
    **切り離された古いボタン**を指す——外クリックとEscは効くが、
    「同じボタンなら閉じる」分岐は当たらないので、押すと閉じて即開き直す
    ちらつきになる。 */
 closeRecordRowMenu();
 const currentLot=WL.base.normalizedLot(S.current?pick(S.current,'lotNo'):'');
 const keys=recordVisibleColumnKeys();
 const layout=WL.columnLayout.get(RECORD_LIST_TARGET);
 /* 幅は**JSがCSS変数へ入れる**。列の数と幅は設定で変わるので、
    CSSに書いておける形ではない。 */
 list.style.setProperty('--rec-cols',recordTracksCss(keys));
 /* 見出しは**掴める**（右端を引いて幅）・**右クリックできる**（列の出し入れ）。
    仕掛一覧と同じ道具をそのまま使う（§9.164）。閲覧モードは列レイアウト
    マスタへ保存できないので、取っ手ごと出さない——押せるのに何も起きない
    ものを残さない（§9.120）。 */
 const editable=recordColumnsEditable();
 const head=`<div class="record-list-head">`
  +keys.map(k=>{
    const t=recordColumnLabel(k);
    const tip=editable
     ?`${t}｜幅: ${WL.columnWidthModeLabel[WL.columnLayout.widthMode(RECORD_LIST_TARGET,k)]||''}`
      +`（右端をドラッグで変更／ダブルクリックで自動へ）｜右クリックで列の出し入れ`
     :t;
    /* 見出しの揃えは`WL.columnAlign`の1箇所が答える（§9.239 ④）。
       既定は中央で、値の揃えとは別に持つ。 */
    return `<span class="${WL.columnAlign.headClass(RECORD_LIST_TARGET,k)}" data-col="${esc(k)}" title="${esc(tip)}">${esc(t)}`
      +(editable?'<i class="col-resize" title="ドラッグで列幅を調整（ダブルクリックで自動へ戻す）" aria-hidden="true"></i>':'')
      +'</span>';
   }).join('')
  +`</div>`;
 list.innerHTML=(recordListState.notice||'')+recordGapHtml()+WL.recordKept.missedHtml()+WL.recordKept.unlistedHtml(recordListState.query,items.length)+head;
 bindRecordHeadTools(list,keys);
 if(!items.length){
  const q=recordListState.query;
  /* 0件の理由は「絞り込みに当たらない」「そもそも読めていない」で別物
     （§9.107）。開いた側が渡した文言をそのまま出す。 */
  list.insertAdjacentHTML('beforeend',q
   ?`<div class="record-empty"><b>「${esc(q)}」に一致するデータはありません。</b><button id="recordEmptyClearSearch" type="button">絞り込みを外す</button></div>`
   :(recordListState.emptyHtml||'<div class="record-empty">表示できるデータがありません。</div>'));
  const clearBtn=$('#recordEmptyClearSearch');
  if(clearBtn)clearBtn.onclick=()=>{recordListState.query='';const search=$('#recordSearch');if(search)search.value='';renderRecordListRows()};
  return finishRecordList(items);
 }
 /* 計算式で作った列（§9.111 ⑦）。**式が通ったものだけ**当てる。 */
 const calc=new Map();
 keys.forEach(k=>{const src=(layout.formulas||{})[k];
  if(src&&src.trim()&&WL.formula?.check(src).ok)calc.set(k,WL.formula.compile(src))});

 items.forEach((x,index)=>{
  WL.measureView.ensureMeasureShape(x);
  const same=currentLot&&WL.base.normalizedLot(x.basic?.lotNo)===currentLot;
  const row=document.createElement('article');
  const resume=resumeRecordFromList(x),isDone=x.status==='完了',isNg=x.status==='測定値NG';
  const view=recordRowView(x,index);
  const syncSt=x.syncState?.status||'pending';
  const [syncWord,syncWhy]=syncSay(x);
  const syncBadge=syncSt==='synced'?'':`<span class="record-sync-badge record-sync-${syncSt}" title="${esc(syncWhy)}">${syncWord}</span>`;
  /* 他のPCで保存されたもの(§9.91)。開くとこの端末へ取り込む。 */
  /* 「新しい版あり」は**誰がどこで保存したか**まで言う（§9.208 ⑤）。
     「新しい版がある」とだけ書かれていたため、自分で保存しただけのときも
     何が起きたのか読み取れなかった（判定そのものの不具合と合わせて、
     「自分のデータなのに印が付く」という報告になった）。 */
  const remoteWho=[x.remoteUpdatedBy,x.remoteUpdatedPc].filter(Boolean).join(' @ ');
  const remoteBadge=x.remoteOnly?`<span class="record-remote-badge" title="別のPC(${esc(x.registeredEquipment||'設備不明')})で保存された内容です。開くとこの端末へ取り込みます。">別のPC</span>`
    :x.remoteNewer?`<span class="record-remote-badge is-newer" title="共有DBに、この端末より新しい版があります${remoteWho?'（'+esc(remoteWho)+'）':''}。最終保存 ${esc(recordLocalStamp(x.remoteUpdatedAt)||x.remoteUpdatedAt||'')}。開くとそちらの内容を取り込みます。">新しい版あり</span>`:'';
  row.className='record-list-row'+(same?' is-same-lot':'');
  row.tabIndex=0;
  /* 列幅を決め打ちする以上、**入り切らない値には生の値のtitleを必ず付ける**
     （§9.94の一覧と同じ約束）。付けないと、切れた値はどこからも読めない。 */
  row.innerHTML=keys.map(k=>{
   /* **どのセルにも`data-col`を付ける**（§9.104）。以前は操作・状態・
      ロット番号の3つだけ付いておらず、列を鍵にする仕組み（一時的な色・
      揃え）がその3列だけ効かなかった——見出しは塗られるのに本文が
      塗られない、という気づきにくい食い違いになる。 */
   const c=RECORD_COL_BY_KEY.get(k);
   const fx=calc.get(k);
   const raw=fx?fx.run(view):(k==='#'?view['#']:(c?c.get(x):''));
   const out=recordCellText(k,raw,view);
   /* 列の既定の短い字（`short`）は**何も設定していない列だけ**。作り方の式も設定のうち（§9.489）——
      入れていないと、状態の列に式を入れても元の字のまま出る。 */
   const noSetting=!fx&&!WL.columnLayout.format(RECORD_LIST_TARGET,k)&&!WL.columnLayout.rule(RECORD_LIST_TARGET,k);
   const text=(noSetting&&c&&c.short)?c.short(x):out.text;
   const shown=String(text??'').trim()||'-';
   const cls=['record-list-cell',c&&c.cls,WL.columnAlign.cellClass(RECORD_LIST_TARGET,k),
              out.color?'cell-'+out.color:''].filter(Boolean).join(' ');
   if(c&&c.cell==='status')
    return `<div class="${cls}" data-col="${esc(k)}"><span class="rp-status-badge${WL.base.statusClass(x.status)?' '+WL.base.statusClass(x.status):''}" title="${isNg?'NG回数 '+(x.settings?.ngCount||0)+'回':esc(WL.base.statusLabel(x.status))}">${esc(shown)}</span>${syncBadge}${remoteBadge}${WL.recordKept.chipHtml(x.id)}</div>`;
   if(c&&c.cell==='lot')
    return `<div class="${cls}" data-col="${esc(k)}"><button type="button" class="lot-dsp-link grid-lot-link" title="${esc(shown)} ／ クリックでLotDspをこのロット番号で開きます">${esc(shown)}</button></div>`;
   const inner=(c&&c.tag==='time')?`<time>${esc(shown)}</time>`:esc(shown);
   return `<div class="${cls}" data-col="${esc(k)}" title="${esc(shown)}">${inner}</div>`;
  }).join('');
  const recLotBtn=row.querySelector('.grid-lot-link');
  if(recLotBtn)recLotBtn.onclick=e=>{e.preventDefault();e.stopPropagation();WL.base.openLotDsp(x.basic?.lotNo,x.basic?.castingNo,WL.lotDspTab.get())};
  /* 押すと選ぶ（1件だけ）。選んだ1件の操作は下の帯が出す（§9.558）。焦点が来ても選ぶ（↑↓で動かせる）。 */
  row.dataset.recId=x.id;
  row.setAttribute('role','row');
  row.setAttribute('aria-selected',String(recordListState.selected===x.id));
  if(recordListState.selected===x.id)row.classList.add('is-selected');
  row.onclick=e=>{if(e.target.closest('.grid-lot-link'))return;selectRecordRow(x.id);if(document.activeElement!==row)row.focus({preventScroll:true})};
  row.onfocus=()=>{if(recordListState.selected!==x.id)selectRecordRow(x.id)};
  // ダブルクリックは編集再開ではなく帳票プレビューへの遷移とする(編集は下の帯の「再開/開く」から明示的に行う)。
  row.ondblclick=e=>{if(!e.target.closest('.grid-lot-link')&&typeof openReportForRecord==='function')openReportForRecord(x.id)};
  row.setAttribute('aria-label',(isDone?'内容を開く':'続きから再開')+' '+(x.basic?.lotNo||x.id));  /* 読み上げは長い呼び名のまま（画面の文字数の制約が無い） */
  row.onkeydown=e=>onRecordRowKey(e,row,resume);
  list.append(row);
 });
 finishRecordList(items);
}
/* 一覧を描いたあとの仕上げ（下の帯・件数・上の入口）。**0件でも必ず通す**（§9.869）——飛ばすと、
   前に選んだ記録の「再開する」が残り、控えだけが残ったロットへの入口も出ない。 */
function finishRecordList(items){
 if(recordListState.selected&&!items.some(x=>x.id===recordListState.selected))recordListState.selected=null;
 renderRecordActionBar();
 const result=$('#recordSearchResult');
 if(result)result.textContent=recordCountText(items.length,recordListState.items.length);
 renderRecordScopeBtn();WL.recordKept.paintEntry();WL.recordKept.bindUnlisted($('#recordList'));
}
/* ---------- 選んだ1件と、その操作の帯（§9.558、利用者の指示「変更内容はCが良いです。1つずつしか選ばない
   工程でもあり、選ぶ→操作したい内容が表示という流れで特に迷うことはないので」） ----------
   行の中の小さなボタン（34×19px・12px）をやめ、行を押して選ぶ→下の帯に**選んだ1件の名前と操作**を
   標準の大きさ（`--ctl-h`）で出す。行の高さは変えない。帯の高さは選ぶ前後で変えない（場所を動かさない）。 */
const RECORD_BAR_META=['状態','使用設備','更新日時'];
function selectRecordRow(id){
 recordListState.selected=id;
 document.querySelectorAll('#recordList .record-list-row').forEach(r=>{
  const on=r.dataset.recId===id;r.classList.toggle('is-selected',on);r.setAttribute('aria-selected',String(on));
 });
 renderRecordActionBar();
}
/* ↑↓で選び直す（焦点が移ると選ぶ）・Enterで再開。 */
function onRecordRowKey(e,row,resume){
 if(e.key==='Enter'){e.preventDefault();resume();return}
 if(e.key!=='ArrowDown'&&e.key!=='ArrowUp')return;
 e.preventDefault();
 const next=e.key==='ArrowDown'?row.nextElementSibling:row.previousElementSibling;
 if(next&&next.classList.contains('record-list-row'))next.focus();
}
function renderRecordActionBar(){
 const bar=$('#recordActionBar');if(!bar)return;
 const x=recordListState.items.find(r=>r.id===recordListState.selected);
 bar.classList.toggle('is-on',!!x);
 if(!x){
  bar.innerHTML='<p class="rec-actbar-hint">行を押して選ぶと、ここにその測定の操作（再開・帳票・その他）が出ます。'
   +'↑↓で選び直せます。ダブルクリックで帳票を開きます。</p>';
  return;
 }
 const isDone=x.status==='完了';
 /* 字は一覧の行と同じ書き方（`recordCellText()`の1箇所）——同じ値を2つの書式で出さない */
 const view=recordRowView(x,0);
 const meta=RECORD_BAR_META.map(k=>{const c=RECORD_COL_BY_KEY.get(k);return c?String(recordCellText(k,c.get(x),view).text??'').trim():''})
  .filter(v=>v&&v!=='-');
 bar.innerHTML=`<div class="rec-actbar-what"><b>${esc(x.basic?.lotNo||x.id)}</b><small>${esc(meta.join('・'))}</small></div>`
  +`<button type="button" class="resume" title="${isDone?'このロットの内容を測定画面で開きます':'測定画面を開いて続きから再開します'}（Enter でも開けます）">${isDone?'開く':'再開する'}</button>`
  +(WL.recordKept.of(x.id).some(k=>!k.deletedAt)?'<button type="button" class="rec-kept" title="別の PC の記録と入れ替わる前の記録（控え）を、いまの記録と並べて比べます">控えと比べる</button>':'')
  +'<button type="button" class="report" title="このロットの帳票プレビューを開きます（行のダブルクリックでも開けます）">帳票</button>'
  +'<button type="button" class="rec-more" aria-haspopup="menu" aria-expanded="false" title="その他の操作（削除はこの中）">⋯ その他</button>';
 bar.querySelector('.resume').onclick=resumeRecordFromList(x);
 bar.querySelector('.report').onclick=()=>{if(typeof openReportForRecord==='function')openReportForRecord(x.id)};
 const kept=bar.querySelector('.rec-kept');
 if(kept)kept.onclick=()=>WL.recordKept.open(x.id);
 bar.classList.toggle('has-kept',WL.recordKept.isPending(x.id));   // まだ見比べていなければ、再開より先に勧める
 const more=bar.querySelector('.rec-more');
 more.onclick=()=>openRecordRowMenu(more,x);
}
/* 件数の書き方は仕掛一覧と同じ（§9.507）——絞っていなければ「全 N件」、絞っていれば「n件 / 全 N件」。
   「0 / 0件を表示」は分数の読み方を強いていた。 */
function recordCountText(shown,total){return shown===total?`全 ${total.toLocaleString()}件`:`${shown.toLocaleString()}件 / 全 ${total.toLocaleString()}件`}
/* 設備の絞り込みの入口（§9.248 ⑥）。**入口は1つ**——ツールバーの中に置き、
   いま何で絞っているか・隠している件数を**ボタン自身が名乗る**（§3・§9.199
   「畳んだ先の設定はボタンに書く」）。黙って絞ると「データが消えた」と読まれる。 */
function renderRecordScopeBtn(){
 const bar=$('#recordSearchBar');if(!bar)return;
 let btn=$('#recordScopeBtn');
 if(!btn){
  btn=document.createElement('button');
  btn.type='button';btn.id='recordScopeBtn';btn.className='record-scope-btn';
  /* 置き場は**絞り込むの群の中**（検索欄の後・件数の前・§9.507）——設備で絞るのも絞り込みの1つ。 */
  const anchor=$('#recordSearchResult');
  if(anchor)bar.insertBefore(btn,anchor);else bar.appendChild(btn);
  btn.onclick=()=>{setRecordScope(recordScope()==='all'?'mine':'all');renderRecordListRows()};
 }
 const eq=String(currentConfiguredEquipment()||'').trim();
 /* **数える相手は「設備の絞り込みだけを外した一覧」**（状態と検索は効かせた
    まま）——押したときに実際に増える行の数と一致させる。 */
 const all=recordListState.items.filter(recordMatchesView);
 if(!eq){
  /* **絞れないことを書く**（§4）——使用設備が未登録の端末では、どれが
     「この設備のもの」なのか決めようがない。押しても何も起きないボタンを
     残さない。 */
  btn.disabled=true;btn.classList.remove('is-on');
  btn.innerHTML='<b>すべての設備</b>';
  btn.title='この端末に使用設備が登録されていないため、設備では絞れません。ヘッダーの「使用設備」から登録できます。';
  return;
 }
 btn.disabled=false;
 const mine=recordScope()!=='all';
 /* **隠している件数を数える**——0件のときも出す（「絞っているのに全部
    出ている」ことが分かる）。 */
 const off=all.filter(x=>{const o=recordEquipmentOf(x);return o&&o!==eq.normalize('NFKC')}).length;
 const unknown=all.filter(x=>!recordEquipmentOf(x)).length;
 btn.classList.toggle('is-on',mine);
 btn.innerHTML=mine?`<b>${esc(eq)}</b>のみ${off?`<i>他${off}件</i>`:''}`
                   :`<b>すべての設備</b>${off?`<i>他${off}件</i>`:''}`;
 btn.title=mine
  ?`この端末の使用設備「${eq}」で測ったデータだけを出しています`
   +(off?`（他の設備の${off}件は伏せています）`:'（他の設備のデータはありません）')
   +(unknown?`。設備の記録が無い${unknown}件は伏せずに出しています。`:'。')
   +'押すとすべての設備を出します。'
  :`すべての設備のデータを出しています。押すと「${eq}」だけに絞ります。`;
}

/* 列の設定を触れるか。**判定は1箇所**——ボタン・取っ手・右クリックの
   3つが別々に判定すると、どれかだけ残って「押せるのに保存できない」に
   なる（§9.162で入れた約束をそのまま使う）。 */
function recordColumnsEditable(){return (window.accessMode?.mode||'edit')!=='view'}
/* ---------- 見出しの操作（列幅・右クリックメニュー。§9.164） ----------
   仕掛一覧と**同じ関数**を呼ぶ（`WL.columnWidthGrip`／`WL.openColumnHeaderMenu`）。
   この一覧に固有なのは「幅の当て方」だけ——表はcolgroupの`<col>`だが、
   ここはCSSグリッドなので`--rec-cols`を組み直す。 */
function recordHeadMenuSource(){
 return {
  keys:recordAllColumnKeys,
  label:recordColumnFullLabel,
  currentWidthOf:recordHeadCellWidth,
  refresh:renderRecordListRows,
  openPanel:openRecordColumnPanel,
  /* 保存はこちらが持つ（初回の隠す列の種まきがあるため）。 */
  persist:recordPersistColumns,
  /* **いま隠している列も口が答える**（§9.216 ①、§9.197と同じ罠）。
     データ一覧は「一度も保存していないうちは既定の15列」（§9.162）なので、
     保存値の`hidden`は**空**——既定として畳んでいるだけで、隠す指定は
     持っていない。口が答えないと`headMenuSource()`は保存値をそのまま
     使い、右クリックの「この列を隠す」を1回押しただけで
     **既定で畳んでいた29列がまとめて出てしまう**（押した列は消えるのに
     見覚えの無い列が並ぶ、という分かりにくい壊れ方になる）。
     `persist`（`recordPersistColumns`）は種まきしてから`patch`を当てるが、
     メニュー側が`hidden`を**上書きで渡す**ので種まきは効かない。 */
  hiddenOf:()=>recordInitialHidden(recordAllColumnKeys()),
 };
}
function bindRecordHeadTools(list,keys){
 if(!recordColumnsEditable())return;
 if(typeof WL.columnWidthGrip!=='function'||typeof WL.openColumnHeaderMenu!=='function'){
  console.error('データ一覧の見出し操作: WL.columnWidthGrip / WL.openColumnHeaderMenu が見つかりません');return;
 }
 list.querySelectorAll('.record-list-head [data-col]').forEach(el=>{
  const k=el.dataset.col;
  /* **今そこに在る見出しから測る**（§9.211 ①）。一覧は`innerHTML`ごと
     作り直されるので、綴じ込んだ`el`は簡単に孤児になる——孤児を測ると
     幅0になり、掴んでも動かない。 */
  const liveHead=()=>list.querySelector(`.record-list-head [data-col="${CSS.escape(k)}"]`)||el;
  WL.columnWidthGrip(el.querySelector('.col-resize'),{
   locked:WL.columnLayout.locked(RECORD_LIST_TARGET,k),
   startWidth:()=>liveHead().getBoundingClientRect().width,
   /* 引いている最中は**保存せずに見せるだけ**（掴んだ列だけ実寸へ差し替える）。
      同じ値をキャッシュへも当てておく（`stage`＝保存しない。§9.211 ①）
      ——引いている最中に一覧が組み直されると、当てていない側は保存済みの
      幅で描くので**掴んだ幅がその場で戻る**。「今動かしている列幅が正」
      （利用者の指示）にするには、見た目と控えの両方へ入れる。 */
   preview:w=>{
    list.style.setProperty('--rec-cols',recordTracksCss(keys,k,w));
    const cur=WL.columnLayout.get(RECORD_LIST_TARGET);
    /* 掴んでいる最中は`hold()`（§9.212 ③）。保存済みにも下書きにも触らない。 */
    WL.columnLayout.hold(RECORD_LIST_TARGET,{widths:{...(cur.widths||{}),[k]:w}});
   },
   /* **保存の約束は返すこと**（§9.211 ①）。返さないと取っ手側の
      `.catch()`が空振りし、保存に失敗しても画面は成功したように見える
      （しかも未処理のrejectionになる）。描き直しは待たない——`save()`は
      キャッシュを先に差し替えるので、その場で新しい幅が出る。 */
   commit:w=>{
    const cur=WL.columnLayout.get(RECORD_LIST_TARGET);
    const p=recordPersistColumns({widths:{...(cur.widths||{}),[k]:w}})
     .finally(()=>WL.columnLayout.release(RECORD_LIST_TARGET));
    renderRecordListRows();
    return p.catch(e=>{showToast&&showToast('列幅を保存できませんでした',e.message||String(e),5000)});
   },
   reset:()=>{
    const widths={...(WL.columnLayout.get(RECORD_LIST_TARGET).widths||{})};delete widths[k];
    /* **固定も一緒に解く**（§9.119）。幅を持たない「固定」は動かしようが
       無いので、残すと「固定と出ているのに何も効いていない」列になる。 */
    const locks=(WL.columnLayout.get(RECORD_LIST_TARGET).locks||[]).filter(x=>x!==k);
    const p=recordPersistColumns({widths,locks})
     .finally(()=>WL.columnLayout.release(RECORD_LIST_TARGET));
    renderRecordListRows();
    return p.catch(e=>{showToast&&showToast('列幅を保存できませんでした',e.message||String(e),5000)});
   },
  });
  el.addEventListener('contextmenu',e=>{
   e.preventDefault();e.stopPropagation();
   WL.openColumnHeaderMenu(e,k,RECORD_LIST_TARGET,null,recordHeadMenuSource());
  });
 });
}

/* ---------- 列の設定を開く（§9.162。仕掛一覧と同じパネル） ---------- */
function recordColumnPanelSource(){
 return {
  key:'records',
  eyebrow:'測定データ一覧',
  title:()=>'表示列の設定（測定データ一覧）',
  lead:'左で<b>出す列と並び</b>を決め、右で<b>選んだ1列の見え方</b>を整えます。'
      +'触った結果はすぐ一覧に出ます（<b>保存するまでは元に戻せます</b>）。',
  target:()=>RECORD_LIST_TARGET,
  savedToast:'データ一覧の表示列を保存しました',
  savedNote:'次に開いたときも同じ形で出ます',
  keys:()=>recordAllColumnKeys(),
  /* 番号・ボタンの列を本来の位置へ戻す仕掛け（§9.110）は要らない
     ——この一覧の並びは最初から番号・ボタンを含めて1本で持っている。 */
  healed:()=>null,
  /* **一度も保存していないうちは既定の15列だけをチェック済みにする**。
     列レイアウトマスタのhiddenは空なので、そのまま使うと候補43列が
     全部チェック済みになり、保存した瞬間に見覚えの無い列が並ぶ。 */
  initialHidden:(keys,l)=>recordInitialHidden(keys,l),
  rows:()=>sortedFilteredRecords().slice(0,40).map((x,i)=>recordRowView(x,i)),
  valueOf:(row,k)=>row?row[k]:undefined,
  /* この一覧のデータの列か（§9.489）。式を持っても計算列ではない（元の値を式で作り直す列）。 */
  isData:k=>RECORD_COL_BY_KEY.has(k)||!!RECORD_VIRTUAL[k],
  virtual:()=>RECORD_VIRTUAL,
  joined:()=>new Set(),
  joinFrom:()=>'',
  /* 出どころは2つで足りる。この一覧の行は測定データそのものなので、
     持っている値は全部「元データ」で、状態から作る分割・実作業時間
     だけが「計算・操作」。**結合は無い**ので分類ごと出さない（§9.105）。 */
  origins:()=>['source','calc'],
  originOf:k=>(RECORD_COL_BY_KEY.get(k)||{}).origin||'source',
  noteOf:k=>(RECORD_COL_BY_KEY.get(k)||{}).note||'',
  currentWidthOf:recordHeadCellWidth,
  /* 並べ替えの決まり(§9.187)は出さない——データ一覧は見出しで並べ替えを
     持たないので、設定できるのに効かない欄になる。 */
  features:{formula:true,preset:true,width:true,format:true,rule:true,sort:false},
  sortOff:'データ一覧は見出しを押して並べ替える作りを持たないため、ここで並べ替えの決まりを作っても効きません。',
  afterApply:()=>{if(!$('#recordModal')?.hidden)renderRecordListRows()},
  save:null,
 };
}
/* **閲覧モードでは出さない**（§9.120「使えない機能はボタンごと消す」）。
   列レイアウトマスタの保存は edit / schedule にしか開いていないので、
   閲覧モードで開くと「保存」だけが403で弾かれる——押せるのに何も
   起きないボタンは、無い機能より質が悪い。 */
function bindRecordColumnsBtn(){
 const btn=$('#recordColumnsBtn');if(!btn)return;
 btn.hidden=!recordColumnsEditable();
 btn.onclick=()=>openRecordColumnPanel();
}
function openRecordColumnPanel(){
 if(typeof WL.listColumns?.open!=='function'){
  console.error('データ一覧の表示列: WL.listColumns が見つかりません');return;
 }
 WL.listColumns.open(recordColumnPanelSource());
}
/* この一覧を閉じるときはパネルも閉じる。**開いていなければ触らない**
   ——他の画面で同じパネルを開いている最中に閉じてしまわないため。 */
function closeRecordColumnPanel(){
 const p=document.getElementById('listColumnPanel');
 if(p&&!p.hidden&&typeof WL.listColumns?.close==='function')WL.listColumns.close();
}
window.WL=window.WL||{};
WL.recordColumns={open:openRecordColumnPanel,close:closeRecordColumnPanel,bind:bindRecordColumnsBtn,
                  target:RECORD_LIST_TARGET,keys:recordAllColumnKeys,
                  visible:recordVisibleColumnKeys};

/* ---- 使用設備の登録・設備マスタ ---- */
let pendingMeasurementRow=null;
/* ---------- 使用設備の設定（§9.257 ②、利用者の指示） ----------
   「アプリ使用設備の設定のモーダルが使いづらいのでわかりやすく使いやすく
    再構築してください。」

   直す前の窓は、決めることが2つ（この端末で使う設備／LotDspで開くタブ）
   なのに見出しでそう言わず、**同じ設備名を3箇所**に出していた:
     ・選択欄そのもの（`LS4`）
     ・`#equipmentMasterHelp` … 「設備マスタから選択: LS4」
     ・`#equipmentSettingStatus` … 「現在の設定: LS4」
   同じ値が枠付きで3つ並ぶと、読む側は「違うものかもしれない」と見比べる
   ことになる（§CLAUDE 画面基準 8／§9.129）。しかも下の2つは読み取り専用の
   値に入力欄風の枠が付いており（基準10）、「＋ 設備マスタへ新規登録」を
   選ぶと欄が生えて窓の高さが動いた（§9.227 ②「選んでも1pxも動かない」）。
   さらに「設定を保存」の隣にある②は**選んだ瞬間に効く**ので、ボタンが
   何を保存するのか嘘をついていた（§CLAUDE 2）。

   組み直しの方針:
    1. **決める順に番号を振って節に分ける**（§14）——①使う設備 ②開くタブ。
       面積は頻度×重要度で配る（基準1）ので①が主役、②は小さく。
    2. **いまの値は1箇所だけ**——①の見出しの右のチップ。助けの行は
       「値」ではなく**次にすること**を言う（基準2）。
    3. **効くタイミングを書く**（§CLAUDE 6）——①は保存ボタン、②は
       「選ぶとすぐ反映」。ボタンの字も`使用設備を保存`と名乗る。
    4. **何に効くのかを書く**（基準6）——測定の開始・記録の絞り込み・
       ロール／帳票の当たり先まで、この設備で決まる。
    5. **選んでも高さが動かない**（§9.227 ②）——新規登録の欄は
       `visibility`で伏せ、場所は常に空けておく。
    6. 決めるボタンは**本文の外**（`footer`）——本文だけがスクロールするので、
       中身が増えてもボタンに手が届く（§9.255 ④／§9.222 ⑤）。

   **中身を作るのはこの1箇所**（§9.163）。以前は`templates/index.html`と
   `ensureEquipmentSettingsModal()`が**別々の作り**を持っており、後者は
   `<select>`ではなく`<input>`・`#newEquipmentEntry`も無い形だったので、
   そちらが動いた瞬間に`fillEquipmentSelect()`が落ちた（一度も動いて
   いなかったので誰も気づけない）。 */
function equipmentSettingsHtml(){
 return `<div class="settings-dialog eqset" role="dialog" aria-modal="true" aria-labelledby="eqsetTitle">
  <header>
   <div><h2 id="eqsetTitle">使用設備の設定</h2>
    <small>この端末で使う設備と、ロット№の開き方</small></div>
   <button id="closeAppSettings" type="button" aria-label="閉じる">×</button>
  </header>
  <div class="settings-body">
   <section class="eqset-sec" aria-labelledby="eqsetH1">
    <h3 id="eqsetH1"><span class="eqset-no">①</span>この端末で使う設備
     <b class="eqset-now" id="equipmentSettingStatus">未登録</b></h3>
    <p class="eqset-lead">この設備で<b>測定を開始</b>し、測定データ一覧・測定実績も<b>この設備のぶんだけ</b>出します。仕掛データの「設計_設備ｺｰｽ」に入っていないロットは、測定画面の上で知らせます。</p>
    <div class="eqset-pick">
     <label class="eqset-field"><span>設備名</span>
      <select id="configuredEquipment"><option value="">設備マスタを読み込んでいます</option></select></label>
     <div class="eqset-new" id="newEquipmentEntry">
      <label class="eqset-field"><span>新しく登録する設備名</span>
       <input autocomplete="off" id="newEquipmentName" placeholder="例: LS4" type="text"/></label>
     </div>
    </div>
    <p class="eqset-help" id="equipmentMasterHelp">設備マスタを読み込んでいます。</p>
   </section>
   <section class="eqset-sec eqset-sec-minor" aria-labelledby="eqsetH2">
    <h3 id="eqsetH2"><span class="eqset-no">②</span>ロット№を押したときに開くタブ
     <b class="eqset-now is-instant">選ぶとすぐ反映</b></h3>
    <label class="eqset-field"><span>LotDspのタブ</span>
     <select id="lotDspTabSetting">${WL.lotDspTab.optionsHtml()}</select></label>
    <p class="eqset-help">一覧や測定画面のロット№を押すと、LotDspをこのタブで開きます。<b>下の「保存」は要りません</b>（この端末だけの設定です）。</p>
   </section>
   <!-- ③ ロット問い合わせのログイン（§9.485、利用者の指示「VPN環境時のID＆PASSを登録しておき…自動ログイン」
        「登録修正もどこかから配線」）。**ID・パスワードは LotData-Link（別のアプリの Edge 拡張・§9.521）が
        Edge のこの PC に持つ**——WaveLog は受け取りも渡しもしない。ここが出すのは「入っているか」と、
        入れ方・登録画面を開く道だけ。 -->
   <section class="eqset-sec eqset-sec-minor" aria-labelledby="eqsetH3">
    <h3 id="eqsetH3"><span class="eqset-no">③</span>ロット問い合わせのログイン（VPNのとき）
     <b class="eqset-now" id="lotdspExtNow">確かめています</b></h3>
    <div id="lotdspExtBody" class="eqset-lotdsp"></div>
   </section>
  </div>
  <footer class="settings-actions">
   <span class="eqset-foot" id="eqsetFoot"></span>
   <button id="cancelAppSettings" type="button">やめる</button>
   <button id="saveAppSettings" type="button">使用設備を保存</button>
  </footer>
 </div>`;
}
/* ③の中身（§9.485・§9.521）。LotData-Link は WaveLog の画面へ`<html data-lotdsp-ext="版">`を名乗る。
   形は3つ:
    - LotData-Link（版 2 以上）: 登録画面を開くボタン（`wl:lotdsp-options`で頼む——WaveLog から拡張の画面は
      直には開けない）
    - 以前 WaveLog に同梱していた拡張（版 1.x）: **入れ替えの手順**。2つ入れると同じログイン画面で2つが動き、
      ログインを二重に押すおそれがあるので「消してから入れる」を先に書く
    - 入っていない: 入れ方の手順 */
const LOTDATA_LINK_URL='https://github.com/satoshi-hello-vlioilv/LotData-Link';
/* `done`は手順の最後の1行（入れたあと何が起きるか）。合図が届く画面では「入っています」に変わり、
   窓の中（§9.550）ではロット問い合わせのログイン画面で分かる——同じ手順で、終わりの確かめ方だけが違う。 */
function lotdspInstallSteps(done='この窓を開き直すと「入っています」に変わります'){
 return `<ol class="eqset-steps">
   <li>LotData-Link を PC に置く（<code>${esc(LOTDATA_LINK_URL)}</code>。入れ方はその README）</li>
   <li>Edge のアドレス欄に <code>edge://extensions</code> と入れて開き、左の「<b>開発者モード</b>」をオンにする</li>
   <li>「<b>展開して読み込み</b>」を押し、LotData-Link の <code>extension</code> フォルダを選ぶ</li>
   <li>${done}</li>
  </ol>
  <p class="eqset-help">会社の設定で拡張が読み込めない端末では、手順2か3が押せません。そのときは管理者に確認してください。</p>`;
}
function paintLotdspExt(){
 const now=$('#lotdspExtNow'),body=$('#lotdspExtBody');
 if(!now||!body)return;
 if(WL.base.inDesktopShell()){paintLotdspInShell(now,body);return}
 const ver=document.documentElement.dataset.lotdspExt||'';
 const major=parseInt(ver,10)||0;
 if(major>=2){
  now.className='eqset-now is-pick';now.textContent=`LotData-Link: 入っています（${ver}）`;
  body.innerHTML=`<p class="eqset-lead">ログイン画面が出たら、LotData-Link に登録した ID・パスワードで自動でログインします。
    未登録なら、ロット問い合わせの画面の上に登録の帯が出ます。<b>登録・直す・消す</b>は LotData-Link の設定で行います
    （ID・パスワードは Edge のこの PC にだけ保存し、WaveLog は受け取りません）。</p>
   <button type="button" id="lotdspExtOpen" class="mm-btn-ghost">ログインの登録・修正を開く</button>`;
  $('#lotdspExtOpen').onclick=()=>document.dispatchEvent(new CustomEvent('wl:lotdsp-options'));
  return;
 }
 if(ver){
  now.className='eqset-now is-none';now.textContent=`入れ替えが要ります（古い拡張 ${ver}）`;
  body.innerHTML=`<p class="eqset-lead">以前 WaveLog に同梱していた拡張が入っています。拡張は単独のアプリ
    <b>LotData-Link</b> へ移りました。<b>古い拡張を先に消してから</b>入れてください（2つ入っていると、
    ログインを二重に押すおそれがあります）。ID・パスワードは入れ替えたあと1度だけ登録し直します。</p>
   <ol class="eqset-steps">
    <li><code>edge://extensions</code> で「WaveLog ロット問い合わせ 自動ログイン」の「削除」を押す</li>
   </ol>${lotdspInstallSteps()}`;
  return;
 }
 now.className='eqset-now is-instant';now.textContent='LotData-Link: 入っていません';
 body.innerHTML=`<p class="eqset-lead">VPN でロット問い合わせを開くとログイン画面が出る端末だけ、Edge に
   <b>LotData-Link</b>（ロット問い合わせとアプリをつなぐ拡張）を入れます。入れると、ログイン画面で登録した
   ID・パスワードを入れて自動でログインします。</p>${lotdspInstallSteps()}`;
}
/* デスクトップ版の窓の中（§9.550）。拡張は窓（WebView2）の中では動かないので、名乗り（data-lotdsp-ext）は
   **入っていても来ない**——「入っていません」と言い切ると、入れてある端末で入れ方を探させる。分からないことは
   分からないと書き、確かめる道（ロット問い合わせを既定のブラウザで開く）を1つだけ押せる形にする。
   登録・修正は LotData-Link がロット問い合わせの画面の上で受け持つ（WaveLog から拡張の画面は開けない）。 */
function paintLotdspInShell(now,body){
 now.className='eqset-now is-instant';now.textContent='この窓からは確かめられません';
 /* 文の途中で行を折らない（テンプレートの改行は画面で空白になる） */
 body.innerHTML='<p class="eqset-lead">ロット№を押すと、ロット問い合わせは<b>PC の既定のブラウザ</b>で開きます。'
  +'自動ログインの <b>LotData-Link</b> は Edge の拡張なので、入っているかはこの窓からは見えません。</p>'
  +'<button type="button" id="lotdspExtBrowse" class="mm-btn-ghost">ロット問い合わせをブラウザで開いて確かめる</button>'
  +'<p class="eqset-help">ログインせずに開ければ、そのまま使えます。ログイン画面の上に登録の帯が出たら、そこで登録します。'
  +'帯が出ずにログインを求められたら、そのブラウザに LotData-Link が入っていません（既定のブラウザが Edge でない PC では効きません）。</p>'
  +'<details class="lnk-more"><summary>Edge に LotData-Link を入れる手順</summary><div class="lnk-more-body">'
  +lotdspInstallSteps('Edge でロット問い合わせを開き直すと、ログイン画面の上に登録の帯が出ます')+'</div></details>';
 $('#lotdspExtBrowse').onclick=()=>WL.base.openLotDspHome();
}
function ensureEquipmentSettingsModal(){
 let modal=$('#appSettingsModal');
 if(!modal){
  modal=document.createElement('div');
  modal.className='record-modal';modal.hidden=true;modal.id='appSettingsModal';
  document.body.append(modal);
 }
 /* **同じ形なら組み直さない**——開くたびに作り替えると、選んでいた値も
    フォーカスも消える。欠けている部品があるときだけ作る。 */
 if(!($('#configuredEquipment')&&$('#equipmentSettingStatus')&&$('#saveAppSettings')
      &&$('#lotDspTabSetting')&&$('#newEquipmentEntry')&&$('#equipmentMasterHelp')&&$('#lotdspExtBody'))){
  modal.innerHTML=equipmentSettingsHtml();
  /* **欄を作った側が配線する**（§9.257 ②）——`base.js`は読み込み時に
     1度だけ探す作りだと、あとから組み立てるこの欄に間に合わない。 */
  if(WL.lotDspTab&&typeof WL.lotDspTab.bind==='function')WL.lotDspTab.bind($('#lotDspTabSetting'));
  else console.error('LotDspのタブ: WL.lotDspTab が見つかりません');
  /* **背景クリックでは閉じない**（§9.221 ①）。押したことは器を弾ませて返す。 */
  if(WL.modal&&typeof WL.modal.keepOpen==='function')WL.modal.keepOpen(modal);
  else console.error('使用設備の設定: WL.modal が見つかりません');
 }
 return modal;
}
function bindAppSettingsControls(){
 /* 入口（ヘッダーのチップ・バナー・警告帯）は`openEquipmentSettingsFinal()`が
    受け持つ。ここは器を用意してバッジを塗るだけ——**閉じる・保存の配線は
    開くときに1箇所で当てる**（`openEquipmentSettingsFinal()`）。
    以前はここにも`#saveAppSettings.onclick`があり、**`<select>`ではなく
    `<input>`から値を読む**古い作りのまま残っていた（開いた側が必ず上書き
    するので一度も動かず、消しても画面は1つも変わらない）。`#openAppSettings`
    という入口も、そのボタンが画面から無くなったあとも配線だけ残っていた。 */
 ensureEquipmentSettingsModal();
}
function updateEquipmentEntryPoints(){
 const equipment=currentConfiguredEquipment(),configured=!!equipment,banner=$('#equipmentSetupBanner');
 const header=$('.hd-chip-equip'),headerName=$('#headerEquipmentName');if(header){header.classList.toggle('is-unset',!configured)}if(headerName)headerName.textContent=equipment||'未設定';
 if(banner){banner.classList.toggle('configured',configured);const title=$('#equipmentSetupTitle'),help=$('#equipmentSetupHelp'),button=banner.querySelector('button');if(title)title.textContent=configured?`使用設備: ${equipment}`:WL.base.inBrowser()?'見る設備を選んでください':'最初に使用設備を設定してください';if(help)help.textContent=configured?'この端末の登録設備です。変更する場合は右のボタンを押してください。':WL.base.inBrowser()?'選ぶと、この設備の作業予定と一覧が開きます。このブラウザが覚えます。':'測定を開始する前に、この端末で使用する設備を登録します。';if(button)button.textContent=configured?'使用設備を変更':'使用設備を設定'}
 {const configured=!!currentConfiguredEquipment(),banner=$('#equipmentSetupBanner');if(banner)banner.classList.toggle('configured',configured)}
}
/* Equipment master final workflow. */
let equipmentMasterState={items:[],loaded:false,created:false};
function residualEquipmentSuggestion(){const raw=WL.base.residualCourseValue();return String(raw||'').trim().split(/[\\s　]+/).filter(Boolean)[0]||''}
/* 起動直後のqueueMicrotask初回読込と、マスタ管理を開いた際のloadMaint()側
   からの読込が同時に走ると、後から解決した方が先に解決した方の結果を
   上書きしてしまう競合状態になり得た(タイミング次第で「開いた直後は
   空/未反映、何か別の操作で再読込されて初めて表示される」ように見える
   不具合の原因になり得る)。同一の取得処理が進行中なら新たなリクエストを
   発行せず、進行中のPromiseへ相乗りさせる。 */
let equipmentMasterLoading=null,equipmentMasterErr='',equipmentMasterNo=0;
/* 選べる設備が1つも無い画面に出す字。**読めなかったのを「未登録」と言わない**（§9.855）——登録し直しに行かせてしまう。 */
function noEquipmentWord(){
 return equipmentMasterState.loaded||!equipmentMasterErr?'設備マスタが未登録です。先に「設備」タブで登録してください。'
  :`設備マスタを読めませんでした（${equipmentMasterErr}）。少し待ってから開き直してください。`;
}
/* その設備が設備マスタに無いか。**読めていないあいだは「無い」と答えない**（§9.861）。読めない理由は`noEquipmentWord()`。 */
const equipmentGone=name=>equipmentMasterState.loaded&&!equipmentMasterState.items.some(x=>x.name===name);
async function loadEquipmentMaster(force=false){
 const no=WL.masterNews.no(),had=equipmentMasterState.loaded&&!force;
 if(had&&equipmentMasterNo===no)return equipmentMasterState;
 if(equipmentMasterLoading)return equipmentMasterLoading;
 equipmentMasterLoading=(async()=>{
  try{
   const result=await api('/api/equipment-master');
   equipmentMasterErr='';equipmentMasterNo=no;
   equipmentMasterState={items:result.items||[],loaded:true,created:!!result.created};
   const list=$('#equipmentMasterOptions');if(list)list.innerHTML=equipmentMasterState.items.map(x=>`<option value="${esc(x.name)}"></option>`).join('');
   return equipmentMasterState;
   }catch(e){
    if(had){WL.quiet.note('設備マスタを読み直せない（前に読めた設備で続け、次に読み直す）',e);return equipmentMasterState}
    equipmentMasterErr=e&&e.message||String(e);throw e}
  finally{equipmentMasterLoading=null}
 })();
 return equipmentMasterLoading;
}
/* reuseExisting:trueを明示し、過去に削除された同名設備があっても常に復元する
   (従来どおりの挙動)。この入口は使用設備を選ぶだけの軽い操作のため、
   「新しい設備として登録」の選択肢はマスタ管理画面(設備タブ)側のみで扱う。 */
/* **書き込みは`WL.equipment.set()`を通す**（§9.285 ①）——`localStorage`へ
   直に書くと、フィルタの`{使用設備}`も一覧の絞り込みも「変わったこと」を
   知る手立てが無い（実機で「切り替えた瞬間に反映されない」と報告された）。 */
/* この端末の使用設備を決める。**設備マスタに在る設備を選ぶだけなら、マスタへは書かない**（この端末の設定だけ）
   ——前は在る設備でも`POST /api/equipment-master`を通しており、マスタを触れない端末（設備作業者・
   スケジュールモード）では断られて、どの設備にも登録できず作業実績を残せなかった（利用者の報告）。
   マスタへ書くのは**新しい名前を登録するとき**だけ（その権限はアクセス権限マスタが決める）。 */
async function chooseEquipment(name){
 const known=equipmentMasterState.items.find(x=>x.name===name);
 if(known){WL.equipment.set(known.name);return {ok:true,name:known.name,registered:false,message:'設備マスタの登録済み設備を使用します。'}}
 const result=await api('/api/equipment-master',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(withUserId({name,reuseExisting:true}))});
 WL.equipment.set(result.name);await loadEquipmentMaster(true);return result;
}
/* 候補を並べる。**「＋ 設備マスタへ新規登録」を選んでも窓の高さは動かない**
   （§9.227 ②）——`hidden`で行ごと消すと、選んだ拍子に下のボタンが上下して
   狙いが外れる。場所は常に空けておき、伏せるのは中身だけ（CSSが
   `visibility`で受ける）。 */
const EQ_NEW='__new__';
/* 使える機能で候補を絞る（§9.302）。**判定はサーバーの`features`**を見るだけ
   （綴りも規則も`line_ops.rs`の`equipment_allows()`が持つ・§9.163）。
   **いま選んでいる設備は落とさない**——落とすと、外した設備を選んでいた端末で
   選択欄が空になり、直す手立てまで画面から消える（§9.15と同じ作法）。
   **`features`が届かない古い応答では絞らない**（fail-open）。 */
function equipmentUsableFor(item,feature){
 const f=item&&item.features;
 return !f||typeof f!=='object'||f[feature]!==false;
}
function equipmentNamesFor(feature,keep=''){
 const kp=String(keep||'').trim();
 return equipmentMasterState.items
  .filter(x=>equipmentUsableFor(x,feature)||(kp&&WL.base.normalizeCourseText(x.name)===WL.base.normalizeCourseText(kp)))
  .map(x=>x.name);
}
function equipmentHiddenCount(feature,keep=''){
 return equipmentMasterState.items.length-equipmentNamesFor(feature,keep).length;
}
function fillEquipmentSelect(selected='',suggested=''){
 const select=$('#configuredEquipment');if(!select)return;
 const names=equipmentNamesFor('measure',selected||currentConfiguredEquipment()),
       preset=suggested&&names.find(x=>WL.base.normalizeCourseText(x)===WL.base.normalizeCourseText(suggested)),
       current=selected&&names.find(x=>WL.base.normalizeCourseText(x)===WL.base.normalizeCourseText(selected));
 select.innerHTML='<option value="">選んでください</option>'
   +names.map(name=>`<option value="${esc(name)}">${esc(name)}</option>`).join('')
   +`<option value="${EQ_NEW}">＋ 設備マスタへ新規登録</option>`;
 const unmatchedSuggestion=suggested&&!preset?suggested:'',
       unmatchedCurrent=selected&&!current?selected:'';
 select.value=preset||current||((unmatchedSuggestion||unmatchedCurrent)?EQ_NEW:'');
 const newName=$('#newEquipmentName');
 if(newName)newName.value=unmatchedSuggestion||unmatchedCurrent||'';
 syncNewEquipmentSlot();
 select.onchange=()=>{
  if(select.value!==EQ_NEW&&newName)newName.value='';
  syncNewEquipmentSlot();updateEquipmentMasterHelp();
  /* 新規登録を選んだら**打つ場所へ連れて行く**（§CLAUDE 画面基準 2）。
     **焦点を当てるのはここだけ**——`syncNewEquipmentSlot()`は開いた直後にも
     走るので、あちらで当てると窓を開いた瞬間の焦点を横取りする。 */
  if(select.value===EQ_NEW&&newName)requestAnimationFrame(()=>{try{newName.focus()}catch(e){WL.quiet.note('焦点を当てられない（値も操作も残る）',e)}});
  /* いま選んでいるものを見出しのチップへ返す（§CLAUDE 2「いま選んでいる
     ものは名乗る」）。**値を出す場所はここ1箇所**にする。 */
  paintEquipmentNow(select.value===EQ_NEW?(newName&&newName.value)||'':select.value,'pick');
 };
 if(newName)newName.oninput=()=>{
  if(select.value===EQ_NEW)paintEquipmentNow(newName.value,'pick');
 };
}
/* **場所は空けたまま中身だけ伏せる**（§9.227 ②）。`hidden`属性は
   `[hidden]{display:none}`がutilityレイヤで当たるので使わない。 */
function syncNewEquipmentSlot(){
 const select=$('#configuredEquipment'),slot=$('#newEquipmentEntry');
 if(!select||!slot)return;
 const on=select.value===EQ_NEW;
 slot.classList.toggle('is-on',on);
 const input=$('#newEquipmentName');
 if(input)input.disabled=!on;      /* 伏せた欄へタブで入らない */
}
/* ---------- いまの設備は「1箇所」だけに出す（§9.257 ②） ----------
   直す前は選択欄・助けの行・状態の帯の**3箇所**に同じ名前が出ていた。
   出すのは①の見出しのチップだけにして、助けの行は**次にすること**を言う。
   `kind`: `saved`＝保存済み／`pick`＝選んだが未保存／`none`＝未登録。 */
function paintEquipmentNow(name,kind){
 const el=$('#equipmentSettingStatus');if(!el)return;
 const now=String(name||'').trim();
 const saved=currentConfiguredEquipment();
 const state=!now?'none':(kind==='saved'||now===saved?'saved':'pick');
 el.className='eqset-now'+(state==='none'?' is-none':(state==='pick'?' is-pick':''));
 el.textContent=state==='none'?'未登録'
   :(state==='pick'?`${now}（保存前）`:`${now}`);
 /* **色だけで伝えない**（§CLAUDE 3）。読み上げにも同じ文が届く。 */
 el.title=state==='none'?'この端末の使用設備はまだ登録されていません'
   :(state==='pick'?`「${now}」を選んでいます。まだ保存していません`
                   :`この端末の使用設備は「${now}」です`);
}
/* 助けの行は**次にすること**を1つだけ言う（§CLAUDE 画面基準 2）。
   **いまの値をここへ書かないこと**——見出しのチップが既に言っている。 */
function updateEquipmentMasterHelp(){
 const select=$('#configuredEquipment'),help=$('#equipmentMasterHelp');
 if(!select||!help)return;
 /* **数えるのは候補に出ている件数**（§9.302）——「登録済み 8件」と言いながら
    一覧に3件しか無いと、残りを探すことになる。伏せた件数は別に言う（§4）。 */
 const keep=select.value===EQ_NEW?'':(select.value||currentConfiguredEquipment());
 const n=equipmentNamesFor('measure',keep).length,
       off=equipmentHiddenCount('measure',keep);
 const offNote=off?`　<span class="eqset-note">測定で使わない設定の設備 ${off}件は出していません（設備マスタ＞使える機能）。</span>`:'';
 const set=(cls,html)=>{help.className='eqset-help'+(cls?' '+cls:'');help.innerHTML=html};
 if(!n){
  set('is-warn',(equipmentMasterState.items.length
     ?`登録済みの設備はありますが、<b>測定で使える設備が1件もありません</b>（${off}件とも「使える機能」から測定を外しています）。`
      +'設備マスタ＞設備で戻すか、「＋ 設備マスタへ新規登録」で新しく登録してください。'
     :'設備マスタに<b>まだ1件も登録がありません</b>。'
      +'「＋ 設備マスタへ新規登録」を選んで、この端末で使う設備名を入れてください。'));
  return;
 }
 if(select.value===EQ_NEW){
  /* 登録はマスタへの書き込み。**書けない端末では押す前に言う**（§CLAUDE 4）——選ぶだけなら書けなくてよい。 */
  const why=equipmentRegisterBlocked();
  set('is-warn',why?`${esc(why)}<b>登録済みの設備から選ぶ</b>か、マスタを編集できる端末で登録してください。`
    :'入れた名前を<b>設備マスタへ登録</b>してから、この端末の使用設備にします'
    +'（次からは上の一覧に出ます）。');
  return;
 }
 if(!select.value){
  set('is-warn',`登録済みの設備 <b>${n}件</b> から選んでください。`
    +'無ければ「＋ 設備マスタへ新規登録」です。'+offNote);
  return;
 }
 set('',`あとは下の<b>「使用設備を保存」</b>を押すだけです（登録済み ${n}件）。`+offNote);
}
/* 設備マスタへ新しく登録できないなら、その理由（できるなら空）。判定はサーバー（`master_write_check`・モードの門）で、
   ここは届いた`accessMode`を読むだけ。 */
function equipmentRegisterBlocked(){
 const a=window.accessMode||{};
 if((a.mode||'edit')!=='edit')return 'いまのモードでは設備マスタへ登録できません。';
 if(a.canEditFieldMaster===false)return `この端末のマスタ編集は「${a.masterEdit||'非表示'}」なので、設備マスタへ登録できません。`;
 return '';
}
/* 窓を開く。**なぜ開いたか（`reason`）で足の一言が変わる**——測定を
   開こうとして止められたのか、自分で開いたのかで、次にすることが違う
   （§CLAUDE 画面基準 2「次にすることを常に1つだけ指す」）。 */
async function openEquipmentSettingsFinal(reason='manual',suggested=''){
 const modal=ensureEquipmentSettingsModal();
 ['recordModal','measureModal','splitModal'].forEach(id=>{
  const el=$('#'+id);if(el&&!el.hidden)el.hidden=true;
 });
 hideSaveOverlay();
 modal.hidden=false;
 paintLotdspExt();
 const foot=$('#eqsetFoot'),help=$('#equipmentMasterHelp');
 const say=(msg,cls)=>{if(!foot)return;foot.className='eqset-foot'+(cls?' '+cls:'');foot.textContent=msg||''};
 try{await loadEquipmentMaster(true)}
 catch(error){
  /* **読めなかったことを「無い」と言わない**（§CLAUDE 3／§9.211 ②）。 */
  if(help){help.className='eqset-help is-warn';
           help.textContent='設備マスタを読めませんでした: '+error.message}
  say('設備マスタを読めていないので保存できません。','is-warn');
  const sv=$('#saveAppSettings');if(sv)sv.disabled=true;
  return false;
 }
 const sv=$('#saveAppSettings');if(sv)sv.disabled=false;
 const suggestion=suggested||((reason==='suggestion'||reason==='required')
   ?residualEquipmentSuggestion():'');
 fillEquipmentSelect(currentConfiguredEquipment(),suggestion);
 updateEquipmentMasterHelp();
 const sel=$('#configuredEquipment');
 paintEquipmentNow(currentConfiguredEquipment(),'saved');
 if(suggestion&&sel&&sel.value)paintEquipmentNow(
   sel.value===EQ_NEW?suggestion:sel.value,'pick');
 /* **なぜここに居るのかを足に書く**（§CLAUDE 6）。開いた理由は3通りしか
    無いので、文言もここ1箇所で決める。 */
 say(reason==='required'
     ? '測定を始めるには、この端末の使用設備が要ります。'
     : (suggestion
        ? `残コースから「${suggestion}」を候補に入れました。違うときは選び直してください。`
        : (currentConfiguredEquipment() ? '' : 'まだ登録されていません。')),
     reason==='required'||!currentConfiguredEquipment()?'is-warn':'');
 const close=()=>{modal.hidden=true};
 $('#closeAppSettings').onclick=close;
 $('#cancelAppSettings').onclick=close;
 $('#saveAppSettings').onclick=async()=>{
  const select=$('#configuredEquipment');
  let name=select.value;
  if(name===EQ_NEW)name=($('#newEquipmentName').value||'').trim();
  if(!name){
   /* **押せるのに何も起きない、にしない**（§CLAUDE 4）——直す場所へ連れて行く。 */
   say('設備を選んでください。','is-warn');
   updateEquipmentMasterHelp();
   (select.value===EQ_NEW?$('#newEquipmentName'):select).focus();
   return;
  }
  try{
   const result=await chooseEquipment(name);
   paintEquipmentNow(name,'saved');
   say(result.message||'保存しました。','is-ok');
   /* 画面の描き直しは`WL.equipment.onChange`が受け持つ（§9.285 ①）——
      ここで呼び直すと、同じことを2箇所でやることになる（§CLAUDE 8）。 */
   const row=pendingMeasurementRow;pendingMeasurementRow=null;
   setTimeout(close,450);
   if(row){
    await WL.base.nextPaint();
    openMeasurement(row).catch(error=>showToast('測定画面を開けません',error.message,8000));
   }
  }catch(error){say(error.message,'is-warn')}
 };
 /* **開いた直後の焦点は「いま打つべき欄」へ**——候補に無い設備が入って
    いれば新規登録の欄が開いているので、そちらを当てる（§9.221 ④と同じ
    「最初のフォーカスは打てる欄へ」）。 */
 requestAnimationFrame(()=>{
  try{
   const s2=$('#configuredEquipment');
   ((s2&&s2.value===EQ_NEW)?$('#newEquipmentName'):s2).focus();
  }catch(e){WL.quiet.note('焦点を当てられない（値も操作も残る）',e)}
 });
 return true;
}
/* 使用設備が未登録なら従来通り登録を促す。登録済みでも、対象データの
   BOX設計_設備名が登録設備と一致しない場合は、開く/再開するどちらの
   経路でも必須条件としてブロックする(仕掛一覧の行クリック・編集中/完了
   一覧からの「続きから再開」の両方がrequireEquipmentBeforeMeasurement
   を経由するため、ここ一箇所の修正で両経路をカバーできる)。
   行データが無い/BOX設計_設備名が空の場合は判定不能のためブロックしない。 */
function requireEquipmentBeforeMeasurement(row){
 const equipment=currentConfiguredEquipment();
 if(!equipment){pendingMeasurementRow=row||null;openEquipmentSettingsFinal('required');return false}
 const rowEquipment=row?pick(row,'equipment'):'';
 if(rowEquipment&&!WL.base.equipmentIsInDesignCourse(equipment,rowEquipment)){
  /* ここは**同期で真偽を返す**関門（呼ぶ側が`if(!...)return`で使う）。
     お知らせは見せるだけなので待たない。 */
  alertModal(`このロットの設計設備「${rowEquipment}」は、登録済みの使用設備「${equipment}」と一致しません。\n測定を開始・再開できません。設備が正しいか確認してください。`);
  return false;
 }
 return true;
}
function updateCourseGuard(){
 if(!S.measure)return;const equipment=currentConfiguredEquipment(),course=WL.base.designCourseValue(),residual=WL.base.residualCourseValue(),suggestion=residualEquipmentSuggestion(),warning=$('#courseWarning');if(!warning)return;
 let message='',show=false;if(!equipment){message='使用設備が未設定です。設備マスタから登録してください。';show=true}else if(!course){message=`設計コースが取得できないため、設備「${equipment}」の対象判定ができません。`;show=true}else if(!WL.base.equipmentIsInDesignCourse(equipment,course)){message=`設定設備「${equipment}」は設計コース「${course}」に含まれていません。`;show=true}
 warning.hidden=!show;if(!show){warning.innerHTML='';return}
 warning.innerHTML=`<span class="course-warning-main">${esc(message)}</span><span class="course-warning-actions">${suggestion?`<span class="course-suggestion">候補: ${esc(suggestion)}</span>`:''}<button type="button" id="changeEquipmentFromWarning">${suggestion?'候補の設備へ変更':'設備登録を変更'}</button></span>`;
 const button=$('#changeEquipmentFromWarning');if(button)button.onclick=()=>openEquipmentSettingsFinal('suggestion',suggestion);
}
document.addEventListener('click',event=>{const trigger=event.target.closest('[data-open-equipment-settings]');if(!trigger)return;event.preventDefault();event.stopImmediatePropagation();openEquipmentSettingsFinal('manual')},true);
document.addEventListener('keydown',event=>{if(WL.modal.escCloses(event)&&!$('#appSettingsModal')?.hidden){$('#appSettingsModal').hidden=true}},true);
document.addEventListener('keydown',event=>{if(WL.modal.escCloses(event)&&!$('#changelogModal')?.hidden){$('#changelogModal').hidden=true}},true);
/* ---------- 使用設備が変わったら、この端末の見え方も変わる（§9.285 ①） ----------
   ヘッダーの印・案内の帯・コース警告・データ一覧の「この設備のみ」は、
   どれも**使用設備の名前を読んで描いている**。以前は設定窓の保存処理が
   その場で呼び直していたが、設備を書き換える経路が増えるたびに
   「呼び忘れた画面だけが古いまま」を作れる（実際にフィルタがそうなった）。
   **知らせを受ける側がここで名乗る。** */
WL.equipment.onChange(()=>{
 updateEquipmentEntryPoints();
 updateCourseGuard();
 /* データ一覧を開いていれば、絞っている範囲もその設備の話になる（§9.248 ⑥）。
    **開いていなければ触らない**——次に開くときに読み直される。 */
 const modal=$('#recordModal');
 if(modal&&!modal.hidden&&typeof renderRecordListRows==='function')renderRecordListRows();
});
queueMicrotask(()=>{ensureEquipmentSettingsModal();updateEquipmentEntryPoints()});
queueMicrotask(async()=>{try{await loadEquipmentMaster();updateEquipmentEntryPoints()}catch(error){console.warn('equipment master init failed',error)}});
queueMicrotask(()=>{const start=$('#stampWorkStart'),end=$('#stampWorkEnd');if(start)start.onclick=()=>WL.measureView.stampWorkTimeLocked('start');if(end)end.onclick=()=>WL.measureView.stampWorkTimeLocked('end')});
queueMicrotask(()=>{updateEquipmentEntryPoints()});
/* 編集中/完了データ一覧をモーダルからメイン画面切替表示へ変更(帳票・
   ダッシュボードと同じIA)。既存のopenRecords/closeRecords等の表示
   切替コードは触らず、#recordModalの位置とスタイルだけ変え、
   hidden属性の変化をMutationObserverで見てbody.rec-modeへ反映する。
   これにより一覧側のロジックを一切変更せずに済む。 */
(function(){
 const panel=document.getElementById('recordModal');
 const grid=document.getElementById('grid');
 if(!panel||!grid?.parentNode)return;
 grid.parentNode.insertBefore(panel,grid);
 /* サイドバーの「編集中データ」はopenRecordsSafeを通らずopenRecordsを直接
    呼ぶ経路があるため、退出処理はこの表示検知にも要る。WL.enterView('records')
    はデータ一覧自身のexit(=#recordModalを隠す)は呼ばないので、ここから
    呼んでも再入しない。 */
 const sync=()=>{
  const showing=!panel.hidden;
  document.body.classList.toggle('rec-mode',showing);
  if(showing)WL.enterView('records');
 };
 new MutationObserver(sync).observe(panel,{attributes:true,attributeFilter:['hidden']});
 sync();
})();
/* ---- 未同期データの自動再送 ----
   工場の共有フォルダは瞬断し得るため、失敗を放置せず自動で回収する。
   起動直後・オンライン復帰時・15分間隔の3経路で試みる。いずれも
   silent:trueで動くため、対象が無い/失敗してもトーストは出さず
   (バッジ・データ一覧側の表示のみ更新)、作業の邪魔をしない。 */
/* 共有へ届いていない物（送る・消す）を片付ける回。起動時・つながり直したとき・15分ごと。前に消せなかった行を残すと、作業スケジュールに
   実体の無い「作業中」が出続ける（§9.52）。 */
function settleUnshared(){
 flushPendingBackupDeletes().catch(e=>console.warn('バックアップ削除の再試行に失敗',e));
 syncPendingRecords({silent:true});
}
queueMicrotask(()=>{refreshSyncStatusUI();settleUnshared()});
window.addEventListener('online',settleUnshared);
setInterval(settleUnshared,15*60*1000);
/* ---- アプリ起動 ---- */
bindAppSettingsControls();
WL.list.init().catch(error=>{
 console.error('初期化エラー',error);
 const grid=$('#grid');if(grid)grid.innerHTML=`<div class="load-error"><b>画面を初期化できませんでした</b><span>${esc(error?.message||String(error))}</span></div>`;
/* 起動オーバーレイの「一覧を読み込み」はここで済む。**失敗しても進める**
   (エラー表示ごと見せる必要がある。覆ったままにしない)。 */
}).finally(()=>WL.boot.step('list'));

/* ============================================================
   外へ出す面（§9.359・REVIEW 3-17）。**ここに載せた名前だけ**が外から
   呼べる。載せ忘れは `no-undef` が教える——**ただし `typeof x` は教えない**
   （§9.355）。外から使う側は `typeof WL.records.x==='function'`。
   ============================================================ */
WL.records={noEquipmentWord,equipmentGone,
 reliableAll,reliableGet,reliablePut,reliableDelete,RECORD_COL_BY_KEY,
 /* 持ち替えた側が「元の道」を呼べるように、核も載せる（§9.352 の `own` は
    丸ごと持つので、元へ委譲する口が無いと数える・遅らせるができない）。 */
 reliableAllCore,reliablePutCore,
 /* 端末の控えとの突き合わせ（§9.545）。開いたときの1回の結果（pulled/pushed/removed）を返す。 */
 terminalReconciled:()=>terminalPromise,
 saveLocal,backupRecord,backupAndTrackSync,deleteBackupRows,
 flushPendingBackupDeletes,syncPendingRecords,importRemoteRecord,fromShared,restoreKept,eraseWord,shareRecord,latestRecordById,sharedRecord,recordGapText,unreadText,
 mergedRecords,persistAndTransition,
 openMeasurement,openMeasurementCore,closeMeasureModal,contextUrl,loadMeasurementContext,takeLateQuality,
 /* この端末に同じロットの編集中のデータがあるか（§9.588・厳密モードの関門が「続き」を止めないために聞く）。 */
 findDraftForRow,recordLocalStamp,
 applyContextChoices,updateCourseGuard,resumeRecordFromList,
 openRecords,openRecordsSafe,renderRecordListRows,refreshRecordList,openRecordRowMenu,
 recordAllColumnKeys,recordColumnPanelSource,recordInitialHidden,
 updateRecordListTitle,syncStatusFilterButtons,refreshDraftCount,
 loadEquipmentMaster,equipmentUsableFor,
 /* この2つは**入れ物そのもの**（中身は書き換わる）。`equipmentMasterState`は
    丸ごと差し替える箇所があるので、値で載せると古い入れ物が固定されて
    黙って古いままになる。**getter で載せて、そのつど今の物を返す。** */
 get recordListState(){return recordListState},
 get equipmentMasterState(){return equipmentMasterState},
 ensureEquipmentSettingsModal,openEquipmentSettingsFinal,fillEquipmentSelect,
 bindAppSettingsControls,bindV32Navigation,
 withWaiting,showWaiting,hideSaveOverlay,showQuota,
};
})();
