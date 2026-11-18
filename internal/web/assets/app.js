'use strict';
const $ = id => document.getElementById(id);
const base = new URL('./', location.href);
const store = name => 'srv:' + base.pathname + ':' + name;
const prefs = (name, fallback) => { try {return JSON.parse(localStorage.getItem(store(name))) ?? fallback} catch {return fallback} };
const save = (name, value) => localStorage.setItem(store(name), JSON.stringify(value));
const defaults = ['Проверь ошибки и почини', 'Сделай git diff', '/compact', '/clear'];
let sessions = [], catalog, active = '', socket, term, retry, backoff = 250, toastTimer, wakeLock, pending = false;
let font = prefs('font', 13), snippets = prefs('snippets', defaults), wake = prefs('wake', false), vibrate = prefs('vibrate', false);
const statuses = new Map();
function notice(message) {
  $('notice').textContent = message; clearTimeout(toastTimer);
  toastTimer = setTimeout(() => $('notice').textContent = '', 4200);
}
function button(text, action) {
  const el = document.createElement('button'); el.textContent = text;
  el.onclick = async () => {try {await action()} catch (e) {notice(e.message)}};
  return el;
}
async function api(route, body, png = false) {
  const options = body === undefined ? {} : {method:'POST',headers:{'Content-Type':png?'image/png':'application/json'},body:png?body:JSON.stringify(body)};
  const r = await fetch(new URL('api/'+route,base), options);
  if (r.status === 401) {location.reload(); throw Error('Войдите снова')}
  if (!r.ok) throw Error((await r.text()).trim() || 'Сессия недоступна');
  if (r.status !== 204) return r.json();
}
const target = (op,id=active) => 'sessions/'+id+'/'+op;
function title(s){const dir = s.dir.split('/').filter(Boolean).pop() || s.dir;return dir+' · '+(catalog?.agents.find(a=>a.id===s.agent)?.name || s.agent)}
function setViewport() {
 const v = window.visualViewport;
 document.body.style.setProperty('--vh',(v?.height || innerHeight)+'px');
 document.body.style.setProperty('--top',(v?.offsetTop || 0)+'px');
}
window.visualViewport?.addEventListener('resize',setViewport);
window.visualViewport?.addEventListener('scroll',setViewport);
window.addEventListener('resize',setViewport);setViewport();
function draftKey(id){return 'draft:'+id}
function fitDraft(){const d=$('draft');d.style.height='auto';d.style.height=Math.min(132,d.scrollHeight+2)+'px'}
function setDraft(text){$('draft').value=text;save(draftKey(active),text);fitDraft()}
$('draft').oninput=()=>{if(active)save(draftKey(active),$('draft').value);fitDraft()};
function status(s){return s.exited?'Завершён':Date.now()-s.updated<4000?'Работает':'Готово'}
function renderTabs(){
 const nav=$('tabs'), scroll=nav.scrollLeft;
 nav.replaceChildren(...sessions.map(s=>{
   const el=button(title(s),()=>select(s.id));
   el.setAttribute('aria-current',String(s.id===active));el.dataset.id=s.id;
   const label=document.createElement('small'), tag=status(s);label.className=tag==='Работает'?'busy':'';
   label.textContent=(tag==='Работает'?'● ':tag==='Готово'?'✓ ':'')+tag;el.append(label);
   if(tag==='Готово' && statuses.get(s.id)==='Работает' && vibrate) navigator.vibrate?.(45);
   statuses.set(s.id,tag);return el
 }));nav.scrollLeft=scroll;
}
async function refresh(){
 const rows=await api('sessions');sessions=rows;
 if(!rows.some(s=>s.id===active)) select(rows.find(s=>s.id===prefs('last',''))?.id || rows[0]?.id || '');
 renderTabs();
}
function disconnect(){clearTimeout(retry);if(socket){socket.onclose=null;socket.onmessage=null;socket.close();socket=null}}
function select(id){
 if(id===active && term)return;
 disconnect();term?.dispose();term=null;$('terminal').replaceChildren();
 active=id;save('last',id);backoff=250;$('empty').hidden=!!id;$('composer').hidden=!id;
 $('draft').value=id?prefs(draftKey(id),''):'';fitDraft();renderTabs();
 if(!id){$('connection').textContent='Онлайн';return}
 const s=sessions.find(v=>v.id===id);
 term=new Terminal({cols:s?.cols||80,rows:s?.rows||24,fontFamily:'ui-monospace, monospace',fontSize:font,scrollback:6500,allowProposedApi:false,theme:{background:'#1e1e2e',foreground:'#cdd6f4',cursor:'#cba6f7',selectionBackground:'#45475a'}});
 term.loadAddon(new WebLinksAddon.WebLinksAddon((_,uri)=>{try{const u=new URL(uri);if(['http:','https:'].includes(u.protocol))window.open(u.href,'_blank','noopener,noreferrer')}catch{}}));
 term.open($('terminal'));term.onData(text=>{if(socket?.readyState===WebSocket.OPEN)socket.send(JSON.stringify({type:'raw',text}))});
 connect(id);
}
function connect(id){
 if(!id||id!==active)return;
 disconnect();$('connection').textContent='Подключение';
 const url=new URL('api/'+target('stream',id),base);url.protocol='wss:';
 const ws=new WebSocket(url);socket=ws;let ended=false;
 ws.onopen=()=>{if(socket!==ws)return;backoff=250;$('connection').textContent='Онлайн'};
 ws.onmessage=e=>{
  if(socket!==ws||id!==active)return;
  const f=JSON.parse(e.data);if(term.cols!==f.cols||term.rows!==f.rows)term.resize(f.cols,f.rows);
  term.write(f.data);ended=f.exited;if(ended)$('connection').textContent='Завершён';
 };
 ws.onclose=()=>{if(socket!==ws||id!==active||ended)return;
   $('connection').textContent='Восстановление связи';clearTimeout(retry);
   retry=setTimeout(()=>connect(id),backoff);backoff=Math.min(5000,backoff*2);
 };ws.onerror=()=>ws.close();
}
function resume(){
 if(document.hidden)return;
 if(active && !sessions.find(s=>s.id===active)?.exited)connect(active);
 refresh().catch(()=>{});updateWake();
}
document.addEventListener('visibilitychange',resume);window.addEventListener('online',resume);
async function updateWake(){
 if(wakeLock){await wakeLock.release().catch(()=>{});wakeLock=null}
 if(wake&&!document.hidden){try{wakeLock=await navigator.wakeLock.request('screen')}catch{wake=false;save('wake',false);notice('Удержание экрана недоступно')}}
 $('wake').setAttribute('aria-pressed',String(!!wakeLock));
}
$('wake').onclick=()=>{wake=!wake;save('wake',wake);updateWake()};
const dialog=$('dialog'),content=$('content');
function pane(title,items){$('title').textContent=title;content.replaceChildren(...items);if(!dialog.open)dialog.showModal()}
$('dismiss').onclick=()=>dialog.close();
function newSession(){
 pane('1 · Сервер',Object.keys(catalog.hosts).map(host=>button(host==='local'?'Этот сервер':host,()=>pickDir(host))));
}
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
  try{const s=await api('sessions',{host,dir,agent:a.id,cols:Math.max(32,Math.min(180,Math.floor(($('stage').clientWidth-12)/(font*.61)))),rows:Math.max(12,Math.min(60,Math.floor(($('stage').clientHeight-140)/(font*1.2))))});
   sessions.push(s);select(s.id);dialog.close();await refresh();
  }finally{starting=false}
 })).concat(button('← Папки',()=>pickDir(host))));
}
$('new').onclick=$('first').onclick=()=>{if(catalog)newSession()};
async function copy(){
 if(!term)return;
 const buffer=term.buffer.active,lines=[];
 for(let i=Math.max(0,buffer.length-120);i<buffer.length;i++) lines.push(buffer.getLine(i)?.translateToString(true)||'');
 await navigator.clipboard.writeText(term.getSelection()||lines.join('\n').trimEnd());notice('Скопировано')
}
function snippetsBar(){$('snippets').replaceChildren(...snippets.map(s=>button(s,()=>{setDraft($('draft').value+s);$('draft').focus()})))}
function settings(){
 const field=document.createElement('textarea');field.rows=6;field.value=snippets.join('\n');field.setAttribute('aria-label','Сниппеты, по одному на строку');
 const buzz=button(vibrate?'Вибрация включена':'Вибрация выключена',()=>{vibrate=!vibrate;save('vibrate',vibrate);buzz.textContent=vibrate?'Вибрация включена':'Вибрация выключена'});
 pane('Сниппеты и отклик',[field,buzz,button('Сохранить',()=>{snippets=field.value.split('\n').map(s=>s.trim()).filter(Boolean);save('snippets',snippets);snippetsBar();dialog.close()})]);
}
function confirmAction(op){
 const id=active,s=sessions.find(v=>v.id===id);if(!s)return;
 const label=op==='close'?'Закрыть':'Перезапустить';
 pane(label+' '+title(s)+'?',[button(label,async()=>{const created=await api(target(op,id),{});dialog.close();await refresh();if(created)select(created.id)}),button('Отмена',()=>dialog.close())]);
}
function changeFont(n){font=Math.max(9,Math.min(24,font+n));save('font',font);if(term)term.options.fontSize=font}
$('menu').onclick=()=>{const items=[button('Сниппеты и отклик',settings),button('A−  Уменьшить шрифт',()=>changeFont(-1)),button('A+  Увеличить шрифт',()=>changeFont(1))];
 if(active)items.unshift(button('Копировать последний вывод',copy),button('Перезапустить агента',()=>confirmAction('restart')),button('Закрыть сессию',()=>confirmAction('close')));
 pane('Действия',items)};
