'use strict';

const keyBytes = {Enter:'\r',Esc:'\x1b',Tab:'\t','⇧Tab':'\x1b[Z','←':'\x1b[D','↓':'\x1b[B','↑':'\x1b[A','→':'\x1b[C','^C':'\x03',Backspace:'\x7f',y:'y',n:'n'};
let cancelPadTap = () => {};
const modifiers=new Set();
function paintModifiers(){
  for(const el of $('mods').children)el.setAttribute('aria-pressed',String(modifiers.has(el.dataset.mod)));
}
function clearModifiers(){modifiers.clear();paintModifiers()}
function shortcutBytes(key){
  const shift=modifiers.has('Shift'),alt=modifiers.has('Alt'),ctrl=modifiers.has('Ctrl');
  const mod=1+Number(shift)+2*Number(alt)+4*Number(ctrl);
  const raw=keyBytes[key]??key;
  if(mod===1)return raw;
  if(['←','↓','↑','→'].includes(key))return '\x1b[1;'+mod+raw.at(-1);
  if(key==='Tab' && mod===2)return keyBytes['⇧Tab'];
  if(['Tab','Enter','Backspace','Esc'].includes(key))return '\x1b['+raw.charCodeAt(0)+';'+mod+'u';
  if(key.length!==1)return raw;
  const upper=key.toUpperCase();
  let ch=shift?upper:key;
  if(ctrl){
    if(/^[A-Z@\[\\\]\^_]$/.test(upper))ch=String.fromCharCode(upper.charCodeAt(0)&31);
    else if(key===' ')ch='\x00';
    else return '\x1b['+key.codePointAt(0)+';'+mod+'u';
  }
  return (alt?'\x1b':'')+ch;
}
function sendKey(key){
  if(!linkReady || !socket || socket.readyState!==WebSocket.OPEN || !active || ended() || current()?.read_only){
    notice('Сессия недоступна для ввода');return false;
  }
  socket.send(JSON.stringify({type:'raw',text:shortcutBytes(key)}));clearModifiers();
  if(prefs('haptics',true))navigator.vibrate?.(6);
  return true;
}
function interrupt(){
  if(!sendKey('^C'))return;
  if(nativeSelectionIn($('stage')))window.getSelection().removeAllRanges();
  term?.clearSelection();
}
function cShortcut(copyOnly){
  const draft=$('draft');
  const draftSelection=document.activeElement===draft && draft.value.slice(draft.selectionStart,draft.selectionEnd);
  const selected=draftSelection || outputSelection();
  if(selected || copyOnly)copyOutput(selected);
  else interrupt();
}
function handleCShortcut(e){
  if(!active || dialog.open || e.isComposing || e.keyCode===229 || e.altKey || modifiers.has('Alt'))return;
  if(e.code!=='KeyC' && e.key.toLowerCase()!=='c')return;
  const ctrl=e.ctrlKey || modifiers.has('Ctrl');
  const shift=e.shiftKey || modifiers.has('Shift');
  if(!ctrl && !(e.metaKey && outputSelection()))return;
  const draft=$('draft');
  if(!shift && !modifiers.size){
    if(e.target===draft && draft.selectionStart!==draft.selectionEnd)return;
    const selection=window.getSelection();
    if(!selection.isCollapsed && !$('stage').contains(selection.anchorNode))return;
  }
  e.preventDefault();
  e.stopPropagation();
  cShortcut(shift);
}

// Touch scrolling the horizontal rail must not type the key underneath the finger.
function keyButton(key,label=key) {
  const el=document.createElement('button'); el.textContent=label;
  el.setAttribute('aria-label',key);
  let pointer=null, timeout, repeat, x, y, held=false, owner;
  function clear() {
    pointer=null;clearTimeout(timeout);clearInterval(repeat);el.classList.remove('pressed');
  }
  el.onpointerdown=e=>{
    e.preventDefault();
    if(!e.isPrimary || e.button!==0 || pointer!==null)return;
    pointer=e.pointerId; owner=active; x=e.clientX;y=e.clientY;held=false;
    el.setPointerCapture(pointer);el.classList.add('pressed');
    timeout=setTimeout(()=>{
      if(owner!==active || document.hidden){clear();return}
      held=true;sendKey(key);
      repeat=setInterval(()=>{if(owner!==active || document.hidden)clear();else sendKey(key)},90);
    },330);
  };
  el.onpointermove=e=>{if(pointer===e.pointerId && Math.hypot(e.clientX-x,e.clientY-y)>10)clear()};
  el.onpointerup=e=>{
    if(pointer!==e.pointerId)return;
    e.preventDefault();if(!held && active===owner)sendKey(key);clear();
  };
  el.onpointercancel=el.onlostpointercapture=clear;
  el.onclick=e=>{if(e.detail===0)sendKey(key)};
  return el;
}

