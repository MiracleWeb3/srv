'use strict';

// Read decoded VT rows, never interpret terminal output as markup.
function bufferLines(terminal, screenOnly = false) {
  const buf = terminal.buffer.active;
  const lines = [];
  const start=screenOnly?buf.viewportY:0, end=screenOnly?Math.min(start+terminal.rows,buf.length):buf.length;
  for (let i=start; i<end; i++) {
    const line = buf.getLine(i);
    if (!line) continue;
    const text = line.translateToString(true);
    if (line.isWrapped && lines.length) lines[lines.length-1] += text;
    else lines.push(text);
  }
  while (lines.length && !lines.at(-1).trim()) lines.pop();
  return lines;
}

function readerBlocks(lines) {
  const blocks = [];
  let group = [], kind = 'text', language = '', fence = '';
  function flush() {
    if (group.length) blocks.push({kind, language, text:group.join('\n')});
    group = [];
  }
  for (let line of lines) {
    line = line.replace(/^\s*[│┃║] ?/, '').replace(/\s*[│┃║]\s*$/, '');
    const marker = line.match(/^\s*(\x60{3,}|~{3,})\s*([\w+-]*)\s*$/);
    if (fence) {
      if (marker && marker[1][0] === fence[0] && marker[1].length >= fence.length && !marker[2]) {
        flush(); fence = ''; kind = 'text'; language = '';
      } else group.push(line);
      continue;
    }
    if (marker) { flush(); kind='code'; language=marker[2]; fence=marker[1]; continue; }
    if (!line.trim() || /^[\s\u2500-\u257f]+$/u.test(line)) { flush(); kind='text'; continue; }
    const next = /^( {4}|\t)/.test(line) ? 'code' : 'text';
    if (next !== kind) { flush(); kind=next; language=''; }
    group.push(next === 'code' ? line.replace(/^( {4}|\t)/,'') : line);
  }
  flush();
  return blocks;
}

function highlight(code) {
  const frag = document.createDocumentFragment();
  const pattern = /(\/\/[^\n]*|#[^\n]*|\/\*[\s\S]*?\*\/)|("(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*')|\b(\d+(?:\.\d+)?)\b|\b(const|let|var|return|func|function|class|def|if|else|for|while|import|from|type|struct|select|case|switch|true|false|null|nil|await|async|export|package|echo|git|SELECT|FROM|WHERE)\b/g;
  let end = 0;
  for (const match of code.matchAll(pattern)) {
    frag.append(code.slice(end,match.index));
    const span=document.createElement('span');
    span.className=match[1]?'tok-comment':match[2]?'tok-str':match[3]?'tok-num':'tok-key';
    span.textContent=match[0]; frag.append(span); end=match.index+match[0].length;
  }
  frag.append(code.slice(end)); return frag;
}

function readerBlock(block) {
  if (block.kind === 'text') {
    const p=document.createElement('p'); p.textContent=block.text; return p;
  }
  const section=document.createElement('section'), header=document.createElement('div');
  const pre=document.createElement('pre'), code=document.createElement('code'), label=document.createElement('span');
  section.className='code-block'; header.className='code-head'; label.textContent=block.language || 'Код';
  header.append(label,button('Копировать',()=>copyText(block.text)));
  code.append(highlight(block.text)); pre.append(code); section.append(header,pre); return section;
}

let readerTimer, previousBlocks = [];
function nativeSelectionIn(node) {
  const selection = window.getSelection();
  return selection && !selection.isCollapsed && node.contains(selection.anchorNode);
}
function resetReader() {
  clearTimeout(readerTimer); readerTimer=null; previousBlocks=[];
  $('reader').replaceChildren(document.createElement('div'));
}
function scheduleReader() {
  if (readerTimer || $('reader').hidden || !term) return;
  readerTimer=setTimeout(()=>{
    readerTimer=null;
    const view=$('reader');
    if (view.hidden || !term || nativeSelectionIn(view)) return;
    const follow=view.scrollHeight-view.clientHeight-view.scrollTop<35;
    const blocks=readerBlocks(historyLines.concat(bufferLines(term))), body=view.firstElementChild;
    for (let i=0;i<blocks.length;i++) {
      const a=blocks[i], b=previousBlocks[i];
      if (b && a.text===b.text && a.kind===b.kind && a.language===b.language) continue;
      const el=readerBlock(a);
      if (body.children[i]) body.children[i].replaceWith(el); else body.append(el);
    }
    while (body.children.length>blocks.length) body.lastElementChild.remove();
    previousBlocks=blocks;
    if(follow)view.scrollTop=view.scrollHeight;
  },90);
}
