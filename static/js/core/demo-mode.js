/* demo-mode.js: デモモードの見え方と入切（§9.738・利用者の指示「実運用と切り離して一時的に操作や表示内容を見せるためだけのモード」）。
   状態の答えはサーバーの`GET /api/demo`の1つ（入れるのは開発者・メンテナンス者だけ・抜けるのは誰でも）。
   ここは**見せるだけ**——デモの置き場・仮データ・共有を閉じる決めはサーバー（`paths`・`demo_seed.rs`）が持つ。
   効くのは開き直したあと（置き場は起動時に1回だけ決まる）ので、入切は「開き直す」とひと続きで言う。 */
(function(){
 let st=null;
 const banner=()=>document.getElementById('demoBanner');
 const on=()=>!!(st&&st.active);

 function paint(){
  document.body.classList.toggle('is-demo',on());
  const b=banner();
  if(b)b.hidden=!on();
 }
 async function load(){
  try{st=await api('/api/demo',{quiet:true})}
  catch(e){WL.quiet.note('デモモードの状態を読めない（通常として続ける）',e);st=null}
  paint();
 }

 /* 入る・出る。サーバーが先に仮データを作ってから印を立てる（作れなければ入らない）。そのあと開き直す。 */
 async function set(next,reset,source){
  try{
   const r=await api('/api/demo',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({on:next,reset:!!reset,source:source||''})});
   st=r;paint();
   const sk=(r.imported&&r.imported.skipped)||[];
   /* 実データの写しで写せなかった元データは、開き直す前に言う（空のまま動くので、知らずに入ると「無い」と読まれる） */
   if(sk.length)await alertModal({title:'写せなかった元データがあります',message:'次の元データは、手元の写しがまだ無いため空のままです（共有には触れていません）。\n・'+sk.join('\n・')+'\n写しができてから、いったん実データへ戻って入り直すと取り込めます。'});
  }catch(e){await alertModal({title:next?'デモモードに入れませんでした':'デモモードを終われませんでした',message:e.message||String(e)});return}
  if(WL.base.inDesktopShell())await WL.restartApp(next?'デモモードに入るため開き直しますか？':'実データへ戻るため開き直しますか？（戻ると実運用のデータをそのまま使います）');
  else await alertModal({title:'開き直してください',message:'この画面は窓の外で開いています。窓を×で閉じて開き直すと、'+(next?'デモモード':'実運用')+'になります。'});
 }

 /* 「表示」の節＝入口。入れる端末（開発者・メンテナンス者）か、いまデモ中のときだけ出す。 */
 function sectionHtml(){
  if(!st)return '<p class="demo-note">状態を読めませんでした。</p>';
  if(st.active){
   const real=st.kind==='real';
   return '<p class="demo-note">いまデモモードです（実運用のデータには触れていません）。'+(real?'取り込んだ時点の実データの写しで動いています。取り込み直すには、いったんデモを終わってから入り直してください。':'')+'</p>'
    +'<div class="demo-actions">'+(real?'':'<button type="button" class="demo-btn" data-demo-reset>仮データを作り直して開き直す</button>')
    +'<button type="button" class="demo-btn is-go" data-demo-leave>デモを終わって実データに戻る</button></div>';
  }
  if(!st.canUse)return '<p class="demo-note">デモモードに入れるのは開発者・メンテナンス者だけです（この端末は「'+esc(st.role||'')+'」）。</p>';
  return '<p class="demo-note">実運用と切り離して、操作や表示を試すモードです。共有には書き込みません。入ると開き直します。</p>'
   +'<div class="demo-actions"><button type="button" class="demo-btn is-go" data-demo-enter-real>実データを取り込んでデモに入る</button>'
   +'<button type="button" class="demo-btn" data-demo-enter>仮データでデモに入る</button></div>'
   +'<p class="demo-note">実データ＝いまのマスタ・予定・元データを手元へ写し取って動かします（写した時点のまま・測定の記録は写しません）。</p>';
 }
 WL.lookSettings.register({
  key:'demo',
  title:'デモモード',
  when:()=>!!(st&&(st.active||st.canUse)),
  render(host){
   host.innerHTML='<div class="demo-sec">'+sectionHtml()+'</div>';
   host.querySelector('[data-demo-enter]')?.addEventListener('click',()=>set(true));
   host.querySelector('[data-demo-enter-real]')?.addEventListener('click',()=>set(true,false,'real'));
   host.querySelector('[data-demo-leave]')?.addEventListener('click',()=>set(false));
   host.querySelector('[data-demo-reset]')?.addEventListener('click',()=>set(true,true));
  },
 });

 WL.demoMode={load,on,paint,state:()=>st};
 WL.onReady(()=>{
  if(WL.base.inBrowser())return; // 入切はサーバー役の PC の物
  const b=banner();if(b)b.addEventListener('click',e=>{if(e.target.closest('[data-demo-leave]'))set(false)});
  load();
 });
})();
