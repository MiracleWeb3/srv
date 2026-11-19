'use strict';
// One localStorage record per submission also survives reload and concurrent tabs.
// Retrying an acknowledged ID is harmless for the lifetime of its specific PTY.
let draining=false, deliveryRetry, nextAttempt=0;
const outboxPrefix=()=>store('outbox:');
function queued(){
  const prefix=outboxPrefix(),rows=[];
  for(const key of Object.keys(localStorage)){
    if(!key.startsWith(prefix))continue;
    try{const item=JSON.parse(localStorage.getItem(key));if(item && item.id && item.session)rows.push(item)}catch{}
  }
  return rows.sort((a,b)=>a.at-b.at || a.id.localeCompare(b.id));
}
function queueLabel(){
  const n=queued().length,b=$('queue');
  b.hidden=!n;b.textContent=n?'⏳ В очереди: '+n:'';
}
function enqueue(session,text){
  if(new TextEncoder().encode(text).length>128*1024 || /[\x00\x1b]/.test(text))throw Error('Промпт слишком длинный или содержит управляющий символ');
  const id=crypto.randomUUID().replaceAll('-','');
  const at=Math.max(Date.now(),nextAttempt+1);nextAttempt=at;
  localStorage.setItem(outboxPrefix()+id,JSON.stringify({id,session,text,at}));
  queueLabel();
}
function showQueue(){
  const rows=queued().map(item=>button(item.text,()=>copyText(item.text)));
  pane('Очередь · нажмите текст для копирования',rows);
}
async function drainQueue(){
  if(draining || !navigator.onLine || !queued().length)return;
  draining=true;clearTimeout(deliveryRetry);
  const blocked=new Set();
  try{
    for(const item of queued()){
      const dest=sessions.find(s=>s.id===item.session);
      if(!dest || dest.exited || blocked.has(item.session) || item.session===active && !linkReady)continue;
      try{
        await api(target('input',item.session),{type:'prompt',text:item.text},false,
          {'Idempotency-Key':item.id},AbortSignal.timeout(7000));
        localStorage.removeItem(outboxPrefix()+item.id);
      }catch(e){
        blocked.add(item.session);
        if(e.status && e.status<500)notice(e.message);
      }
    }
  }finally{
    draining=false;queueLabel();
    if(blocked.size)deliveryRetry=setTimeout(drainQueue,2500);
  }
}
window.addEventListener('storage',e=>{
  if(e.key?.startsWith(outboxPrefix())){queueLabel();drainQueue()}
});
