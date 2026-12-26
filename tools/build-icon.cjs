const fs = require("node:fs");
const path = require("node:path");
const zlib = require("node:zlib");

// Bold geometric AM on a graphite tile. Coordinates are in a 100-unit square.
function ink(x,y) {
  if(y<28||y>=72) return false;
  const t=(y-28)/44;
  const a=Math.abs(x-29);
  if(a<6+14*t && (a>Math.max(-1,-3+13*t) || (y>=55&&y<63))) return true;
  if(x<52||x>=90) return false;
  const m=Math.abs(x-71);
  return m>=10 || (m>=10-23*t && m<20-22*t && t<0.82);
}
const be = n => {const b=Buffer.alloc(4); b.writeUInt32BE(n); return b};
function chunk(name,data) {
  const block=Buffer.concat([Buffer.from(name),data]);
  return Buffer.concat([be(data.length),block,be(zlib.crc32(block))]);
}
function png(size) {
  const raw=Buffer.alloc(size*(4*size+1));
  const samples=size<=32?12:4;
  for(let y=0;y<size;y++) for(let x=0;x<size;x++){
    let filled=0,white=0;
    for(let i=0;i<samples;i++) for(let j=0;j<samples;j++){
      const u=(x+(i+.5)/samples)*100/size,v=(y+(j+.5)/samples)*100/size;
      const dx=Math.max(0,Math.abs(u-50)-28),dy=Math.max(0,Math.abs(v-50)-28);
      if(dx*dx+dy*dy>22*22) continue;
      filled++;
      if(ink(u,v)) white++;
    }
    const p=y*(4*size+1)+1+4*x;
    for(const [i,b] of [31,32,36].entries()) raw[p+i]=filled?Math.round(b+(255-b)*white/filled):0;
    raw[p+3]=Math.round(255*filled/samples/samples);
  }
  return Buffer.concat([Buffer.from("89504e470d0a1a0a","hex"),
    chunk("IHDR",Buffer.concat([be(size),be(size),Buffer.from([8,6,0,0,0])])),
    chunk("IDAT",zlib.deflateSync(raw)),chunk("IEND",Buffer.alloc(0))]);
}
const sizes=[64,16,24,32,40,48,96,128,256];
const header=Buffer.alloc(6+16*sizes.length);
header.writeUInt16LE(1,2);
header.writeUInt16LE(sizes.length,4);
let offset=header.length;
const images=sizes.map((size,i)=>{
  const data=png(size), at=6+16*i;
  header[at]=header[at+1]=size%256;
  header.writeUInt16LE(1,at+4);
  header.writeUInt16LE(32,at+6);
  header.writeUInt32LE(data.length,at+8);
  header.writeUInt32LE(offset,at+12);
  offset+=data.length;
  return data;
});
const write=(file,data)=>fs.writeFileSync(path.join(__dirname,"..",file),data);
write("desktop/icons/icon.ico",Buffer.concat([header,...images]));
write("VRM-editor/assets/tray.png",png(64));
write("desktop/icons/am.png",png(256));
