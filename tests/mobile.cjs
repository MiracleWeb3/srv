// Optional mobile integration test. Uses a private Caddy instance and an isolated HOME.
const {chromium} = require(process.env.PLAYWRIGHT_CORE || 'playwright-core');
const {spawn, execFileSync} = require('node:child_process');
const fs = require('node:fs/promises'), os=require('node:os'), path=require('node:path'), net=require('node:net');
const assert=require('node:assert/strict');
const delay=ms=>new Promise(r=>setTimeout(r,ms));
async function port(){const s=net.createServer();await new Promise(r=>s.listen(0,'127.0.0.1',r));const p=s.address().port;await new Promise(r=>s.close(r));return p}
async function main(){
 const qa=await fs.mkdtemp(path.join(os.tmpdir(),'srv-mobile-'));
 const env={...process.env,HOME:qa,XDG_CONFIG_HOME:path.join(qa,'config'),XDG_DATA_HOME:path.join(qa,'data'),SHELL:'/bin/bash'};
 const bin=process.env.SRV_BIN||path.join(os.homedir(),'.local/bin/srv'),caddy=process.env.CADDY_BIN||'caddy';
 const services=[];let browser,uploaded;
 const launch=(name,args)=>{const p=spawn(name,args,{env,stdio:['ignore','ignore','pipe']});p.stderr.on('data',()=>{});services.push(p);return p};
 try{
  const srvPort=await port(),tlsPort=await port(),site='srv.localhost:'+tlsPort;
  const output=execFileSync(bin,['web','setup','--config-only','--domain-entry','--domain',site,'--listen','127.0.0.1:'+srvPort],{env,encoding:'utf8'});
  const address=output.match(/https:\/\/[^\s]+/)[0];
  const folder=path.join(qa,'project'),program=path.join(qa,'probe');
  await fs.writeFile(program,"#!/bin/sh\nstty raw -echo\nprintf '\\033[?1049h\\033[?2004hПроект открыт\\r\\nPTY · READY\\r\\n'\ncat > captured\n",{mode:0o700});
  await fs.writeFile(path.join(env.XDG_CONFIG_HOME,'srv','config.yaml'),'servers:\n  - {host: local, color: "#cba6f7", projects: [{name: Demo, dir: "'+folder+'"}]}\npresets:\n  - {name: Probe, command: ["'+program+'"]}\n');
  await fs.writeFile(path.join(qa,'Caddyfile'),'{\n admin off\n auto_https disable_redirects\n skip_install_trust\n}\nhttps://'+site+' {\n bind 127.0.0.1\n tls internal\n reverse_proxy 127.0.0.1:'+srvPort+'\n}\n');
  launch(bin,['web']);launch(caddy,['run','--config',path.join(qa,'Caddyfile'),'--adapter','caddyfile']);
  browser=await chromium.launch({executablePath:process.env.CHROME_BIN||undefined,headless:true,args:['--no-proxy-server','--host-resolver-rules=MAP srv.localhost 127.0.0.1']});
  const ctx=await browser.newContext({viewport:{width:390,height:844},isMobile:true,hasTouch:true,ignoreHTTPSErrors:true,deviceScaleFactor:1});
  const page=await ctx.newPage();page.setDefaultTimeout(7000);
  const errors=[],outside=[];page.on('pageerror',e=>errors.push(e.message));page.on('request',r=>{if(!r.url().startsWith('https://'+site+'/'))outside.push(r.url())});
  const invitation=execFileSync(bin,['web','pair'],{env,encoding:'utf8'}).trim();
  for(let i=0;;i++){try{await page.goto(invitation);break}catch(e){if(i>15)throw e;await delay(180)}}
  await page.getByRole('button',{name:'Запустить агента',exact:true}).waitFor();
  await page.goto(address);
  const guest=await browser.newContext({ignoreHTTPSErrors:true});const replay=await guest.newPage();
  await replay.goto(invitation);await replay.getByText('Ссылка использована или истекла.',{exact:false}).waitFor();
  await guest.close();
  await page.getByRole('button',{name:'Запустить агента',exact:true}).click();
  await page.getByRole('button',{name:'Этот сервер',exact:true}).click();
  await page.getByRole('button',{name:folder,exact:true}).click();
  await page.getByRole('button',{name:'Probe',exact:true}).click();
  const hasScreen=()=>{if(!term)return false;const buf=term.buffer.active;for(let i=0;i<buf.length;i++)if(buf.getLine(i)?.translateToString().includes('READY'))return true;return false};
  await page.waitForFunction(hasScreen);
  const fromPC=()=>JSON.parse(execFileSync(bin,['web','ls'],{env,encoding:'utf8'}));
  const initial=fromPC()[0];assert.equal(initial.agent,'Probe');
  // Attach a desktop viewer to the same PTY and detach without closing the agent.
  const desk=spawn(bin,['web','attach',initial.id],{env,stdio:['pipe','pipe','pipe']});services.push(desk);
  await new Promise((resolve,reject)=>{let received='';const timer=setTimeout(()=>reject(Error('desktop attach timed out')),5000);desk.stdout.on('data',b=>{received+=b;if(received.includes('READY')){clearTimeout(timer);resolve()}})});
  const detached=new Promise(r=>desk.once('exit',r));desk.stdin.write(Buffer.from([29]));await detached;
  assert.equal(fromPC()[0].exited,false);
  await page.getByLabel('Промпт',{exact:true}).fill('строка один\nстрока два');
  await page.getByRole('button',{name:'Отправить',exact:true}).click();
  await page.waitForFunction(()=>document.querySelector('#draft').value==='');
  assert.equal(await fs.readFile(path.join(folder,'captured'),'utf8'),'\x1b[200~строка один\nстрока два\x1b[201~\r');
  await ctx.setOffline(true);await page.getByLabel('Промпт',{exact:true}).fill('Черновик с телефона');await ctx.setOffline(false);
  await page.reload();await page.waitForFunction(hasScreen);
  assert.equal(await page.locator('#draft').inputValue(),'Черновик с телефона');
  assert.equal(initial.id,fromPC()[0].id);
  const second=execFileSync(bin,['web','new','--host','local','--dir',qa,'--agent','Probe'],{env,encoding:'utf8'}).trim();
  const tab=id=>page.locator('#tabs button[data-id="'+id+'"]');
  await tab(second).click();assert.equal(await page.locator('#draft').inputValue(),'');
  await tab(initial.id).click();assert.equal(await page.locator('#draft').inputValue(),'Черновик с телефона');
  execFileSync(bin,['web','close',second],{env});

  await page.locator('#file').setInputFiles(path.resolve(__dirname,'../internal/web/assets/icon-192.png'));
  await page.waitForFunction(()=>document.querySelector('#draft').value.includes('/tmp/clip_'));
  uploaded=(await page.locator('#draft').inputValue()).match(/\/tmp\/clip_[\w]+\.png/)[0];
  assert.deepEqual(await fs.readFile(uploaded),await fs.readFile(path.resolve(__dirname,'../internal/web/assets/icon-192.png')));
  if(process.env.SRV_MOBILE_PNG)await page.screenshot({path:process.env.SRV_MOBILE_PNG});
  await page.getByRole('button',{name:'Действия сессии'}).click();await page.getByRole('button',{name:'Перезапустить агента',exact:true}).click();await page.getByRole('button',{name:'Перезапустить',exact:true}).click();
  await page.waitForFunction(id=>active!==id&&!!active,initial.id);await page.waitForFunction(hasScreen);
  assert.equal(fromPC().length,1);assert.notEqual(fromPC()[0].id,initial.id);
  assert.deepEqual(errors,[]);assert.deepEqual(outside,[]);
  console.log('Caddy HTTPS + WebSocket · 390×844 · login · 3-step launch · Unix list · multiline PTY input · reconnect · draft · PNG · restart · zero external requests');
 }finally{
  if(browser)await browser.close();
  for(const p of services){if(p.exitCode===null&&p.signalCode===null){const done=new Promise(r=>p.once('exit',r));p.kill('SIGTERM');await Promise.race([done,delay(1700)]);if(p.exitCode===null&&p.signalCode===null)p.kill('SIGKILL')}}
  if(uploaded)await fs.unlink(uploaded).catch(()=>{});
  await fs.rm(qa,{recursive:true,force:true});
 }
}
main().catch(e=>{console.error(e.message.replace(/(https:\/\/[^/]+\/)[a-f0-9]{32}/g,'$1…'));process.exitCode=1});
