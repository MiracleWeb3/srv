'use strict';
const defaultSnippets=['/compact','/clear','Проверь ошибки','git diff'];
const sending=new Set(), uploading=new Set();
let live=false,modelMenu=false;
const slashCommands={
  claude:['/model','/compact','/clear','/resume','/status','/login','/help','/exit'],
  codex:['/model','/compact','/clear','/resume','/status','/help','/exit'],
  jcode:['/model','/compact','/clear','/resume','/status','/login','/help','/exit'],
  opencode:['/models','/compact','/new','/sessions','/connect','/help','/exit']
};
function noAutocorrect(el){
  el.setAttribute('autocorrect','off');el.setAttribute('autocapitalize','off');
  el.setAttribute('autocomplete','off');el.spellcheck=false;
  return el;
}
function agentID(){
  const s=current();
  if(!s || s.shell)return '';
  return (catalog?.agents.find(a=>a.id===s.agent || a.name===s.agent)?.id||s.agent).toLowerCase();
}
function rawInput(text){
  if(current()?.read_only || ended() || !linkReady || socket?.readyState!==WebSocket.OPEN||socket.bufferedAmount>262144){
    notice('Нет связи с терминалом');return false;
  }
  socket.send(JSON.stringify({type:'raw',text}));return true;
}
function sendSlash(text){
  if(!rawInput(text+'\r'))return;
  modelMenu=false;$('draft').value='';rememberDraft();
}
function showSlashMenu(){
  const el=$('slash-menu'),draft=$('draft'),id=agentID(),token=draft.value;
  if(live || !id || !token.startsWith('/') || token.includes('\n') || !slashCommands[id] || current()?.read_only){
    el.hidden=true;return;
  }
  let choices=[];
  if(modelMenu || /^\/model\s/.test(token)){
    const command=id==='opencode'?'/models':'/model';
    choices=[button(command+' · список',()=>sendSlash(command))];
    if(id==='claude')for(const model of ['sonnet','opus','haiku']) choices.push(button(model,()=>sendSlash(command+' '+model)));
  }else{
    choices=slashCommands[id].filter(c=>c.startsWith(token)).map(c=>button(c,()=>{
      if(c==='/model' && id==='claude'){modelMenu=true;draft.value='/model ';rememberDraft()}
      else sendSlash(c);
    }));
  }
  el.hidden=!choices.length;el.replaceChildren(...choices);
}
function setLive(on){
  const d=$('draft');
  if(on && active)save('draft:'+active,d.value);
  live=on;modelMenu=false;d.value=on?'':prefs('draft:'+active,'');
  d.placeholder=on?'Ввод в терминал…':'Сообщение агенту…';
  $('live-toggle').setAttribute('aria-pressed',String(on));
  composeState();
}
function composeState(){
  const id=active, file=id && prefs('attachment:'+id,null);
  $('attachment').hidden=!file || live;
  if(file){$('thumb').src=file.thumb;$('filename').textContent=file.name}
  else $('thumb').removeAttribute('src');
  const hasText=!!($('draft').value || file);
  $('send').setAttribute('aria-label',hasText?'Отправить':'Enter');
  $('send').disabled=!id || ended() || sending.has(id) || uploading.has(id);
  $('upload').disabled=!id || uploading.has(id) || ended() || live;
  $('slash-toggle').hidden=!live&&!slashCommands[agentID()];
  showSlashMenu();
  const draft=$('draft');
  draft.style.height='auto';draft.style.height=draft.scrollHeight+'px';
}
function loadComposer(){
  setLive(false);
  setPad(false);
}
function rememberDraft(){
  if(active && !live) save('draft:'+active,$('draft').value);
  composeState();
}
function showSnippets(open){
  $('snip-toggle').setAttribute('aria-expanded',String(open));
  $('snippets').hidden=!open;
  if(!open)return;
  const choices=prefs('snippets',defaultSnippets).map(text=>button(text,()=>{
    const d=$('draft');
    d.setRangeText(text,d.selectionStart,d.selectionEnd,'end');
    rememberDraft();showSnippets(false);
  }));
  $('snippets').replaceChildren(...choices,button('Изменить промпты…',editSnippets));
}
function editSnippets(){
  showSnippets(false);
  const field=noAutocorrect(document.createElement('textarea'));field.rows=6;
  field.value=prefs('snippets',defaultSnippets).join('\n');
  field.setAttribute('aria-label','По одному промпту на строку');
  pane('Быстрые промпты',[field,button('Сохранить',()=>{
    save('snippets',field.value.split('\n').map(s=>s.trim()).filter(Boolean));dialog.close();
  })]);
}
async function readPicture(file){
  const img=new Image(), reader=new FileReader();
  const loaded=new Promise((ok,fail)=>{
    reader.onload=()=>{img.src=reader.result};reader.onerror=fail;
    img.onload=ok;img.onerror=()=>fail(Error('Формат изображения не поддерживается'));
  });
  reader.readAsDataURL(file);await loaded;
  function canvasAt(limit){
    const ratio=Math.min(1,limit/Math.max(img.naturalWidth,img.naturalHeight));
    const canvas=document.createElement('canvas');
    canvas.width=Math.max(1,Math.round(img.naturalWidth*ratio));
    canvas.height=Math.max(1,Math.round(img.naturalHeight*ratio));
    canvas.getContext('2d').drawImage(img,0,0,canvas.width,canvas.height);return canvas;
  }
  let png=file;
  if(file.type!=='image/png' || file.size>12*1024*1024 || img.naturalWidth*img.naturalHeight>16000000){
    png=await new Promise(resolve=>canvasAt(2600).toBlob(resolve,'image/png'));
  }
  if(!png)throw Error('Не удалось подготовить изображение');
  return {png,thumb:canvasAt(96).toDataURL('image/jpeg',.75)};
}
async function attachFile(file,id){
  if(!file || !id || uploading.has(id))return;
  uploading.add(id);composeState();
  try{
    const {png,thumb}=await readPicture(file);
    const {path}=await api(target('png',id),png,true);
    save('attachment:'+id,{path,name:file.name,thumb});
  }finally{uploading.delete(id);composeState()}
}
async function submit(){
  const id=active,draft=$('draft').value,file=prefs('attachment:'+id,null);
  if(!id || sending.has(id) || uploading.has(id))return;
  if(live){rawInput('\r');return}
  if(!file && slashCommands[agentID()] && /^\/[\w-]+(?: [^\r\n\x1b]*)?$/.test(draft)){sendSlash(draft);return}
  if(!draft && !file){sendKey('Enter');return}
  sending.add(id);composeState();
  try{
    const text=file?[draft,file.path].filter(Boolean).join(' '):draft;
    enqueue(id,text);
    save('draft:'+id,'');if(active===id)$('draft').value='';
    if(file)save('attachment:'+id,null);
    await drainQueue();
  }finally{sending.delete(id);composeState()}
}
function setPad(open){
  cancelPadTap();clearModifiers();showSnippets(false);
  if(open && document.activeElement===$('draft'))$('draft').blur();
  $('pad').hidden=!open;
  $('nav').hidden=!open;$('keys').hidden=!open;
  $('compose-card').hidden=open;$('keyboard').hidden=open;
  $('pad-toggle').setAttribute('aria-expanded',String(open));
  if(!open)composeState();
}
function installComposer(){
  const draft=$('draft');
  draft.oninput=e=>{
    if(!live){modelMenu= /^\/model\s/.test(draft.value);rememberDraft();return}
    if(e.isComposing)return;
    if(draft.value)rawInput(draft.value);
    draft.value='';composeState();
  };
  const special={ArrowLeft:'←',ArrowRight:'→',ArrowUp:'↑',ArrowDown:'↓',Escape:'Esc',Enter:'Enter',Tab:'Tab',Backspace:'Backspace'};
  draft.addEventListener('keydown',e=>{
    if((!modifiers.size && !live) || e.isComposing || e.keyCode===229)return;
    if(live && !modifiers.size){
      if(special[e.key] && !e.ctrlKey && !e.altKey && !e.metaKey){
        e.preventDefault();sendKey(special[e.key]);
      }
      return;
    }
    const key=special[e.key] || (e.key.length===1?e.key:'');
    if(key){e.preventDefault();sendKey(key)}
  });
  draft.addEventListener('beforeinput',e=>{
    if(!e.cancelable || e.isComposing)return;
    if(live && !modifiers.size){
      const type=e.inputType;
      const data=type==='deleteContentBackward'?'\x7f':type==='insertLineBreak'||type==='insertParagraph'?'\r':type==='insertText'||type==='insertReplacementText'?e.data:'';
      if(data){e.preventDefault();rawInput(data)}
      return;
    }
    if(!modifiers.size)return;
    const key=e.inputType==='insertText' && e.data?.length===1?e.data:
      e.inputType==='deleteContentBackward'?'Backspace':e.inputType==='insertLineBreak'?'Enter':'';
    if(key){
      e.preventDefault();
      if(key.toLowerCase()==='c' && modifiers.has('Ctrl') && !modifiers.has('Alt'))cShortcut(modifiers.has('Shift'));
      else sendKey(key);
    }
  });
  draft.addEventListener('compositionstart',clearModifiers);
  function keyboardState(){
    const open=document.activeElement===draft;
    $('keyboard').setAttribute('aria-pressed',String(open));
    $('keyboard').setAttribute('aria-label',open?'Скрыть клавиатуру':'Показать клавиатуру');
  }
  draft.onfocus=draft.onblur=()=>queueMicrotask(keyboardState);
  // Android's system Back can dismiss the IME while leaving the textarea focused.
  let keyboardRaised=false;
  window.visualViewport?.addEventListener('resize',()=>{
    const raised=window.innerHeight-window.visualViewport.height>140 && window.visualViewport.scale===1;
    if(keyboardRaised && !raised && document.activeElement===draft)draft.blur();
    keyboardRaised=raised && document.activeElement===draft;
  });
  $('keyboard').onclick=()=>{if(document.activeElement===draft)draft.blur();else draft.focus({preventScroll:true})};
  // A touch immediately after a swipe can have pointerup but no compatibility
  // click. Activate toolbar controls on release and consume the duplicate click.
  const bar=$('composer');
  let tap=null,lastTap=null;
  document.addEventListener('pointerdown',()=>{lastTap=null},true);
  bar.addEventListener('pointerdown',e=>{
    const el=e.target.closest('button');if(!el)return;
    e.preventDefault();
    if(e.pointerType==='touch' && e.isPrimary && el.matches('.compose-line button,.rail>.tool,#mods button,#pad-close,#remove-file,#snippets button,#slash-menu button')){
      tap={el,x:e.clientX,y:e.clientY,id:e.pointerId,session:active};
    }
  });
  bar.addEventListener('pointercancel',()=>{tap=null});
  bar.addEventListener('pointerup',e=>{
    if(!tap || tap.id!==e.pointerId)return;
    const press=tap;tap=null;
    if(press.session!==active || Math.hypot(e.clientX-press.x,e.clientY-press.y)>10)return;
    lastTap={at:performance.now()};
    press.el.click();
  });
  // Opening or closing the pad replaces the button under this fingertip.
  // The synthesized click may target the newly exposed Send button.
  document.addEventListener('click',e=>{
    if(e.detail && lastTap && performance.now()-lastTap.at<650){
      e.preventDefault();e.stopImmediatePropagation();lastTap=null;
    }
  },true);
  $('pad-toggle').onclick=()=>setPad(true);
  $('pad-close').onclick=()=>{setPad(false);draft.focus({preventScroll:true})};
  $('snip-toggle').onclick=()=>showSnippets($('snippets').hidden);
  $('live-toggle').onclick=()=>setLive(!live);
  $('slash-toggle').onclick=()=>{
    if(live){rawInput('/');return}
    modelMenu=false;draft.value='/';rememberDraft();
  };
  document.addEventListener('pointerdown',e=>{
    if(!e.target.closest('#snippets,#snip-toggle'))showSnippets(false);
  });
  $('upload').onclick=()=>$('file').click();
  $('file').onchange=e=>{
    const file=e.target.files[0];e.target.value='';
    attachFile(file,active).catch(e=>notice(e.message));
  };
  $('remove-file').onclick=()=>{if(active)save('attachment:'+active,null);composeState()};
  $('send').onclick=()=>submit().catch(e=>notice(e.message));
}
