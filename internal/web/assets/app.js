'use strict';
const $=id=>document.getElementById(id), base=new URL('./',location.href);
const store=name=>'srv:'+base.pathname+':'+name;
const prefs=(name,fallback)=>{try{return JSON.parse(localStorage.getItem(store(name)))??fallback}catch{return fallback}};
const save=(name,value)=>localStorage.setItem(store(name),JSON.stringify(value));
const dialog=$('dialog'), content=$('content');
let sessions=[], catalog, active='', socket, term, retry, backoff=250, toastTimer, wakeLock, refreshSeq=0;
let awaitingSession=true;
let board=false,boardSignature='',folderRequest=0;
let launchCatalog,teamLaunch=false;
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
function status(s){return s.exited?'Завершён':s.waiting?'Ждёт ответа':Date.now()-s.updated<4000?'Работает':'Готово'}
function uptime(s){
  const minutes=Math.max(0,Math.floor(((s.exited?s.updated:Date.now())-s.started)/60000));
  const hours=Math.floor(minutes/60),days=Math.floor(hours/24);
  return days?days+' д '+hours%24+' ч':hours?hours+' ч '+minutes%60+' мин':minutes?minutes+' мин':'<1 мин';
}
function dotClass(label){return 'dot '+(label==='Работает'?'busy':label==='Готово'?'ready':'')}
function renderStatus(){
  const s=current(), label=s?status(s):'';
  $('signal').className=dotClass(label);$('session-name').textContent=s?title(s):'Сессии';
  $('sessions').title=s?title(s)+' · '+label:'Сессии';
  $('sessions').setAttribute('aria-description',label);
  if(dialog.open && sheetKind==='sessions')fillSessionSheet();
}
async function refresh(){
  const seq=++refreshSeq,previous=current();
  const rows=(await api(board?'sessions?preview=1':'sessions')).filter(session=>!session.exited);
  if(seq!==refreshSeq)return;
  const nextStatus=new Map(rows.map(s=>[s.id,status(s)]));
  if(prefs('vibrate',false) && rows.some(s=>recentStatus.get(s.id)==='Работает' && nextStatus.get(s.id)==='Готово'))navigator.vibrate?.(45);
  recentStatus=nextStatus;sessions=rows;
  if(!awaitingSession && (!active || !rows.some(s=>s.id===active)))select(rows.find(s=>s.id===prefs('last',''))?.id || rows[0]?.id || '');
  if(previous?.id===active && previous.revision!==current()?.revision)select(active,true);
  if(previous?.shell!==current()?.shell)composeState();
  $('composer').hidden=board || !active || !!current()?.read_only;
  if(board)renderBoard();
  renderStatus();drainQueue();
}
function setBoard(on){
  board=on;boardSignature='';
  $('grid-toggle').setAttribute('aria-pressed',String(on));
  $('session-grid').hidden=!on;
  $('composer').hidden=on || !active || !!current()?.read_only;
  $('empty').hidden=on || !!active;
  if(on){setPad(false);if(dialog.open)dialog.close();renderBoard();refresh().catch(e=>notice(e.message))}
  setView(view,false);
}
function renderBoard(){
  const signature=JSON.stringify(sessions.map(s=>[s.id,s.updated,s.preview,s.waiting,s.shared,uptime(s)]));
  if(signature===boardSignature)return;
  boardSignature=signature;
  const grid=$('session-grid');
  const keep=grid.scrollTop;
  const cards=sessions.map(s=>{
    const card=button('',()=>{setBoard(false);select(s.id)});
    card.className='session-card';card.dataset.id=s.id;
    const name=document.createElement('strong'),meta=document.createElement('small'),preview=document.createElement('pre');
    name.textContent=title(s);
    const state=status(s),mark=s.waiting?'⚠':state==='Работает'?'●':state==='Готово'?'✓':'■';
    meta.textContent=mark+' '+state+' · '+uptime(s)+(s.shared?' · 👥':' · 🔒');
    preview.textContent=(s.preview||[]).slice(-8).join('\n') || 'Вывод пока недоступен';
    card.append(name,meta,preview);return card;
  });
  if(!cards.length)cards.push(button('＋ Новая сессия',newSession));
  grid.replaceChildren(...cards);grid.scrollTop=keep;
}
$('grid-toggle').onclick=()=>setBoard(!board);
function net(text){
  if(text || !linkReady || ended())$('latency').hidden=true;
  const inHeader=!!active && !!text && !ended();
  $('network').hidden=!inHeader;$('network').textContent=text;
  $('connection').textContent=text;
  $('connection').hidden=!text || inHeader;
}
function disconnect(){
  linkReady=false;waitingNonce='';$('latency').hidden=true;
  clearTimeout(heartbeat);clearTimeout(retry);
  if(socket){socket.onclose=null;socket.onmessage=null;socket.close();socket=null}
}
function setView(value,remember=true){
  view=value;if(remember)save('view',value);
  $('terminal-view').hidden=board || !active || value==='reader';$('reader').hidden=board || !active || value!=='reader';
  $('mode-terminal').setAttribute('aria-pressed',String(value==='terminal'));
  $('mode-reader').setAttribute('aria-pressed',String(value==='reader'));
  if(value==='reader')scheduleReader();else scheduleSize();
}
$('mode-reader').onclick=()=>{setView('reader');dialog.close()};$('mode-terminal').onclick=()=>{setView('terminal');dialog.close()};

