'use strict';

// Incremental VT scrollback + Reader block cache: translates frozen scrollback rows once
// so 10,000-line sessions update Reader in O(viewport_rows) instead of O(total_scrollback).
let readerTermRef = null;
let readerFrozenBaseY = 0;
let readerFrozenBufLines = [];
let readerHistRef = null;
let readerHistLen = 0;
let readerHistBlocks = [];
let readerHistCarryLines = [];
let readerTermFrozenProcessed = 0;
let readerTermFrozenBlocks = [];
let readerTermCarryLines = [];

function resetReaderMemo() {
  readerTermRef = null;
  readerFrozenBaseY = 0;
  readerFrozenBufLines = [];
  readerHistRef = null;
  readerHistLen = 0;
  readerHistBlocks = [];
  readerHistCarryLines = [];
  readerTermFrozenProcessed = 0;
  readerTermFrozenBlocks = [];
  readerTermCarryLines = [];
}

function advanceFrozenBufferLines(terminal) {
  const buf = terminal.buffer.active;
  const baseY = buf.baseY;
  if (readerTermRef !== terminal || baseY < readerFrozenBaseY || baseY - readerFrozenBaseY > 2000) {
    readerTermRef = terminal;
    readerFrozenBaseY = 0;
    readerFrozenBufLines = [];
    readerTermFrozenProcessed = 0;
    readerTermFrozenBlocks = [];
    readerTermCarryLines = [];
  }
  for (let i = readerFrozenBaseY; i < baseY; i++) {
    const line = buf.getLine(i);
    if (!line) continue;
    const text = line.translateToString(true);
    if (line.isWrapped && readerFrozenBufLines.length) {
      readerFrozenBufLines[readerFrozenBufLines.length - 1] += text;
      // If the previous frozen line was already committed into carry, invalidate carry split.
      if (readerFrozenBufLines.length <= readerTermFrozenProcessed) {
        readerTermFrozenProcessed = 0;
        readerTermFrozenBlocks = [];
        readerTermCarryLines = [];
      }
    } else {
      readerFrozenBufLines.push(text);
    }
  }
  readerFrozenBaseY = baseY;

  const tail = [];
  const firstLine = buf.getLine(baseY);
  const joinToFrozen = !!(firstLine && firstLine.isWrapped && readerFrozenBufLines.length);
  for (let i = baseY; i < buf.length; i++) {
    const line = buf.getLine(i);
    if (!line) continue;
    const text = line.translateToString(true);
    if (i === baseY && joinToFrozen) {
      tail.push(readerFrozenBufLines[readerFrozenBufLines.length - 1] + text);
    } else if (line.isWrapped && tail.length) {
      tail[tail.length - 1] += text;
    } else {
      tail.push(text);
    }
  }
  while (tail.length && !tail.at(-1).trim()) tail.pop();
  return { tail, joinToFrozen };
}

// Read decoded VT rows safely as plain text, never interpreting output as HTML.
function bufferLines(terminal, screenOnly = false) {
  const buf = terminal.buffer.active;
  if (screenOnly) {
    const lines = [];
    const start = buf.viewportY;
    const end = Math.min(start + terminal.rows, buf.length);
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

  const { tail, joinToFrozen } = advanceFrozenBufferLines(terminal);
  if (!readerFrozenBufLines.length) return tail;
  const prefix = joinToFrozen ? readerFrozenBufLines.slice(0, -1) : readerFrozenBufLines;
  return prefix.concat(tail);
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
    const marker = (line.indexOf('```') !== -1 || line.indexOf('~~~') !== -1)
      ? line.match(/^\s*(\x60{3,}|~{3,})\s*([\w+-]*)\s*$/)
      : null;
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
    const next = (line.startsWith('    ') || line.charCodeAt(0) === 9) ? 'code' : 'text';
    if (next !== kind) {
      flush();
      kind = next;
      language = '';
    }
    group.push(next === 'code' ? (line.charCodeAt(0) === 9 ? line.slice(1) : line.slice(4)) : line);
  }
  flush();
  return blocks;
}

