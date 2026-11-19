'use strict';
const assert=require('node:assert/strict');
const fs=require('node:fs/promises');
module.exports=async function checkMobile(page,ctx,viewport,capture){
  const cdp=await ctx.newCDPSession(page);
  async function event(type,points){await cdp.send('Input.dispatchTouchEvent',{type,touchPoints:points})}
  async function swipe(locator,dx,dy){
    const b=await locator.boundingBox(),x=Math.round(b.x+b.width*.4),y=Math.round(b.y+b.height*.4);
    await event('touchStart',[{x,y}]);await event('touchMove',[{x:x+dx,y:y+dy}]);await event('touchEnd',[]);
  }
  async function simulateKeyboard(open){
    await page.evaluate(({open,viewport})=>{
      const v=window.visualViewport;
      if(open)Object.defineProperties(v,{height:{configurable:true,value:viewport.height-300},offsetTop:{configurable:true,value:12}});
      else{delete v.height;delete v.offsetTop}
      v.dispatchEvent(new Event('resize'));v.dispatchEvent(new Event('scroll'));
    },{open,viewport});
  }
  async function layout(open){
    const data=await page.evaluate(()=>{
      const rect=sel=>{const r=document.querySelector(sel).getBoundingClientRect();return [r.top,r.bottom,r.left,r.right]};
      return {boxes:['.top','#composer','#draft','#send','#keyboard'].map(rect),stage:rect('#stage'),
        top:visualViewport.offsetTop,h:visualViewport.height,w:visualViewport.width,font:getComputedStyle(document.querySelector('#draft')).fontSize,scroll:window.scrollY};
    });
    assert.equal(data.font,'16px');assert.equal(data.scroll,0);assert.equal(data.h,viewport.height-(open?300:0));
    assert.ok(data.stage[1]>data.stage[0],'terminal retains visible rows');
    for(const [t,b,l,r] of data.boxes)assert.ok(t>=data.top-.5 && b<=data.top+data.h+.5 && l>=-.5 && r<=data.w+.5,JSON.stringify(data));
  }
  const draft=page.locator('#draft'),pad=page.locator('#trackpad');
  const focused=()=>page.evaluate(()=>document.activeElement.id==='draft');
  await layout(false);await page.locator('#keyboard').tap();assert.ok(await focused());
  await simulateKeyboard(true);await layout(true);
  await page.locator('#keys').getByRole('button',{name:'Tab',exact:true}).tap();assert.ok(await focused());
  await page.locator('#pad-toggle').tap();await layout(true);assert.ok(await focused());
  await page.locator('#keyboard').tap();assert.equal(await focused(),false);
  await simulateKeyboard(false);await layout(false);await swipe(pad,32,0);
  await page.waitForFunction(()=>bufferLines(term).join('\n').includes('Выбор: No'));await pad.tap();
  await page.waitForFunction(()=>bufferLines(term).join('\n').includes('Подтверждено: No'));assert.equal(await focused(),false);
  const captured=()=>fs.readFile(capture,'utf8');
  const first=await captured();assert.ok(first.endsWith('\x1b[C\r'));
  await pad.tap();await pad.tap();await page.waitForTimeout(310);
  assert.equal((await captured()).slice(first.length),'\x1b');
  const box=await page.locator('#pad-keys').getByRole('button',{name:'Backspace'}).boundingBox();
  await event('touchStart',[{x:Math.round(box.x+box.width/2),y:Math.round(box.y+box.height/2)}]);
  await page.waitForTimeout(610);await event('touchEnd',[]);
  assert.ok((await captured()).endsWith('\x7f'.repeat(3)),'D-pad repeats held key');
  if(process.env.SRV_MOBILE_PNG)await page.screenshot({path:process.env.SRV_MOBILE_PNG.replace('.png','-'+viewport.width+'.png')});
  await page.locator('#pad-toggle').tap();await page.locator('#mode-reader').tap();
  await page.locator('#reader code .tok-key').waitFor();
  assert.equal(await page.locator('#reader code').textContent(),'const port = 3000;');
  assert.ok(!(await page.locator('#reader').textContent()).includes('╰─'));
  await ctx.grantPermissions(['clipboard-read','clipboard-write']);
  await page.locator('#reader').getByRole('button',{name:'Копировать'}).tap();
  assert.equal(await page.evaluate(()=>navigator.clipboard.readText()),'const port = 3000;');
  await page.locator('#mode-terminal').tap();
  await page.waitForFunction(()=>document.querySelector('.xterm-rows')?.innerText.includes('READY'));
  const word=await page.evaluate(()=>{
    const root=document.querySelector('.xterm-rows'),walker=document.createTreeWalker(root,NodeFilter.SHOW_TEXT);
    let n;while(n=walker.nextNode()){if(n.textContent.includes('READY'))break}
    if(!n)throw Error('missing DOM word');
    const range=document.createRange(),start=n.textContent.indexOf('READY');
    range.setStart(n,start);range.setEnd(n,start+5);
    const box=range.getBoundingClientRect();return {x:box.x+box.width/2,y:box.y+box.height/2};
  });
  await event('touchStart',[word]);await page.waitForTimeout(800);await event('touchEnd',[]);
  assert.equal(await page.evaluate(()=>getSelection().toString().trim()),'READY');
  await page.evaluate(()=>getSelection().removeAllRanges());
  // A tap immediately after dismissing a sheet by swipe must still activate.
  for(let attempt=0;attempt<3;attempt++){
    await page.locator('#sessions').tap();await page.locator('#dialog[open] .session-row').waitFor();
    await swipe(page.locator('.sheet-head'),0,60);await page.locator('#dialog').waitFor({state:'hidden'});
    await page.locator('#snip-toggle').tap();await page.locator('#snippets').getByText('/compact',{exact:true}).tap();
    assert.equal(await draft.inputValue(),'/compact');await draft.fill('');
  }
  await draft.fill('1\n2\n3\n4\n5\n6');assert.equal(await draft.evaluate(e=>e.getBoundingClientRect().height),125);
  await draft.fill('');await cdp.detach();
};
