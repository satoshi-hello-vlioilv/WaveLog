/* PNG を1画素ずつ比べる（`tests/visual/run.sh compare`）。見た目を変えない書き換えの前後で、1画素も動いていないことを確かめる。
   Playwright の撮った PNG（8bit・RGB か RGBA・非インターレース）だけを読む。ほかの形は、比べずに言って落とす。

     node tests/visual/pngdiff.js 基準の置き場 比較の置き場 [--out 差分の置き場] [--tol 許容差]
   終了コード: 0＝全部同じ ／ 1＝違いがある ／ 2＝比べる物が無い */
'use strict';
const fs=require('fs'),path=require('path'),zlib=require('zlib');
const HEAD=Buffer.from('\x89PNG\r\n\x1a\n','latin1'),BPP={2:3,6:4};

/* → {w,h,bpp,px}（px は1行ずつフィルタを戻した画素） */
function readPng(file){
 const d=fs.readFileSync(file);
 if(!d.subarray(0,8).equals(HEAD))throw new Error('PNG ではない');
 let w=0,h=0,bpp=0;const idat=[];
 for(let p=8;p<d.length;){
  const n=d.readUInt32BE(p),kind=d.toString('latin1',p+4,p+8),b=d.subarray(p+8,p+8+n);p+=n+12;
  if(kind==='IHDR'){
   [w,h,bpp]=[b.readUInt32BE(0),b.readUInt32BE(4),BPP[b[9]]];
   if(b[8]!==8||!bpp||b[12])throw new Error(`読めない形（深さ ${b[8]}・色 ${b[9]}・インターレース ${b[12]}）`);
  }else if(kind==='IDAT')idat.push(b);
 }
 return {w,h,bpp,px:unfilter(zlib.inflateSync(Buffer.concat(idat)),w*bpp,h,bpp)};
}
function unfilter(raw,stride,h,bpp){
 const out=Buffer.alloc(stride*h);
 const paeth=(a,b,c)=>{const p=a+b-c,pa=Math.abs(p-a),pb=Math.abs(p-b),pc=Math.abs(p-c);return pa<=pb&&pa<=pc?a:pb<=pc?b:c};
 const add=[()=>0,a=>a,(a,b)=>b,(a,b)=>(a+b)>>1,paeth];
 for(let y=0;y<h;y++){
  const at=y*(stride+1),f=add[raw[at]],o=y*stride;
  for(let i=0;i<stride;i++){
   const a=i>=bpp?out[o+i-bpp]:0,b=y?out[o+i-stride]:0,c=y&&i>=bpp?out[o+i-stride-bpp]:0;
   out[o+i]=raw[at+1+i]+f(a,b,c);
  }
 }
 return out;
}
function writePng(file,w,h,rgb){
 const raw=Buffer.alloc((w*3+1)*h);
 for(let y=0;y<h;y++)rgb.copy(raw,y*(w*3+1)+1,y*w*3,(y+1)*w*3);
 const chunk=(kind,b)=>{const t=Buffer.concat([Buffer.from(kind,'latin1'),b]),n=Buffer.alloc(4),crc=Buffer.alloc(4);
  n.writeUInt32BE(b.length);crc.writeUInt32BE(zlib.crc32(t));return Buffer.concat([n,t,crc])};
 const ihdr=Buffer.alloc(13);ihdr.writeUInt32BE(w,0);ihdr.writeUInt32BE(h,4);ihdr[8]=8;ihdr[9]=2;
 fs.writeFileSync(file,Buffer.concat([HEAD,chunk('IHDR',ihdr),chunk('IDAT',zlib.deflateSync(raw)),chunk('IEND',Buffer.alloc(0))]));
}
/* → {why}（比べられない）か {diff,total,box}。違う画素は赤、同じ所は薄く残す（どこが変わったかの位置が分かる） */
function compare(a,b,tol,out){
 const A=readPng(a),B=readPng(b);
 if(A.w!==B.w||A.h!==B.h)return {why:`大きさが違う ${A.w}x${A.h} → ${B.w}x${B.h}`};
 const total=A.w*A.h,img=out&&Buffer.alloc(total*3),box=[Infinity,Infinity,-1,-1];
 let diff=0;
 for(let i=0;i<total;i++){
  const p=i*A.bpp,q=i*B.bpp;
  const far=Math.max(Math.abs(A.px[p]-B.px[q]),Math.abs(A.px[p+1]-B.px[q+1]),Math.abs(A.px[p+2]-B.px[q+2]))>tol;
  if(far){
   const x=i%A.w,y=(i/A.w)|0;diff++;
   box[0]=Math.min(box[0],x);box[1]=Math.min(box[1],y);box[2]=Math.max(box[2],x);box[3]=Math.max(box[3],y);
  }
  if(img){const g=200+(((A.px[p]+A.px[p+1]+A.px[p+2])/3|0)*55/255|0);img.set(far?[255,0,0]:[g,g,g],i*3)}
 }
 if(img)writePng(out,A.w,A.h,img);
 return {diff,total,box};
}
function main(argv){
 const opt=k=>{const i=argv.indexOf(k);return i<0?null:argv.splice(i,2)[1]};
 const out=opt('--out'),tol=Number(opt('--tol')||0),[base,head]=argv;
 const pngs=d=>fs.existsSync(d)?fs.readdirSync(d).filter(n=>n.endsWith('.png')).sort():[];
 const names=pngs(base);
 if(!names.length){console.log('基準の画像がありません:',base);return 2}
 if(out)fs.mkdirSync(out,{recursive:true});
 let same=0;
 for(const n of names){
  let say;
  try{
   const r=fs.existsSync(path.join(head,n))?compare(path.join(base,n),path.join(head,n),tol,out&&path.join(out,n)):{why:'比べる画像が無い'};
   if(r.diff===0)same++;
   say=r.why||(r.diff?`相違 ${r.diff}画素 ${(r.diff/r.total*100).toFixed(3)}% (${r.box.slice(0,2)})-(${r.box.slice(2)})`:'一致');
  }catch(e){say='読めない: '+e.message}
  console.log(n.padEnd(38),say);
 }
 const extra=pngs(head).filter(n=>!names.includes(n));
 console.log(`\n  基準 ${names.length}枚 / 一致 ${same}枚 / 違う・比べられない ${names.length-same}枚`+(extra.length?` / 基準に無い ${extra.join('・')}`:''));
 return same===names.length?0:1;
}
process.exit(main(process.argv.slice(2)));