// Fast incremental block builder memoizing both settled historyLines AND frozen xterm scrollback rows.
function incrementalReaderBlocks(histLines, termInstance) {
  const hist = histLines || [];
  if (hist.length < 64) {
    const { tail, joinToFrozen } = advanceFrozenBufferLines(termInstance);
    if (readerFrozenBufLines.length < 64) {
      const live = !readerFrozenBufLines.length
        ? tail
        : (joinToFrozen ? readerFrozenBufLines.slice(0, -1) : readerFrozenBufLines).concat(tail);
      return readerBlocks(hist.concat(live));
    }
  }

  // 1. Incrementally memoize settled historyLines blocks up to last blank separator line.
  if (hist !== readerHistRef || hist.length < readerHistLen) {
    let splitIdx = hist.length - 1;
    while (splitIdx > 0 && hist[splitIdx].trim() !== '') splitIdx--;
    if (splitIdx > 32) {
      readerHistBlocks = readerBlocks(hist.slice(0, splitIdx));
      readerHistCarryLines = hist.slice(splitIdx);
      readerHistRef = hist;
      readerHistLen = hist.length;
    } else {
      readerHistBlocks = [];
      readerHistCarryLines = hist.slice();
      readerHistRef = hist;
      readerHistLen = hist.length;
    }
  } else if (hist.length > readerHistLen) {
    for (let i = readerHistLen; i < hist.length; i++) {
      readerHistCarryLines.push(hist[i]);
    }
    readerHistLen = hist.length;
    if (readerHistCarryLines.length > 256) {
      let splitIdx = readerHistCarryLines.length - 1;
      while (splitIdx > 0 && readerHistCarryLines[splitIdx].trim() !== '') splitIdx--;
      if (splitIdx > 32) {
        const more = readerBlocks(readerHistCarryLines.slice(0, splitIdx));
        for (let i = 0; i < more.length; i++) readerHistBlocks.push(more[i]);
        readerHistCarryLines = readerHistCarryLines.slice(splitIdx);
      }
    }
  }

  // 2. Incrementally memoize frozen xterm scrollback rows (`0 .. buf.baseY`) so live ticks only parse viewport tail!
  const { tail, joinToFrozen } = advanceFrozenBufferLines(termInstance);
  const usableFrozenLen = joinToFrozen
    ? Math.max(0, readerFrozenBufLines.length - 1)
    : readerFrozenBufLines.length;

  if (usableFrozenLen < readerTermFrozenProcessed) {
    readerTermFrozenProcessed = 0;
    readerTermFrozenBlocks = [];
    readerTermCarryLines = [];
  }

  if (usableFrozenLen > readerTermFrozenProcessed) {
    if (readerTermFrozenProcessed === 0 && readerTermCarryLines.length === 0) {
      // Initial bulk memoization of historyCarry + frozen scrollback prefix up to last blank line outside code fences.
      let splitIdx = usableFrozenLen - 1;
      while (splitIdx > 0 && readerFrozenBufLines[splitIdx].trim() !== '') splitIdx--;
      // Ensure splitIdx is outside fenced code blocks by checking fence parity.
      let fences = 0;
      for (let i = 0; i < readerHistCarryLines.length; i++) {
        const l = readerHistCarryLines[i];
        if ((l.indexOf('```') !== -1 || l.indexOf('~~~') !== -1) && /^\s*(\x60{3,}|~{3,})/.test(l)) fences++;
      }
      for (let i = 0; i < splitIdx; i++) {
        const l = readerFrozenBufLines[i];
        if ((l.indexOf('```') !== -1 || l.indexOf('~~~') !== -1) && /^\s*(\x60{3,}|~{3,})/.test(l)) fences++;
      }
      if (splitIdx > 32 && (fences & 1) === 0) {
        readerTermFrozenBlocks = readerBlocks(
          readerHistCarryLines.concat(readerFrozenBufLines.slice(0, splitIdx)),
        );
        readerTermCarryLines = readerFrozenBufLines.slice(splitIdx, usableFrozenLen);
        readerTermFrozenProcessed = usableFrozenLen;
      }
    } else {
      for (let i = readerTermFrozenProcessed; i < usableFrozenLen; i++) {
        readerTermCarryLines.push(readerFrozenBufLines[i]);
      }
      readerTermFrozenProcessed = usableFrozenLen;
    }
  }

  if (readerTermFrozenProcessed > 0) {
    const tailBlocks = readerBlocks(readerTermCarryLines.concat(tail));
    return readerHistBlocks.concat(readerTermFrozenBlocks, tailBlocks);
  }

  const frozenSlice = usableFrozenLen === readerFrozenBufLines.length
    ? readerFrozenBufLines
    : readerFrozenBufLines.slice(0, usableFrozenLen);
  const tailBlocks = readerBlocks(readerHistCarryLines.concat(frozenSlice, tail));
  return readerHistBlocks.concat(tailBlocks);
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
  resetReaderMemo();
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
    const blocks = incrementalReaderBlocks(historyLines, term);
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
