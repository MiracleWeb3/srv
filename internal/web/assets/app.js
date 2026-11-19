'use strict';
const $=id=>document.getElementById(id), base=new URL('./',location.href);
const store=name=>'srv:'+base.pathname+':'+name;
const prefs=(name,fallback)=>{try{return JSON.parse(localStorage.getItem(store(name)))??fallback}catch{return fallback}};
const save=(name,value)=>localStorage.setItem(store(name),JSON.stringify(value));
const dialog=$('dialog'), content=$('content');
let sessions=[], catalog, active='', socket, term, retry, backoff=250, toastTimer, wakeLock, refreshSeq=0;
let view=prefs('view','terminal'), linkReady=false, heartbeat,waitingNonce='',historyLines=[];
let recentStatus=new Map();
let liveEnded=false, sheetKind='', rowSignature='', touching=false, deferred=[], deferredSize=0, needSnapshot=false;
const target=(op,id=active)=>'sessions/'+id+'/'+op;
const current=()=>sessions.find(s=>s.id===active);
const ended=()=>!!(liveEnded || current()?.exited);
function notice(message){
  $('notice').textContent=message;clearTimeout(toastTimer);
  toastTimer=setTimeout(()=>$('notice').textContent='',3600);
}
function button(text,action){
  const el=document.createElement('button');el.textContent=text;
  el.onclick=async()=>{try{await action()}catch(e){notice(e.message)}};
  return el;
}
async function api(route,body,png=false,headers={},signal){
  const options=body===undefined?{}:{method:'POST',headers:{'Content-Type':png?'image/png':'application/json',...headers},signal,body:png?body:JSON.stringify(body)};
  const response=await fetch(new URL('api/'+route,base),options);
  if(response.status===401){location.reload();throw Error('Войдите снова')}
  if(!response.ok)throw Object.assign(Error((await response.text()).trim()||'Сессия недоступна'),{status:response.status});
  if(response.status!==204)return response.json();
}
function title(s){return (s.dir.split('/').filter(Boolean).pop()||s.dir)+' · '+(catalog?.agents.find(a=>a.id===s.agent)?.name||s.agent)}
function status(s){return s.exited?'Завершён':Date.now()-s.updated<4000?'Работает':'Готово'}
function dotClass(label){return 'dot '+(label==='Работает'?'busy':label==='Готово'?'ready':'')}
function renderStatus(){
  const s=current(), label=s?status(s):'';
  $('signal').className=dotClass(label);$('session-name').textContent=s?title(s):catalog?.personal?'Личное':'Общее';
  $('sessions').title=s?title(s)+' · '+label:'Сессии';
  $('sessions').setAttribute('aria-description',label);
  if(dialog.open && sheetKind==='sessions')fillSessionSheet();
}
async function refresh(){
  const seq=++refreshSeq,rows=await api('sessions');
  if(seq!==refreshSeq)return;
  const nextStatus=new Map(rows.map(s=>[s.id,status(s)]));
  if(prefs('vibrate',false) && rows.some(s=>recentStatus.get(s.id)==='Работает' && nextStatus.get(s.id)==='Готово'))navigator.vibrate?.(45);
  recentStatus=nextStatus;sessions=rows;
  if(!active || !rows.some(s=>s.id===active))select(rows.find(s=>s.id===prefs('last',''))?.id || rows[0]?.id || '');
  renderStatus();drainQueue();
}
function net(text){$('network').hidden=!active || !text || ended();$('connection').textContent=text;$('connection').hidden=!text}
function disconnect(){linkReady=false;clearTimeout(heartbeat);waitingNonce='';clearTimeout(retry);if(socket){socket.onclose=null;socket.onmessage=null;socket.close();socket=null}}
function setView(value,remember=true){
  view=value;if(remember)save('view',value);
  $('terminal-view').hidden=!active || value==='reader';$('reader').hidden=!active || value!=='reader';
  $('mode-terminal').setAttribute('aria-pressed',String(value==='terminal'));
  $('mode-reader').setAttribute('aria-pressed',String(value==='reader'));
  if(value==='reader')scheduleReader();else scheduleSize();
}
$('mode-reader').onclick=()=>setView('reader');$('mode-terminal').onclick=()=>setView('terminal');

