'use strict';
const fs=require('node:fs');
process.stdin.setRawMode(true);process.stdin.resume();
let choice='Yes',confirmed=false;
function paint(){
  process.stdout.write('\x1b[H\x1b[2JПроект открыт\r\nPTY · READY\r\n\r\n◀ Yes ▶ No\r\nВыбор: '+choice+
    (confirmed?'\r\nПодтверждено: '+choice:'')+
    '\r\n╰──────────╯\r\n\r\n\x60\x60\x60js\r\nconst port = 3000;\r\n\x60\x60\x60\r\n');
}
process.stdout.write('\x1b[?1049h\x1b[?2004h');paint();
process.stdin.on('data',b=>{
  fs.appendFileSync('captured',b);
  const data=b.toString();
  if(data.includes('\x1b[C')){choice='No';confirmed=false}
  if(data.includes('\x1b[D')){choice='Yes';confirmed=false}
  if(data.includes('\r'))confirmed=true;
  paint();
});
