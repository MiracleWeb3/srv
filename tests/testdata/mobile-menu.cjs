'use strict';
const fs=require('node:fs');
process.stdin.setRawMode(true);process.stdin.resume();
let choice='Yes',confirmed=false;
function paint(){
  const green='\x1b[38;5;115m',dim='\x1b[38;5;146m',accent='\x1b[38;5;183m',reset='\x1b[0m';
  const screen=[
    accent+'project'+reset+' · проверка окружения',
    green+'✓'+reset+' Проект открыт  '+dim+'[main]'+reset,
    green+'✓'+reset+' PTY подключён  '+dim+'READY'+reset,
    '',
    'Показать изменения проекта?',
    (choice==='Yes'?accent+'▸ Yes'+reset:'  Yes')+'    '+(choice==='No'?accent+'▸ No'+reset:'  No'),
    'Выбор: '+choice,
    ...(confirmed?['Подтверждено: '+choice]:[]),
    dim+'╰──────────╯'+reset,'','\x60\x60\x60js','const port = 3000;','\x60\x60\x60'
  ];
  process.stdout.write('\x1b[H\x1b[2J'+screen.join('\r\n')+'\r\n');
}
process.stdout.write('\x1b[?1049h\x1b[?2004h');paint();
process.stdout.on('resize',paint);
process.stdin.on('data',b=>{
  fs.appendFileSync('captured',b);
  const data=b.toString();
  if(data.includes('\x1b[C')){choice='No';confirmed=false}
  if(data.includes('\x1b[D')){choice='Yes';confirmed=false}
  if(data.includes('\r'))confirmed=true;
  paint();
});
