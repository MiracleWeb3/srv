'use strict';

// Read decoded VT rows safely as plain text, never interpreting output as HTML.
function bufferLines(terminal, screenOnly = false) {
  const buf = terminal.buffer.active;
  const lines = [];
  const start = screenOnly ? buf.viewportY : 0;
  const end = screenOnly ? Math.min(start + terminal.rows, buf.length) : buf.length;
  for (let i = start; i < end; i++) {
    const line = buf.getLine(i);
    if (!line) continue;
    const text = line.translateToString(true);
    if (line.isWrapped && lines.length) lines[lines.length - 1] += text;
    else lines.push(text);
  }
  while (lines.length && !lines.at(-1).trim()) lines.pop();
  return lines;
}

function readerBlocks(lines) {
  const blocks = [];
  let group = [];
  let kind = 'text';
  let language = '';
  let fence = '';

  function flush() {
    if (group.length) blocks.push({ kind, language, text: group.join('\n') });
    group = [];
  }

  for (let line of lines) {
    line = line.replace(/^\s*[│┃║] ?/, '').replace(/\s*[│┃║]\s*$/, '');
    const marker = line.match(/^\s*(\x60{3,}|~{3,})\s*([\w+-]*)\s*$/);
    if (fence) {
      if (marker && marker[1][0] === fence[0] && marker[1].length >= fence.length && !marker[2]) {
        flush();
        fence = '';
        kind = 'text';
        language = '';
      } else {
        group.push(line);
      }
      continue;
    }
    if (marker) {
      flush();
      kind = 'code';
      language = marker[2];
      fence = marker[1];
      continue;
    }
    if (!line.trim() || /^[\s\u2500-\u257f]+$/u.test(line)) {
      flush();
      kind = 'text';
      continue;
    }
    const next = /^( {4}|\t)/.test(line) ? 'code' : 'text';
    if (next !== kind) {
      flush();
      kind = next;
      language = '';
    }
    group.push(next === 'code' ? line.replace(/^( {4}|\t)/, '') : line);
  }
  flush();
  return blocks;
}

function highlight(code) {
  const frag = document.createDocumentFragment();
  const pattern = /(\/\/[^\n]*|#[^\n]*|\/\*[\s\S]*?\*\/)|("(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*')|\b(\d+(?:\.\d+)?)\b|\b(const|let|var|return|func|function|class|def|if|else|for|while|import|from|type|struct|select|case|switch|true|false|null|nil|await|async|export|package|echo|git|SELECT|FROM|WHERE)\b/g;
  let end = 0;
  for (const match of code.matchAll(pattern)) {
    frag.append(code.slice(end, match.index));
    const span = document.createElement('span');
    span.className = match[1] ? 'tok-comment' : match[2] ? 'tok-str' : match[3] ? 'tok-num' : 'tok-key';
    span.textContent = match[0];
    frag.append(span);
    end = match.index + match[0].length;
  }
  frag.append(code.slice(end));
  return frag;
}

function readerBlock(block) {
  if (block.kind === 'text') {
    const p = document.createElement('p');
    p.textContent = block.text;
    return p;
  }
  const section = document.createElement('section');
  const header = document.createElement('div');
  const pre = document.createElement('pre');
  const code = document.createElement('code');
  const label = document.createElement('span');
  section.className = 'code-block';
  header.className = 'code-head';
  label.textContent = block.language || 'Code';
  header.append(label, button('Copy', () => copyText(block.text)));
  code.append(highlight(block.text));
  pre.append(code);
  section.append(header, pre);
  return section;
}

let readerTimer = null;
let previousBlocks = [];

function nativeSelectionIn(node) {
  const sel = window.getSelection();
  return !!(sel && !sel.isCollapsed && node && node.contains(sel.anchorNode));
}

function resetReader() {
  clearTimeout(readerTimer);
  readerTimer = null;
  previousBlocks = [];
  const wrap = document.createElement('div');
  const bar = document.createElement('div');
  bar.className = 'reader-toolbar';
  const hint = document.createElement('span');
  hint.textContent = 'Select any text to copy';
  const actions = document.createElement('div');
  actions.style.display = 'flex';
  actions.style.gap = '6px';
  const copyBtn = button('Copy All', () => {
    const all = historyLines.concat(term ? bufferLines(term) : []).join('\n');
    if (all) copyText(all);
  });
  copyBtn.className = 'secondary';
  const backBtn = button('Terminal', () => setView('terminal'));
  backBtn.className = 'primary';
  actions.append(copyBtn, backBtn);
  bar.append(hint, actions);
  const body = document.createElement('div');
  body.className = 'reader-body';
  wrap.append(bar, body);
  $('reader').replaceChildren(wrap);
}

function scheduleReader() {
  if (readerTimer || $('reader').hidden || !term) return;
  readerTimer = setTimeout(() => {
    readerTimer = null;
    const viewEl = $('reader');
    if (viewEl.hidden || !term || nativeSelectionIn(viewEl)) return;
    const follow = (viewEl.scrollHeight - viewEl.clientHeight - viewEl.scrollTop) < 40;
    const blocks = readerBlocks(historyLines.concat(bufferLines(term)));
    const body = viewEl.querySelector('.reader-body');
    if (!body) return;
    for (let i = 0; i < blocks.length; i++) {
      const a = blocks[i];
      const b = previousBlocks[i];
      if (b && a.text === b.text && a.kind === b.kind && a.language === b.language) continue;
      const node = readerBlock(a);
      if (body.children[i]) body.children[i].replaceWith(node);
      else body.append(node);
    }
    while (body.children.length > blocks.length) body.lastElementChild.remove();
    previousBlocks = blocks;
    if (follow) viewEl.scrollTop = viewEl.scrollHeight;
  }, 90);
}
