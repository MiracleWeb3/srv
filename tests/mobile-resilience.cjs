'use strict';
const assert=require('node:assert/strict');
const fs=require('node:fs/promises');
const pause=ms=>new Promise(resolve=>setTimeout(resolve,ms));
module.exports=async function check(page,ctx,capture,heartbeat){
  const width=page.locator('#width-mode');
  await page.locator('#menu').tap();
  for(const cols of [80,100]){
    await width.selectOption(String(cols));
    await page.waitForFunction(n=>term.cols===n,cols);
    const fit=await page.evaluate(()=>{
      const container=$('terminal-view').getBoundingClientRect(),screen=$('terminal').querySelector('.xterm-screen').getBoundingClientRect();
      return {px:term.options.fontSize,end:screen.right,limit:container.right};
    });
    assert.ok(fit.px>=5 && fit.px<=20 && fit.end<=fit.limit+1,JSON.stringify(fit));
  }
  const slider=page.getByRole('slider',{name:'Размер шрифта терминала'});
  await slider.fill('5');await page.waitForFunction(()=>term.options.fontSize===5);
  await page.getByRole('button',{name:'A+',exact:true}).click();assert.equal(await slider.inputValue(),'5.5');
  await slider.fill('20');await page.waitForFunction(()=>term.options.fontSize===20);
  await slider.fill('13');await page.getByRole('button',{name:'↻ Перерисовать экран'}).click();
  await page.locator('#dialog').waitFor({state:'hidden'});
  assert.ok((await fs.readFile(capture,'utf8')).includes('\x0c'));
  const ime=await page.evaluate(()=>[term.textarea.getAttribute('autocapitalize'),term.textarea.getAttribute('autocorrect'),term.textarea.spellcheck,getComputedStyle($('draft')).fontSize]);
  assert.deepEqual(ime,['off','off',false,'16px']);
  await page.locator('#menu').tap();await page.locator('#mode-reader').tap();
  const wrap=await page.evaluate(()=>{
    const el=readerBlock({kind:'code',text:'x'.repeat(500)+'END',language:'text'});
    $('reader').append(el);const pre=el.querySelector('pre');
    const result=[pre.scrollWidth<=pre.clientWidth+1,pre.textContent.endsWith('END'),getComputedStyle(pre).whiteSpace];el.remove();return result;
  });assert.deepEqual(wrap,[true,true,'pre-wrap']);await page.locator('#menu').tap();await page.locator('#mode-terminal').tap();
  const draft=page.locator('#draft');
  const message='offline-resume-'+Date.now();
  await ctx.setOffline(true);
  await page.waitForFunction(()=>!linkReady);
  assert.ok(await page.locator('#latency').isHidden());
  await draft.fill(message);await page.locator('#send').tap();await page.locator('#queue').waitFor();
  assert.equal(await draft.inputValue(),'');assert.ok(!(await fs.readFile(capture,'utf8')).includes(message));
  // Drop the first acknowledgement after the server has already written to the PTY.
  let lost=false;
  await page.route('**/input',async route=>{
    if(route.request().postData()?.includes(message) && !lost){
      lost=true;const r=await route.fetch();assert.equal(r.status(),204);return route.abort();
    }
    await route.continue();
  });
  await ctx.setOffline(false);
  await page.waitForFunction(()=>!queued().length,null,{timeout:20000});
  await page.locator('#latency').waitFor();
  assert.match(await page.locator('#latency').innerText(),/^\d+ мс$/);
  assert.ok(lost);await pause(150);
  assert.equal((await fs.readFile(capture,'utf8')).split(message).length,2,'one PTY delivery after lost ACK');
  await page.unroute('**/input');await draft.blur();
  if(heartbeat){
    await page.evaluate(()=>{
      window.halfOpenSocket=socket;const receive=socket.onmessage;
      socket.onmessage=e=>{if(JSON.parse(e.data).type!=='pong')receive(e)};
    });
    await page.waitForFunction(()=>socket!==window.halfOpenSocket && linkReady,null,{timeout:25000});
  }
};
