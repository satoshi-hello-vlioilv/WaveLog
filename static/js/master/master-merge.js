/* master-merge.js: 開いてから保存するまでに、ほかの PC が直した欄を消さない（§9.932）。
   更新の口は行の全部の欄を書くので、画面が開いたときの行をそのまま送ると、あいだに直された欄まで前の値へ戻る。
   保存の直前に共有のマスタを取り込み（`/api/masters/fresh`）、いまの行と突き合わせるのはここの1か所:
    ・ほかの PC だけが直した欄は、その値を持って書く
    ・両方が直した欄は、どちらを残すかを聞く（黙って消さない・黙って負けない） */
(function(){
 'use strict';
 const same=(a,b)=>JSON.stringify(a??'')===JSON.stringify(b??'');
 const short=v=>{const t=Array.isArray(v)?v.join('、'):v&&typeof v==='object'?JSON.stringify(v):String(v??'');return t.length>40?t.slice(0,40)+'…':t||'（空欄）'};

 /* いまの行（共有を取り込んでから引く）。確かめられなければ投げる——古い行のまま書かない。 */
 async function freshRow(url,id){
  await api('/api/masters/fresh',{quiet:true});
  return ((await api(url)).items||[]).find(x=>String(x.id)===String(id))||null;
 }
 /* 開いたあとに、ほかの PC が直した欄の名前。 */
 const movedKeys=(seen,now,keys)=>keys.filter(k=>k in seen&&k in now&&!same(seen[k],now[k]));

 /* 送る本文へ、ほかの PC が直した欄を取り込む。返すのは書く本文（やめたら`null`）。
    `opened`＝開いたときの欄の値、`latest`＝いまの行の欄の値（どちらも本文と同じ読み方をした物）。 */
 async function merge({name,body,moved,opened,latest,label,who}){
  const out={...body},clash=[];
  moved.forEach(k=>{
   if(same(out[k],latest[k]))return;
   if(same(out[k],opened[k]))out[k]=latest[k];else clash.push(k);
  });
  if(!clash.length)return out;
  const rows=clash.map(k=>`<li><b>${esc(label(k))}</b>　ほかの PC「${esc(short(latest[k]))}」／この画面「${esc(short(out[k]))}」</li>`).join('');
  const ok=await confirmModal({title:'ほかの PC も同じ欄を直しています',
   bodyHtml:`<p class="confirm-modal-message">${esc(name)}は、開いたあとに${who?`「${esc(who)}」が`:''}直しました。このまま保存すると、次の欄はこの画面の値になります。</p><ul class="confirm-modal-message">${rows}</ul>`,
   confirmLabel:'この画面の値で保存する',cancelLabel:'戻って確かめる'});
  return ok?out:null;
 }
 Object.assign(WL.mm,{freshRow,movedKeys,mergeRow:merge});
})();