function select(id){
  if(id===active&&term)return;
  cancelPadTap();clearPress();disconnect();term?.dispose();term=null;$('terminal').replaceChildren();
  touching=false;deferred=[];deferredSize=0;needSnapshot=false;liveEnded=false;
  active=id;historyLines=[];backoff=250;save('last',id);resetReader();
  $('empty').hidden=!!id;$('composer').hidden=!id;loadComposer();renderStatus();net('');
  if(!id){setView(view,false);return}
  $('terminal-view').hidden=false;
  const s=current();
  // xterm 6 uses its DOM renderer when no canvas/WebGL addon is loaded.
  term=new Terminal({cols:s?.cols||80,rows:s?.rows||24,fontFamily:'monospace',fontSize:font,
    minimumContrastRatio:4.5,scrollback:6500,theme:{background:'#090a0f',foreground:'#f4f4f6',
      brightBlack:'#8e93a8',cursor:'#c3b1ff',selectionBackground:'#52426d'}});
  term.loadAddon(new WebLinksAddon.WebLinksAddon((_,uri)=>{
    try{const u=new URL(uri);if(['http:','https:'].includes(u.protocol))window.open(u.href,'_blank','noopener,noreferrer')}catch{}
  }));
  term.open($('terminal'));fitFont();setView(view,false);
  term.textarea.setAttribute('autocapitalize','off');term.textarea.setAttribute('autocorrect','off');term.textarea.spellcheck=false;
  if(matchMedia('(pointer:coarse)').matches)term.textarea.inputMode='none';
  term.onData(text=>{if(socket?.readyState===WebSocket.OPEN)socket.send(JSON.stringify({type:'raw',text}))});
  connect(id);
}
function writeFrame(f){
  if(term.cols!==f.cols || term.rows!==f.rows){term.resize(f.cols,f.rows);fitFont()}
  if(f.snapshot)historyLines=[];
  if(f.history){historyLines=historyLines.concat(f.history).slice(-6000)}
  term.write(f.data,()=>{fitFont();scheduleReader()});
}
function flushSelection(){
  if(!term || touching || nativeSelectionIn($('terminal')))return;
  if(needSnapshot){needSnapshot=false;connect(active)}
  else for(const frame of deferred)writeFrame(frame);
  deferred=[];deferredSize=0;scheduleReader();
}
// Touch emulation and some WebViews omit the browser's word-selection gesture.
function selectWordAt(x,y){
  const rows=$('terminal').querySelector('.xterm-rows');
  if(!rows || nativeSelectionIn(rows))return false;
  const caret=document.caretPositionFromPoint?.(x,y),range=document.createRange();
  const hit=caret || document.caretRangeFromPoint?.(x,y);
  const node=caret?.offsetNode || hit?.startContainer;
  if(node?.nodeType!==Node.TEXT_NODE || !rows.contains(node))return false;
  const offset=caret?.offset ?? hit.startOffset;
  const word=Array.from(node.textContent.matchAll(/[^\s]+/gu)).find(m=>m.index<=offset && offset<=m.index+m[0].length);
  if(!word)return false;
  range.setStart(node,word.index);range.setEnd(node,word.index+word[0].length);
  const selection=window.getSelection();selection.removeAllRanges();selection.addRange(range);
  return true;
}
let longPress,pressOrigin,selectedByTimer=false;
function clearPress(){clearTimeout(longPress);pressOrigin=null}
$('terminal').addEventListener('pointerdown',e=>{
  if(e.pointerType!=='touch')return;
  clearPress();touching=true;selectedByTimer=false;
  if(!e.isPrimary)return;
  pressOrigin={x:e.clientX,y:e.clientY};
  longPress=setTimeout(()=>{selectedByTimer=selectWordAt(e.clientX,e.clientY)},580);
});
$('terminal').addEventListener('pointermove',e=>{
  if(pressOrigin && Math.hypot(e.clientX-pressOrigin.x,e.clientY-pressOrigin.y)>9)clearPress();
});
$('terminal').addEventListener('touchend',e=>{
  if(selectedByTimer && e.cancelable)e.preventDefault();
  selectedByTimer=false;
},{passive:false});
for(const name of ['pointerup','pointercancel'])document.addEventListener(name,()=>{
  if(!touching)return;clearPress();touching=false;setTimeout(flushSelection,180);
});
$('terminal').addEventListener('mousedown',e=>{
  if(matchMedia('(pointer:coarse)').matches && e.target.closest('.xterm-rows'))e.stopPropagation();
},true);
document.addEventListener('selectionchange',flushSelection);
function connect(id){
  if(!id || id!==active)return;
  disconnect();net('↻ Сеть…');
  const url=new URL('api/'+target('stream',id),base);url.searchParams.set('v','2');url.protocol=location.protocol==='https:'?'wss:':'ws:';
  const ws=new WebSocket(url);socket=ws;
  function timeout(ms){
    clearTimeout(heartbeat);heartbeat=setTimeout(()=>{
      if(socket===ws && !ended()){net('↻ Сеть…');connect(id)}
    },ms);
  }
  function probe(){
    waitingNonce=crypto.randomUUID();ws.send(JSON.stringify({type:'ping',text:waitingNonce}));timeout(5000);
  }
  timeout(5000);
  ws.onopen=()=>{if(ws===socket)probe()};
  ws.onmessage=e=>{
    if(ws!==socket || id!==active)return;
    const f=JSON.parse(e.data);
    if(f.type==='ping'){if(!waitingNonce)probe();return}
    if(f.type==='pong'){
      if(f.text!==waitingNonce)return;waitingNonce='';linkReady=true;backoff=250;net('');timeout(20000);
      drainQueue();scheduleSize();return;
    }
    if(touching || nativeSelectionIn($('terminal'))){
      if(!needSnapshot){deferredSize+=f.data.length;
        if(deferredSize<=512*1024)deferred.push(f);else{deferred=[];needSnapshot=true}
      }
    }else{flushSelection();if(socket===ws)writeFrame(f)}
    if(f.exited){clearTimeout(heartbeat);linkReady=false;liveEnded=true;net('Сессия завершена');composeState()}
  };
  ws.onclose=()=>{
    if(ws!==socket || id!==active || liveEnded)return;
    linkReady=false;clearTimeout(heartbeat);net('↻ Сеть…');retry=setTimeout(()=>connect(id),backoff);backoff=Math.min(5000,backoff*2);
  };ws.onerror=()=>ws.close();
}
function resume(){
  if(document.hidden)return;
  if(active && !ended())connect(active);
  refresh().catch(()=>{});updateWake();
}
document.addEventListener('visibilitychange',resume);window.addEventListener('online',resume);window.addEventListener('offline',()=>{if(active && !ended()){disconnect();net('↻ Сеть…')}});
async function updateWake(){
  if(!prefs('wake',false) || document.hidden){await wakeLock?.release().catch(()=>{});wakeLock=null;return}
  if(wakeLock && !wakeLock.released)return;
  try{wakeLock=await navigator.wakeLock.request('screen')}
  catch{save('wake',false);notice('Удержание экрана недоступно')}
}
function pane(label,items,kind=''){
  sheetKind=kind;$('sheet-title').textContent=label;content.replaceChildren(...items);
  content.scrollTop=0;if(!dialog.open)dialog.showModal();
}
function fillSessionSheet(){
  const signature=JSON.stringify(sessions.map(s=>[s.id,s.id===active,title(s),status(s)]));
  if(signature===rowSignature)return;
  rowSignature=signature;
  const items=sessions.map(s=>{
    const row=button('',()=>{select(s.id);dialog.close()});
    row.className='session-row';row.dataset.id=s.id;row.setAttribute('aria-current',String(s.id===active));
    const dot=document.createElement('i'),name=document.createElement('strong'),tag=document.createElement('small');
    dot.className=dotClass(status(s));name.textContent=title(s);tag.textContent=status(s);
    row.append(dot,name,tag);return row;
  });
  const add=button('＋ Запустить агента',newSession);add.className='primary';items.push(add);
  const focused=content.contains(document.activeElement)?document.activeElement.dataset.id:null;
  content.replaceChildren(...items);
  if(focused)items.find(b=>b.dataset.id===focused)?.focus({preventScroll:true});
}
$('sessions').onclick=()=>{rowSignature='';pane(catalog?.personal?'Личные сессии':'Общие сессии',[],'sessions');fillSessionSheet()};
$('dismiss').onclick=()=>dialog.close();
dialog.onclick=e=>{if(e.target===dialog)dialog.close()};
const sheet=dialog.querySelector('.sheet'),head=dialog.querySelector('.sheet-head');
let drag=null;
head.onpointerdown=e=>{
  if(e.target.closest('button') || !e.isPrimary)return;
  drag=e.clientY;head.setPointerCapture(e.pointerId);
};
head.onpointermove=e=>{if(drag!==null)sheet.style.transform='translateY('+Math.max(0,e.clientY-drag)+'px)'};
head.onpointerup=e=>{if(drag!==null && e.clientY-drag>52)dialog.close();drag=null;sheet.style.transform=''};
head.onpointercancel=dialog.onclose=()=>{drag=null;sheet.style.transform=''};
function newSession(){
  if(!catalog)return;
  pane('1 · Сервер',Object.keys(catalog.hosts).map(h=>button(h==='local'?'Этот сервер':h,()=>pickDir(h))));
}
$('first').onclick=newSession;
function pickDir(host){
  const field=document.createElement('input');field.placeholder='~/projects/my-app';field.setAttribute('aria-label','Путь к папке');
  const next=()=>{if(field.value.trim())pickAgent(host,field.value.trim())};
  field.onkeydown=e=>{if(e.key==='Enter')next()};
  pane('2 · Папка проекта',[field,button('Использовать свой путь',next),...catalog.hosts[host].map(dir=>button(dir,()=>pickAgent(host,dir))),button('← Серверы',newSession)]);
}
function pickAgent(host,dir){
  let starting=false;
  pane('3 · Агент',catalog.agents.map(a=>button(a.name,async()=>{
    if(starting)return;starting=true;
    try{
      const {cols,rows}=geometry();
      const s=await api('sessions',{host,dir,agent:a.id,cols,rows});
      ++refreshSeq;sessions.push(s);select(s.id);dialog.close();await refresh();
    }finally{starting=false}
  })).concat(button('← Папки',()=>pickDir(host))));
}
async function copyText(text){await navigator.clipboard.writeText(text);notice('Скопировано')}
function confirmAction(op){
  const s=current();if(!s)return;
  const label=op==='close'?'Закрыть':'Перезапустить';
  pane(label+' '+title(s)+'?',[button(label,async()=>{
    const created=await api(target(op,s.id),{});dialog.close();await refresh();if(created)select(created.id);
  }),button('Отмена',()=>dialog.close())]);
}
function settings(){
  const row=fontRow();
  const wake=button('',async()=>{save('wake',!prefs('wake',false));await updateWake();wakeLabel()});
  const wakeLabel=()=>wake.textContent='Не гасить экран · '+(prefs('wake',false)?'вкл':'выкл');wakeLabel();
  const buzz=button('',()=>{save('vibrate',!prefs('vibrate',false));buzzLabel()});
  const buzzLabel=()=>buzz.textContent='Вибрация при готовности · '+(prefs('vibrate',false)?'вкл':'выкл');buzzLabel();
  const items=[row,wake,buzz,button('Быстрые промпты…',editSnippets)];
  if(catalog?.canInvite)items.unshift(button('Пригласить в общее пространство',async()=>{
    const link=await api('team-invite',{});
    const field=document.createElement('input');field.readOnly=true;field.value=link;field.setAttribute('aria-label','Одноразовая ссылка для сотрудника');
    const key=new URLSearchParams(new URL(link).hash.slice(1)).get('pair');
    pane('Приглашение на один час',[field,button('Копировать ссылку',()=>copyText(link)),
      button('Копировать ключ',()=>copyText(key)),button('Открыть общее пространство',()=>location.assign(link))]);
  }));
  if(active)items.push(button('↻ Перерисовать экран',async()=>{await api(target('redraw'),{});dialog.close()}),button('Копировать весь экран',()=>copyText(bufferLines(term,true).join('\n'))),
    button('Перезапустить агента',()=>confirmAction('restart')),button('Закрыть сессию',()=>confirmAction('close')));
  pane('Действия',items);
}
$('menu').onclick=settings;
async function init(){
  $('queue').onclick=showQueue;queueLabel();installGeometry();installControls();installComposer();catalog=await api('catalog');await refresh();
  setInterval(()=>{if(!document.hidden)refresh().catch(()=>{})},2000);
  updateWake();navigator.serviceWorker?.register('sw.js').catch(()=>{});
}
init().catch(e=>{notice(e.message);net('Нет связи');setTimeout(()=>location.reload(),4000)});