function select(id,force=false){
  if(id===active&&term&&!force)return;
  awaitingSession=false;
  cancelPadTap();clearPress();disconnect();term?.dispose();term=null;$('terminal').replaceChildren();
  touching=false;deferred=[];deferredSize=0;needSnapshot=false;liveEnded=false;
  active=id;historyLines=[];backoff=250;save('last',id);resetReader();
  $('empty').hidden=board || !!id;$('composer').hidden=board || !id || !!current()?.read_only;loadComposer();renderStatus();net('');
  if(!id){setView(view,false);return}
  $('terminal-view').hidden=false;
  const s=current();
  // xterm 6 uses its DOM renderer when no canvas/WebGL addon is loaded.
  term=new Terminal({cols:s?.cols||80,rows:s?.rows||24,fontFamily:'monospace',fontSize:font,
    minimumContrastRatio:4.5,scrollback:6500,theme:{background:'#1c1c28',foreground:'#f4f4f6',
      brightBlack:'#8e93a8',cursor:'#c3b1ff',selectionBackground:'#52426d'}});
  term.loadAddon(new WebLinksAddon.WebLinksAddon((_,uri)=>{
    try{const u=new URL(uri);if(['http:','https:'].includes(u.protocol))window.open(u.href,'_blank','noopener,noreferrer')}catch{}
  }));
  term.open($('terminal'));fitFont();setView(view,false);
  noAutocorrect(term.textarea);
  if(matchMedia('(pointer:coarse)').matches)term.textarea.inputMode='none';
  term.onData(text=>{if(!current()?.read_only && socket?.readyState===WebSocket.OPEN)socket.send(JSON.stringify({type:'raw',text}))});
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
  let probeAt;
  function probe(){
    probeAt=performance.now();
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
      if(!ended()){
        $('latency').lastElementChild.textContent=Math.max(1,Math.round(performance.now()-probeAt))+' мс';
        $('latency').hidden=false;
      }
      drainQueue();scheduleSize();return;
    }
    if(touching || nativeSelectionIn($('terminal'))){
      if(!needSnapshot){deferredSize+=f.data.length;
        if(deferredSize<=512*1024)deferred.push(f);else{deferred=[];needSnapshot=true}
      }
    }else{flushSelection();if(socket===ws)writeFrame(f)}
    if(f.exited){clearTimeout(heartbeat);linkReady=false;liveEnded=true;composeState();refresh().catch(()=>{})}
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
  $('view-options').hidden=kind!=='settings';sheetKind=kind;$('sheet-title').textContent=label;content.replaceChildren(...items);
  content.scrollTop=0;if(!dialog.open)dialog.showModal();
}
function fillSessionSheet(){
  const signature=JSON.stringify(sessions.map(s=>[s.id,s.id===active,title(s),status(s),uptime(s),s.shared,s.read_only]));
  if(signature===rowSignature)return;
  rowSignature=signature;
  const items=sessions.map(s=>{
    const row=button('',()=>{if(board)setBoard(false);select(s.id);dialog.close()});
    row.className='session-row';row.dataset.id=s.id;row.setAttribute('aria-current',String(s.id===active));
    const dot=document.createElement('i'),label=document.createElement('span'),name=document.createElement('strong');
    const detail=document.createElement('small'),tag=document.createElement('small');
    dot.className=dotClass(status(s));name.textContent=title(s);tag.textContent=status(s)+' · '+uptime(s);
    detail.textContent=s.dir+' · '+(s.shared?'👥 Доступна команде':'🔒 Только я');
    label.append(name,detail);row.append(dot,label,tag);return row;
  });
  const add=button('＋ Запустить агента',newSession);add.className='primary';items.push(add);
  const focused=content.contains(document.activeElement)?document.activeElement.dataset.id:null;
  content.replaceChildren(...items);
  if(focused)items.find(b=>b.dataset.id===focused)?.focus({preventScroll:true});
}
function showSessions(){rowSignature='';pane('Активные сессии',[],'sessions');fillSessionSheet()}
$('sessions').onclick=showSessions;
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
async function newSession(team=false){
  if(!catalog)return;
  teamLaunch=team===true;
  launchCatalog=teamLaunch?await api('catalog?execution=team'):catalog;
  const items=Object.keys(launchCatalog.hosts).map(h=>button(h==='local'?'Этот сервер':h,()=>pickDir(h)));
  if(catalog.canInvite && !teamLaunch)items.push(button('👥 Запустить для команды',()=>newSession(true)));
  pane(teamLaunch?'Запуск для команды':'1 · Сервер',items);
}
$('first').onclick=$('new-session').onclick=newSession;
async function pickDir(host,path='~'){
  const ticket=++folderRequest;
  const field=noAutocorrect(document.createElement('input'));field.placeholder='~/projects/my-app';field.setAttribute('aria-label','Путь к папке');
  const next=()=>{if(field.value.trim())pickDir(host,field.value.trim())};
  field.onkeydown=e=>{if(e.key==='Enter')next()};
  const saved=prefs('recent:'+launchKey(host),[]);
  const recent=[...new Set([...saved,...sessions.filter(s=>s.host===host && !s.read_only && !teamLaunch).slice().reverse().map(s=>s.dir)])].slice(0,8);
  const chips=document.createElement('section');chips.className='recent-projects';
  if(recent.length){
    const label=document.createElement('strong');label.textContent='Недавние проекты';
    chips.append(label,...recent.map(dir=>button(dir,()=>startWithDefault(host,dir))));
  }
  const folders=document.createElement('section');folders.className='folder-list';
  const currentPath=document.createElement('strong');currentPath.textContent=path;
  const actions=document.createElement('div');actions.className='folder-actions';
  const open=button('Открыть здесь',()=>startWithDefault(host,currentPath.textContent));open.className='primary';
  actions.append(open,button('Выбрать агента',()=>pickAgent(host,currentPath.textContent)));
  const manual=document.createElement('details'),summary=document.createElement('summary');summary.textContent='Перейти по пути';
  manual.append(summary,field,button('Перейти',next));
  const roots=document.createElement('div');roots.className='folder-actions';
  roots.append(...['/','~','/opt','/var/www'].map(dir=>button(dir,()=>pickDir(host,dir))));
  pane('2 · Папка проекта',[chips,roots,currentPath,actions,folders,...(launchCatalog.hosts[host]||[]).filter(dir=>!recent.includes(dir)).map(dir=>button(dir,()=>pickAgent(host,dir))),manual,button('← Серверы',()=>newSession(teamLaunch))],'folders');
  try{
    const result=await api('dirs?'+new URLSearchParams({host,path,...(teamLaunch?{execution:'team'}:{})}));
    if(ticket!==folderRequest || sheetKind!=='folders'||!dialog.open)return;
    currentPath.textContent=result.path;
    folders.replaceChildren(...(result.parent!==result.path?[button('↑ '+result.parent,()=>pickDir(host,result.parent))]:[]),
      ...result.dirs.map(dir=>button('▸ '+dir,()=>pickDir(host,result.path.replace(/\/$/,'')+'/'+dir))));
  }catch(e){
    if(ticket===folderRequest && sheetKind==='folders' && dialog.open){folders.textContent=e.message}
  }
}
let starting=false;
function launchKey(host){return (teamLaunch?'team:':'')+host}
async function startSession(host,dir,id){
  if(starting)return;starting=true;
  try{
    const {cols,rows}=geometry();
    const s=await api(teamLaunch?'sessions?execution=team':'sessions',{host,dir,agent:id,cols,rows});
    const key=launchKey(host);
    save('agent:'+key,id);
    save('recent:'+key,[dir,...prefs('recent:'+key,[]).filter(p=>p!==dir)].slice(0,8));
    ++refreshSeq;sessions.push(s);if(board)setBoard(false);select(s.id);dialog.close();await refresh();
  }finally{starting=false}
}
function startWithDefault(host,dir){
  const id=prefs('agent:'+launchKey(host),'');
  if(id && launchCatalog.agents.some(a=>a.id===id))return startSession(host,dir,id);
  if(launchCatalog.agents.length)return startSession(host,dir,launchCatalog.agents[0].id);
}
function pickAgent(host,dir){
  pane('3 · Агент',launchCatalog.agents.map(a=>button(a.name,()=>startSession(host,dir,a.id))).concat(button('← Папки',()=>pickDir(host,dir))));
}
async function copyText(text){await navigator.clipboard.writeText(text);notice('Скопировано')}
function outputSelection(){
  const pane=$(view==='reader'?'reader':'terminal');
  if(nativeSelectionIn(pane))return window.getSelection().toString();
  return view==='terminal'?term?.getSelection() || '':'';
}
function copyOutput(selection){
  clearModifiers();
  const text=selection || (term && bufferLines(term,true).join('\n'));
  if(!text){notice('На экране нет текста');return}
  copyText(text).catch(()=>notice('Браузер не разрешил запись в буфер обмена'));
}
function confirmAction(op){
  const s=current();if(!s)return;
  const label=op==='close'?'Закрыть':op==='shell'?'Выйти в шелл':'Перезапустить';
  pane(label+' '+title(s)+'?',[button(label,async()=>{
    const created=await api(target(op,s.id),{});dialog.close();await refresh();if(created && active!==created.id)select(created.id);
  }),button('Отмена',()=>dialog.close())]);
}
function settings(){
  const row=fontRow();
  const wake=button('',async()=>{save('wake',!prefs('wake',false));await updateWake();wakeLabel()});
  const wakeLabel=()=>wake.textContent='Не гасить экран · '+(prefs('wake',false)?'вкл':'выкл');wakeLabel();
  const buzz=button('',()=>{save('vibrate',!prefs('vibrate',false));buzzLabel()});
  const buzzLabel=()=>buzz.textContent='Вибрация при готовности · '+(prefs('vibrate',false)?'вкл':'выкл');buzzLabel();
  const items=[row,wake,buzz,button('Быстрые промпты…',editSnippets)];
  if(catalog?.canInvite)items.unshift(button('Пригласить в команду',async()=>{
    const link=await api('team-invite',{});
    const field=document.createElement('input');field.readOnly=true;field.value=link;field.setAttribute('aria-label','Ссылка для сотрудника');
    const key=new URL(link).searchParams.get('key');
    pane('Доступ команды',[field,button('Копировать ссылку',()=>copyText(link)),
      button('Копировать ключ',()=>copyText(key))]);
  }));
  const s=current();
  if(s?.can_share)items.unshift(button(s.shared?'👥 Доступна команде':'🔒 Только я',()=>{
    pane('Видимость сессии',[
      button('🔒 Только я',()=>changeVisibility(s.id,false)),
      button('👥 Доступна команде'+(s.share_read_only?' · просмотр':''),()=>changeVisibility(s.id,true))
    ]);
  }));
  if(s && !s.read_only){
    items.push(button('↻ Перерисовать экран',async()=>{await api(target('redraw'),{});dialog.close()}));
    if(!s.shell && !s.exited)items.push(button('↩ Выйти в шелл',()=>confirmAction('shell')));
    items.push(button('Перезапустить агента',()=>confirmAction('restart')),button('Закрыть сессию',()=>confirmAction('close')));
  }
  if(active)items.push(button('Копировать весь экран',()=>copyText(bufferLines(term,true).join('\n'))));
  pane('Действия',items,'settings');
}
async function changeVisibility(id,shared){await api(target('visibility',id),{shared});dialog.close();await refresh()}
$('menu').onclick=settings;
async function init(){
  $('queue').onclick=showQueue;queueLabel();installGeometry();installControls();installComposer();catalog=await api('catalog');$('new-session').disabled=false;await refresh();
  if(sessions.length)showSessions();else $('empty').hidden=false;
  setInterval(()=>{if(!document.hidden)refresh().catch(()=>{})},1400);
  updateWake();navigator.serviceWorker?.register('sw.js').catch(()=>{});
}
init().catch(e=>{notice(e.message);net('Нет связи');setTimeout(()=>location.reload(),4000)});