function installControls(){
  document.addEventListener('keydown',handleCShortcut,true);
  $('interrupt').onclick=interrupt;
  $('copy-output').onclick=()=>copyOutput(outputSelection());
  for(const [name,label] of [['Ctrl','Ctrl'],['Shift','⇧'],['Alt','Alt']]){
    const el=document.createElement('button');el.dataset.mod=name;el.textContent=label;
    el.setAttribute('aria-label',name);el.setAttribute('aria-pressed','false');
    el.title=name+' · следующая клавиша';
    el.onclick=()=>{if(modifiers.has(name))modifiers.delete(name);else modifiers.add(name);paintModifiers()};
    $('mods').append(el);
  }
  $('keys').replaceChildren(...[['Esc','Esc'],['Tab','Tab'],['⇧Tab','⇧Tab'],['y','y'],['n','n']].map(([key,label])=>keyButton(key,label)));
  $('pad-keys').replaceChildren(...[['←','◀'],['↓','▼'],['↑','▲'],['→','▶'],['Backspace','⌫'],['Enter','↵']].map(([key,label])=>keyButton(key,label)));
  const surface=$('trackpad'), glyph=surface.querySelector('.pad-cross');
  let touch, tap, lastPoint, flash;
  function cancelTap(){clearTimeout(tap);tap=null}
  cancelPadTap=()=>{cancelTap();touch=null};
  function signal(label,x,y) {
    const box=surface.getBoundingClientRect();
    surface.style.setProperty('--x',x-box.left+'px');surface.style.setProperty('--y',y-box.top+'px');
    surface.classList.remove('feedback');void surface.offsetWidth;surface.classList.add('feedback');
    glyph.textContent=label;clearTimeout(flash);
    flash=setTimeout(()=>{surface.classList.remove('feedback');glyph.textContent=''},320);
  }
  surface.onpointerdown=e=>{
    e.preventDefault();if(!e.isPrimary || e.button!==0)return;
    touch={id:e.pointerId,x:e.clientX,y:e.clientY,moved:false,at:performance.now()};
    surface.setPointerCapture(e.pointerId);
  };
  surface.onpointermove=e=>{
    if(!touch || touch.id!==e.pointerId)return;
    const dx=e.clientX-touch.x,dy=e.clientY-touch.y;
    const dist=Math.max(Math.abs(dx),Math.abs(dy));
    if(dist<24)return;
    cancelTap();touch.moved=true;
    const key=Math.abs(dx)>Math.abs(dy)?(dx>0?'→':'←'):(dy>0?'↓':'↑');
    sendKey(key);signal(key,e.clientX,e.clientY);touch.x=e.clientX;touch.y=e.clientY;
  };
  surface.onpointerup=e=>{
    if(!touch || touch.id!==e.pointerId)return;
    e.preventDefault();const short=!touch.moved && performance.now()-touch.at<450;touch=null;
    if(!short)return;
    if(tap && Math.hypot(e.clientX-lastPoint.x,e.clientY-lastPoint.y)<28){
      cancelTap();sendKey('Esc');signal('Esc',e.clientX,e.clientY);
    }else{
      const owner=active;lastPoint={x:e.clientX,y:e.clientY};
      cancelTap();tap=setTimeout(()=>{tap=null;if(owner===active){sendKey('Enter');signal('↵',lastPoint.x,lastPoint.y)}},245);
    }
  };
  surface.onpointercancel=()=>{touch=null;cancelTap()};
  surface.onclick=e=>{if(e.detail===0)sendKey('Enter')};
}
