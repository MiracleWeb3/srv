'use strict';
const defaultSnippets=['/compact','/clear','Проверь ошибки','git diff'];
const sending=new Set(), uploading=new Set();
function composeState(){
  const id=active, file=id && prefs('attachment:'+id,null);
  $('attachment').hidden=!file;
  if(file){$('thumb').src=file.thumb;$('filename').textContent=file.name}
  else $('thumb').removeAttribute('src');
  const hasText=!!($('draft').value || file);
  $('send').textContent=hasText?'➤':'⏎';
  $('send').setAttribute('aria-label',hasText?'Отправить':'Enter');
  $('send').disabled=!id || ended() || sending.has(id) || uploading.has(id);
  $('upload').disabled=!id || uploading.has(id) || ended();
  const draft=$('draft');
  draft.style.height='auto';draft.style.height=draft.scrollHeight+'px';
}
function loadComposer(){
  $('draft').value=active?prefs('draft:'+active,''):'';
  showSnippets(false);composeState();
}
function rememberDraft(){
  if(active) save('draft:'+active,$('draft').value);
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
  const field=document.createElement('textarea');field.rows=6;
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
  if(!draft && !file){sendKey('Enter');return}
  sending.add(id);composeState();
  try{
    const text=file?[draft,file.path].filter(Boolean).join(' '):draft;
    await api(target('input',id),{type:'prompt',text});
    if(prefs('draft:'+id,'')===draft){
      save('draft:'+id,'');if(active===id)$('draft').value='';
    }
    if(file && prefs('attachment:'+id,null)?.path===file.path)save('attachment:'+id,null);
  }finally{sending.delete(id);composeState()}
}
function installComposer(){
  const draft=$('draft');
  draft.oninput=rememberDraft;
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
  bar.addEventListener('pointerdown',e=>{
    const el=e.target.closest('button');if(!el)return;
    e.preventDefault();
    if(e.pointerType==='touch' && e.isPrimary && el.matches('.compose-line button,.rail>.tool,#remove-file,#snippets button')){
      tap={el,x:e.clientX,y:e.clientY,id:e.pointerId,session:active};
    }
  });
  bar.addEventListener('pointercancel',()=>{tap=null});
  bar.addEventListener('pointerup',e=>{
    if(!tap || tap.id!==e.pointerId)return;
    const press=tap;tap=null;
    if(press.session!==active || Math.hypot(e.clientX-press.x,e.clientY-press.y)>10)return;
    lastTap={el:press.el,at:performance.now()};
    press.el.click();
  });
  bar.addEventListener('click',e=>{
    if(e.detail && e.target.closest('button')===lastTap?.el && performance.now()-lastTap.at<650){
      e.preventDefault();e.stopImmediatePropagation();lastTap=null;
    }
  },true);
  $('pad-toggle').onclick=()=>{
    const opened=$('pad').hidden;
    $('pad').hidden=!opened;$('pad-toggle').setAttribute('aria-expanded',String(opened));cancelPadTap();
    showSnippets(false);composeState();
  };
  $('snip-toggle').onclick=()=>showSnippets($('snippets').hidden);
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