$('keys').replaceChildren(...['Enter','Esc','Ctrl+C','Tab','↑','↓'].map(text=>button(text,()=>api(target('input'),{type:'key',text}))),button('Копировать',copy));
snippetsBar();
$('send').onclick=async()=>{
 const id=active,text=$('draft').value;if(!text||!id||pending)return;pending=true;$('send').disabled=true;
 try{await api(target('input',id),{type:'prompt',text});
 if(prefs(draftKey(id),'')===text){save(draftKey(id),'');if(active===id)setDraft('')}}
 catch(e){notice(e.message)}finally{pending=false;$('send').disabled=false}
};
$('upload').onclick=()=>$('file').click();
$('file').onchange=async e=>{
 const file=e.target.files[0],id=active;e.target.value='';if(!file||!id)return;
 try{
  let png=file;
  if(file.type!=='image/png'){
   const bm=await createImageBitmap(file);
   const ratio=Math.min(1,3200/Math.max(bm.width,bm.height));
   const canvas=document.createElement('canvas');canvas.width=Math.max(1,Math.round(bm.width*ratio));canvas.height=Math.max(1,Math.round(bm.height*ratio));canvas.getContext('2d').drawImage(bm,0,0,canvas.width,canvas.height);bm.close();png=await new Promise(resolve=>canvas.toBlob(resolve,'image/png'));
  }
  if(!png)throw Error('Не удалось преобразовать изображение');
  const {path}=await api(target('png',id),png,true);
  const value=(prefs(draftKey(id),'')+' '+path).trimStart();save(draftKey(id),value);if(id===active)setDraft(value)
 }catch(e){notice(e.message)}
};
async function init(){
 catalog=await api('catalog');await refresh();$('composer').hidden=!active;setInterval(()=>{if(!document.hidden)refresh().catch(()=>{})},2000);
 updateWake();navigator.serviceWorker?.register('sw.js').catch(()=>{});
}
init().catch(e=>{notice(e.message);$('connection').textContent='Нет связи';setTimeout(()=>location.reload(),4000)});
