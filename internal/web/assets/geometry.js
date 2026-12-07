'use strict';
const clamp=(v,lo,hi)=>Math.max(lo,Math.min(hi,v));
let widthMode=0,font=13;
let sizeTimer,resizeFlight=false,sizeDirty=false;
let lastStageW=0,lastStageH=0,sizeForcePending=false;
const measure=document.createElement('canvas').getContext('2d');
function cellWidth(size){measure.font=size+'px monospace';return measure.measureText('W').width}
function geometry(){
  const inner=Math.max(1,$('stage').clientWidth-16);
  const cols=widthMode || clamp(Math.floor(inner/cellWidth(font)),20,240);
  const pixels=widthMode?clamp(Math.floor(inner/cols/cellWidth(1)*100)/100,5,20):font;
  // xterm's DOM renderer rounds row height to physical pixels.
  const height=$('stage').clientHeight-20;
  return {cols,rows:clamp(Math.floor(height/Math.max(1,Math.ceil(pixels*1.2))),6,240),pixels,inner};
}
function fitFont(){
  if(!term || $('terminal-view').hidden)return;
  $('terminal-view').classList.toggle('fixed-cols',!!widthMode);
  const g=geometry();if(term.options.fontSize!==g.pixels)term.options.fontSize=g.pixels;
  const screen=$('terminal').querySelector('.xterm-screen');
  const width=screen?.offsetWidth;
  $('terminal').style.transform=width && widthMode?'scaleX('+Math.min(1,g.inner/width)+')':'';
}
function scheduleSize(force=false){
  fitFont();
  const stage=$('stage');
  const w=stage?.clientWidth || 0, h=stage?.clientHeight || 0;
  const stageChanged=Math.abs(w-lastStageW)>4 || Math.abs(h-lastStageH)>4;
  if(!force && !stageChanged)return;
  if(stageChanged){lastStageW=w;lastStageH=h}
  if(force)sizeForcePending=true;
  clearTimeout(sizeTimer);
  const delay=force ? 120 : (matchMedia('(pointer:coarse)').matches ? 320 : 150);
  sizeTimer=setTimeout(()=>sendSize(sizeForcePending),delay);
}
async function sendSize(force=false){
  sizeForcePending=false;
  if(!linkReady || !active || ended() || current()?.read_only || document.hidden || $('terminal-view').hidden)return;
  if(resizeFlight){sizeDirty=true;if(force)sizeForcePending=true;return}
  const {cols,rows}=geometry();
  if(cols===term.cols && rows===term.rows)return;
  resizeFlight=true;const id=active;
  try{await api(target('resize',id),{cols,rows},false,{},AbortSignal.timeout(5000))}
  catch(e){if(id===active && linkReady && e.status)notice(e.message)}
  finally{resizeFlight=false;if(sizeDirty){const f=sizeForcePending;sizeDirty=false;scheduleSize(f)}}
}
function selectWidth(value){
  widthMode=[80,100].includes(value)?value:0;
  save('widthMode',widthMode);$('width-mode').value=String(widthMode);scheduleSize(true);
}
function manualFont(value){
  font=clamp(Math.round(value*2)/2,5,20);save('font',font);selectWidth(0);
}
function fontRow(){
  const row=document.createElement('div'),size=document.createElement('output'),label=document.createElement('span');
  const slider=document.createElement('input');slider.type='range';slider.min=5;slider.max=20;slider.step=.5;
  slider.setAttribute('aria-label','Terminal font size');
  row.className='setting-row';label.textContent='Font size';
  function update(){const px=widthMode?geometry().pixels:font;size.textContent=px+' px';slider.value=px}
  $('width-mode').onchange=e=>{selectWidth(Number(e.target.value));update()};
  const set=value=>{manualFont(value);update()};
  slider.oninput=()=>set(Number(slider.value));update();
  row.append(label,button('A−',()=>set(Number(slider.value)-.5)),size,button('A+',()=>set(Number(slider.value)+.5)),slider);
  return row;
}
function installGeometry(){
  widthMode=[80,100].includes(prefs('widthMode',0))?prefs('widthMode',0):0;
  font=clamp(Number(prefs('font',13))||13,5,20);
  $('width-mode').value=String(widthMode);
  new ResizeObserver(()=>scheduleSize(false)).observe($('stage'));
  const el=$('terminal-view');let pinch=null;
  const distance=ts=>Math.hypot(ts[1].clientX-ts[0].clientX,ts[1].clientY-ts[0].clientY);
  el.addEventListener('touchstart',e=>{
    if(e.touches.length===2){e.preventDefault();clearPress();pinch={distance:distance(e.touches),font:geometry().pixels}}
  },{passive:false});
  el.addEventListener('touchmove',e=>{
    if(!pinch || e.touches.length!==2)return;
    e.preventDefault();manualFont(pinch.font*distance(e.touches)/Math.max(1,pinch.distance));
  },{passive:false});
  for(const type of ['touchend','touchcancel'])el.addEventListener(type,e=>{if(e.touches.length<2)pinch=null});
}
