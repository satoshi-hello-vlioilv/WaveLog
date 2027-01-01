/* timekeys.js: 日時の欄（`datetime-local`）を人と同じに1つずつ打つ道具（§9.892）。測定画面と作業スケジュールの網が同じ打ち方を使う。 */
'use strict';
const FROM='2026-12-31T07:05',HOUR=['ArrowRight','ArrowRight','ArrowRight'];
/* [何をする, 打つキー, 残るはずの時刻]。どれも `FROM` が入っている欄から始める。 */
const KEYS=[
 ['時を1つの数字で直す',[...HOUR,'9'],'2026-12-31T09:05'],
 ['時を2つの数字で直す',[...HOUR,'1','0'],'2026-12-31T10:05'],
 ['時を消して打ち直す',[...HOUR,'Backspace','9'],'2026-12-31T09:05'],
 ['分を直す',[...HOUR,'ArrowRight','4','5'],'2026-12-31T07:45'],
 ['日を直す',['ArrowRight','3','0'],'2026-12-30T07:05'],
 ['時を消したまま離れる（前のまま）',[...HOUR,'Backspace'],FROM],
 ['年を26と打つ（前のまま）',['ArrowRight','ArrowRight','2','6'],FROM]];
/* 日付だけの欄（「2026-12-31」から）と、時刻だけの欄（「07:05」から）。 */
const DATE_FROM='2026-12-31',DATE_KEYS=[
 ['月を10',['1','0'],'2026-10-31'],
 ['日を15',['ArrowRight','1','5'],'2026-12-15'],
 ['年を2025',['ArrowRight','ArrowRight','2','0','2','5'],'2025-12-31'],
 ['日を消したまま離れる（前のまま）',['ArrowRight','Backspace'],DATE_FROM],
 ['年を26と打つ（前のまま）',['ArrowRight','ArrowRight','2','6'],DATE_FROM]];
const CLOCK_FROM='07:05',CLOCK_KEYS=[
 ['時を10',['1','0'],'10:05'],
 ['分を45',['ArrowRight','4','5'],'07:45'],
 ['時を消したまま離れる（前のまま）',['Backspace'],CLOCK_FROM]];
async function typeTime(page,sel,keys){
 const h=(await page.locator(sel).boundingBox()).height;
 await page.click(sel,{position:{x:8,y:h/2}});
 for(const k of keys){
  await page.keyboard.press(k);
  await page.waitForTimeout(70);   // 固定待ち: 人が打つ間隔そのもの（このあいだに画面が描き直されると、打ちかけの欄が消える）
 }
}
const leave=page=>page.evaluate(()=>document.activeElement.blur());
const local=iso=>{if(!iso)return '';const d=new Date(iso),p=n=>String(n).padStart(2,'0');return `${d.getFullYear()}-${p(d.getMonth()+1)}-${p(d.getDate())}T${p(d.getHours())}:${p(d.getMinutes())}`};
module.exports={FROM,HOUR,KEYS,DATE_FROM,DATE_KEYS,CLOCK_FROM,CLOCK_KEYS,typeTime,leave,local};
