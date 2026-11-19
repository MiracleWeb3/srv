'use strict';

const keyBytes = {Enter:'\r',Esc:'\x1b',Tab:'\t','⇧Tab':'\x1b[Z','←':'\x1b[D','↓':'\x1b[B','↑':'\x1b[A','→':'\x1b[C','^C':'\x03',Backspace:'\x7f',y:'y',n:'n'};
let cancelPadTap = () => {};
function sendKey(key) {
  if (!socket || socket.readyState!==WebSocket.OPEN || !active || ended()) { notice('Сессия недоступна для ввода'); return; }
  socket.send(JSON.stringify({type:'raw',text:keyBytes[key]}));
  if(prefs('haptics',true))navigator.vibrate?.(6);
}

// Touch scrolling the horizontal rail must not type the key underneath the finger.
function keyButton(key,label=key) {
  const el=document.createElement('button'); el.textContent=label;
  el.setAttribute('aria-label',key==='^C'?'Ctrl+C':key);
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
  $('keys').replaceChildren(...['Esc','Tab','⇧Tab','←','↓','↑','→','^C','y','n'].map(k=>keyButton(k)));
  $('pad-keys').replaceChildren(...[['Enter','⏎  Enter'],['Esc','Esc'],['Tab','Tab'],['^C','Ctrl+C'],['Backspace','⌫']].map(([k,v])=>keyButton(k,v)));
  const surface=$('trackpad'), glyph=surface.querySelector('.pad-cross');
  let touch, tap, lastPoint, flash;
  function cancelTap(){clearTimeout(tap);tap=null}
  cancelPadTap=()=>{cancelTap();touch=null};
  function signal(label,x,y) {
    const box=surface.getBoundingClientRect();
    surface.style.setProperty('--x',x-box.left+'px');surface.style.setProperty('--y',y-box.top+'px');
    surface.classList.remove('feedback');void surface.offsetWidth;surface.classList.add('feedback');
    glyph.textContent=label;clearTimeout(flash);
    flash=setTimeout(()=>{surface.classList.remove('feedback');glyph.textContent='✥'},320);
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
