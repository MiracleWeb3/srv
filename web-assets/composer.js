'use strict';

const defaultSnippets = ['/compact', '/clear', 'Check for errors', 'git status'];
const sending = new Set();
const uploading = new Set();
const wsEncoder = new TextEncoder();
const fastImageTypes = new Set(['image/png', 'image/jpeg', 'image/webp']);
const attachmentThumbUrls = new Map();
const imageUploadCache = new Map();
const FAST_IMG_PASSTHROUGH_BYTES = 220 * 1024;
const MAX_IMG_UPLOAD_EDGE = 2048;

let live = false;
let modelMenu = false;
let lastDraftVal = null;
let draftSaveTimer = null;
let draftPendingId = '';
let draftPendingVal = '';

const slashCommands = {
  agy: ['/plan', '/compact', '/goal', '/boost', '/browser', '/help', '/exit'],
  claude: ['/model', '/compact', '/clear', '/resume', '/status', '/login', '/help', '/exit'],
  codex: ['/model', '/compact', '/clear', '/resume', '/status', '/help', '/exit'],
  jcode: ['/model', '/compact', '/clear', '/resume', '/status', '/login', '/help', '/exit'],
  opencode: ['/models', '/compact', '/new', '/sessions', '/connect', '/help', '/exit'],
  pi: ['/model', '/compact', '/clear', '/help', '/exit']
};

function noAutocorrect(el) {
  el.setAttribute('autocorrect', 'off');
  el.setAttribute('autocapitalize', 'off');
  el.setAttribute('autocomplete', 'off');
  el.spellcheck = false;
  return el;
}

function revokeThumbUrl(id) {
  const prev = attachmentThumbUrls.get(id);
  if (prev) {
    URL.revokeObjectURL(prev);
    attachmentThumbUrls.delete(id);
  }
}

function flushDraftSave() {
  clearTimeout(draftSaveTimer);
  draftSaveTimer = null;
  if (draftPendingId) {
    save('draft:' + draftPendingId, draftPendingVal);
    draftPendingId = '';
  }
}

function cancelDraftSave(id) {
  if (draftPendingId === id) {
    clearTimeout(draftSaveTimer);
    draftSaveTimer = null;
    draftPendingId = '';
  }
}

function scheduleDraftSave(id, val) {
  if (!id) return;
  if (draftPendingId && draftPendingId !== id) flushDraftSave();
  draftPendingId = id;
  draftPendingVal = val;
  clearTimeout(draftSaveTimer);
  draftSaveTimer = setTimeout(flushDraftSave, 350);
}

window.addEventListener('pagehide', flushDraftSave);

function agentID() {
  const s = current();
  if (!s || s.shell) return '';
  return (catalog?.agents.find(a => a.id === s.agent || a.name === s.agent)?.id || s.agent || '').toLowerCase();
}

function rawInput(text) {
  if (current()?.read_only || ended() || !linkReady || socket?.readyState !== WebSocket.OPEN || socket.bufferedAmount > 262144) {
    notice('Terminal not connected');
    return false;
  }
  if (typeof markSessionUserInput === 'function') markSessionUserInput(active);
  socket.send(wsEncoder.encode(text));
  return true;
}

function sendSlash(text) {
  if (!rawInput(text)) return;
  const targetId = active;
  setTimeout(() => {
    if (active === targetId && !ended()) rawInput('\r');
  }, 90);
  modelMenu = false;
  $('draft').value = '';
  if (active) {
    cancelDraftSave(active);
    save('draft:' + active, '');
  }
  composeState();
}

function showSlashMenu() {
  const el = $('slash-menu');
  const draft = $('draft');
  const id = agentID();
  const token = draft.value;
  if (live || !id || !token.startsWith('/') || token.includes('\n') || !slashCommands[id] || current()?.read_only) {
    el.hidden = true;
    return;
  }
  let choices = [];
  if (modelMenu || /^\/model\s/.test(token)) {
    const command = id === 'opencode' ? '/models' : '/model';
    choices = [button(command + ' · list', () => sendSlash(command))];
    if (id === 'claude') {
      for (const m of ['sonnet', 'opus', 'haiku']) {
        choices.push(button(m, () => sendSlash(command + ' ' + m)));
      }
    }
  } else {
    choices = slashCommands[id]
      .filter(c => c.startsWith(token))
      .map(c => button(c, () => {
        if (c === '/model' && id === 'claude') {
          modelMenu = true;
          draft.value = '/model ';
          rememberDraft();
        } else {
          sendSlash(c);
        }
      }));
  }
  el.hidden = !choices.length;
  el.replaceChildren(...choices);
}

function setLive(on) {
  const d = $('draft');
  flushDraftSave();
  if (on && active) save('draft:' + active, d.value);
  live = on;
  modelMenu = false;
  d.value = on ? '' : prefs('draft:' + active, '');
  d.placeholder = on ? 'Direct typing (Live)…' : 'Message…';
  $('live-toggle').setAttribute('aria-pressed', String(on));
  lastDraftVal = null;
  composeState();
}

function composeState() {
  const id = active;
  const file = id && prefs('attachment:' + id, null);
  $('attachment').hidden = !file || live;
  if (file) {
    const validThumb = file.thumb && (!file.thumb.startsWith('blob:') || attachmentThumbUrls.get(id) === file.thumb);
    if (validThumb) $('thumb').src = file.thumb;
    else $('thumb').removeAttribute('src');
    $('filename').textContent = file.name;
  } else {
    $('thumb').removeAttribute('src');
  }

  const draft = $('draft');
  const hasText = !!(draft.value || file);
  const sendBtn = $('send');
  sendBtn.setAttribute('aria-label', hasText ? 'Send' : 'Enter');
  sendBtn.classList.toggle('is-enter', !hasText);
  sendBtn.disabled = !id || ended() || sending.has(id) || uploading.has(id);
  $('upload').disabled = !id || uploading.has(id) || ended() || live;
  $('slash-toggle').hidden = !live && !slashCommands[agentID()];
  showSlashMenu();

  if (draft.value !== lastDraftVal) {
    lastDraftVal = draft.value;
    draft.style.height = 'auto';
    draft.style.height = Math.min(112, Math.max(38, draft.scrollHeight)) + 'px';
  }
}

function loadComposer() {
  setLive(false);
  setPad(false);
}

function rememberDraft() {
  if (active && !live) scheduleDraftSave(active, $('draft').value);
  composeState();
}

function showSnippets(open) {
  $('snip-toggle').setAttribute('aria-expanded', String(open));
  $('snippets').hidden = !open;
  if (!open) return;
  const choices = prefs('snippets', defaultSnippets).map(text => button(text, () => {
    const d = $('draft');
    d.setRangeText(text, d.selectionStart, d.selectionEnd, 'end');
    rememberDraft();
    showSnippets(false);
  }));
  $('snippets').replaceChildren(...choices, button('Edit Quick Prompts…', editSnippets));
}

function editSnippets() {
  showSnippets(false);
  const field = noAutocorrect(document.createElement('textarea'));
  field.rows = 6;
  field.value = prefs('snippets', defaultSnippets).join('\n');
  field.setAttribute('aria-label', 'One prompt per line');
  const saveBtn = button('Save Prompts', () => {
    save('snippets', field.value.split('\n').map(s => s.trim()).filter(Boolean));
    dialog.close();
    notice('Quick prompts saved');
  });
  saveBtn.className = 'primary';
  pane('Quick Prompts', [field, saveBtn], 'snippets');
}

async function fingerprintBlob(blob) {
  try {
    if (crypto?.subtle && blob.size <= 16 * 1024 * 1024) {
      const buf = await blob.arrayBuffer();
      const digest = await crypto.subtle.digest('SHA-256', buf);
      return Array.from(new Uint8Array(digest)).map(b => b.toString(16).padStart(2, '0')).join('');
    }
  } catch {}
  return '';
}

async function readPicture(file, needThumb = true) {
  if (fastImageTypes.has(file.type) && file.size <= FAST_IMG_PASSTHROUGH_BYTES) {
    return {
      png: file,
      thumb: needThumb ? URL.createObjectURL(file) : '',
      isBlobUrl: needThumb,
      rawSize: file.size
    };
  }

  let src = null;
  let w = 0;
  let h = 0;
  let cleanup = null;

  if (typeof createImageBitmap === 'function') {
    try {
      const bmp = await createImageBitmap(file);
      src = bmp;
      w = bmp.width;
      h = bmp.height;
      cleanup = () => { try { bmp.close(); } catch {} };
    } catch {}
  }

  if (!src) {
    const img = new Image();
    const url = URL.createObjectURL(file);
    try {
      await new Promise((ok, fail) => {
        img.onload = ok;
        img.onerror = () => fail(Error('Unsupported image format'));
        img.src = url;
      });
      src = img;
      w = img.naturalWidth;
      h = img.naturalHeight;
    } finally {
      URL.revokeObjectURL(url);
    }
  }

  function canvasAt(limit) {
    const ratio = Math.min(1, limit / Math.max(w, h, 1));
    const canvas = document.createElement('canvas');
    canvas.width = Math.max(1, Math.round(w * ratio));
    canvas.height = Math.max(1, Math.round(h * ratio));
    canvas.getContext('2d').drawImage(src, 0, 0, canvas.width, canvas.height);
    return canvas;
  }

  try {
    const needsResize = Math.max(w, h) > MAX_IMG_UPLOAD_EDGE || w * h > 16000000;
    const canvas = canvasAt(MAX_IMG_UPLOAD_EDGE);
    let optimized = await new Promise(resolve => canvas.toBlob(resolve, 'image/webp', 0.86));
    if (!optimized || optimized.type !== 'image/webp') {
      optimized = await new Promise(resolve => canvas.toBlob(resolve, 'image/jpeg', 0.88));
    }

    let out = optimized || file;
    const canKeepOrig = !needsResize && fastImageTypes.has(file.type) && file.size <= 10 * 1024 * 1024;
    if (canKeepOrig && (!optimized || file.size <= optimized.size * 1.15)) {
      out = file;
    }
    if (!out) throw Error('Failed to prepare image');
    const thumb = needThumb ? canvasAt(96).toDataURL('image/jpeg', 0.75) : '';
    return { png: out, thumb, isBlobUrl: false, rawSize: file.size };
  } finally {
    if (cleanup) cleanup();
  }
}

async function attachFile(file, id) {
  if (!file || !id || uploading.has(id)) return;
  uploading.add(id);
  composeState();
  try {
    const { png, thumb, isBlobUrl } = await readPicture(file, true);
    const { path } = await api(target('png', id), png, true);
    revokeThumbUrl(id);
    if (isBlobUrl) attachmentThumbUrls.set(id, thumb);
    save('attachment:' + id, { path, name: file.name || 'image', thumb });
  } finally {
    uploading.delete(id);
    composeState();
  }
}

function clipboardImage(dt) {
  if (!dt) return null;
  if (dt.items) {
    for (const item of dt.items) {
      if (item.kind === 'file' && item.type && item.type.startsWith('image/')) {
        const f = item.getAsFile();
        if (f) return f;
      }
    }
  }
  if (dt.files) {
    for (const f of dt.files) {
      if (f.type && f.type.startsWith('image/')) return f;
    }
  }
  return null;
}

async function pasteImageToTerminal(file, id) {
  if (!file || !id || uploading.has(id)) return;
  uploading.add(id);
  composeState();
  const t0 = performance.now();
  notice('Uploading image…');
  try {
    const hash = await fingerprintBlob(file);
    const cached = hash ? imageUploadCache.get(hash) : null;
    if (cached && Date.now() - cached.ts < 600000) {
      const entry = typeof termPool !== 'undefined' ? termPool.get(id) : null;
      const ws = entry?.socket || (id === active ? socket : null);
      if (!ws || ws.readyState !== WebSocket.OPEN) throw Error('Terminal not connected');
      ws.send(wsEncoder.encode(cached.path + ' '));
      const ms = Math.max(1, Math.round(performance.now() - t0));
      notice('Pasted ' + cached.path + ' (cached · ' + ms + ' ms)');
      return;
    }

    const { png: payload, rawSize } = await readPicture(file, false);
    const res = await api(target('png', id) + '?paste=1', payload, true);
    const path = res.path;
    if (hash) {
      if (imageUploadCache.size >= 48) {
        const oldest = imageUploadCache.keys().next().value;
        if (oldest) imageUploadCache.delete(oldest);
      }
      imageUploadCache.set(hash, { path, ts: Date.now() });
    }
    if (!res.pasted) {
      const entry = typeof termPool !== 'undefined' ? termPool.get(id) : null;
      const ws = entry?.socket || (id === active ? socket : null);
      if (!ws || ws.readyState !== WebSocket.OPEN) throw Error('Terminal not connected');
      ws.send(wsEncoder.encode(' ' + path + ' '));
    }
    const ms = Math.max(1, Math.round(performance.now() - t0));
    const kb = Math.max(1, Math.round((payload.size || 0) / 1024));
    const saved = rawSize > (payload.size || 0) + 32768
      ? ' · -' + Math.round((1 - payload.size / rawSize) * 100) + '%'
      : '';
    notice('Pasted ' + path + ' (' + kb + ' KB' + saved + ' · ' + ms + ' ms)');
  } finally {
    uploading.delete(id);
    composeState();
  }
}

async function submit() {
  const id = active;
  const draft = $('draft').value;
  const file = prefs('attachment:' + id, null);
  if (!id || sending.has(id) || uploading.has(id)) return;
  if (live) { rawInput('\r'); return; }
  if (!file && slashCommands[agentID()] && /^\/[\w-]+(?: [^\r\n\x1b]*)?$/.test(draft)) {
    sendSlash(draft);
    return;
  }
  if (!draft && !file) {
    sendKey('Enter');
    return;
  }
  sending.add(id);
  composeState();
  try {
    const text = file ? [draft, file.path].filter(Boolean).join(' ') : draft;
    enqueue(id, text);
    cancelDraftSave(id);
    save('draft:' + id, '');
    if (active === id) $('draft').value = '';
    if (file) {
      revokeThumbUrl(id);
      save('attachment:' + id, null);
    }
    await drainQueue();
  } finally {
    sending.delete(id);
    composeState();
  }
}

function setPad(open) {
  cancelPadTap();
  clearModifiers();
  showSnippets(false);
  if (open && document.activeElement === $('draft')) $('draft').blur();
  $('pad').hidden = !open;
  $('nav').hidden = !open;
  $('compose-card').hidden = open;
  $('keyboard').hidden = open;
  $('pad-toggle').setAttribute('aria-expanded', String(open));
  if (!open) composeState();
}

function installComposer() {
  const draft = $('draft');
  draft.oninput = e => {
    if (!live) {
      modelMenu = /^\/model\s/.test(draft.value);
      rememberDraft();
      return;
    }
    if (e.isComposing) return;
    if (draft.value) rawInput(draft.value);
    draft.value = '';
    composeState();
  };

  const special = {
    ArrowLeft: '←', ArrowRight: '→', ArrowUp: '↑', ArrowDown: '↓',
    Escape: 'Esc', Enter: 'Enter', Tab: 'Tab', Backspace: 'Backspace'
  };

  draft.addEventListener('keydown', e => {
    if (e.isComposing || e.keyCode === 229) return;
    // Desktop convenience: Enter submits draft, Shift+Enter inserts newline.
    if (!live && !modifiers.size && e.key === 'Enter' && !e.shiftKey && !e.ctrlKey && !e.altKey && !e.metaKey && matchMedia('(pointer: fine)').matches) {
      e.preventDefault();
      submit().catch(err => notice(err.message));
      return;
    }
    if (!modifiers.size && !live) return;
    if (live && !modifiers.size) {
      if (special[e.key] && !e.ctrlKey && !e.altKey && !e.metaKey) {
        e.preventDefault();
        sendKey(special[e.key]);
      }
      return;
    }
    const key = special[e.key] || (e.key.length === 1 ? e.key : '');
    if (key) {
      e.preventDefault();
      sendKey(key);
    }
  });

  draft.addEventListener('beforeinput', e => {
    if (!e.cancelable || e.isComposing) return;
    if (live && !modifiers.size) {
      const type = e.inputType;
      const data = type === 'deleteContentBackward' ? '\x7f'
        : (type === 'insertLineBreak' || type === 'insertParagraph') ? '\r'
        : (type === 'insertText' || type === 'insertReplacementText') ? e.data : '';
      if (data) {
        e.preventDefault();
        rawInput(data);
      }
      return;
    }
    if (!modifiers.size) return;
    const key = (e.inputType === 'insertText' && e.data?.length === 1) ? e.data
      : e.inputType === 'deleteContentBackward' ? 'Backspace'
      : e.inputType === 'insertLineBreak' ? 'Enter' : '';
    if (key) {
      e.preventDefault();
      if (key.toLowerCase() === 'c' && modifiers.has('Ctrl') && !modifiers.has('Alt')) {
        cShortcut(modifiers.has('Shift'));
      } else {
        sendKey(key);
      }
    }
  });

  draft.addEventListener('compositionstart', clearModifiers);

  function syncKeyboardBtn() {
    const open = document.activeElement === draft;
    $('keyboard').setAttribute('aria-pressed', String(open));
    $('keyboard').setAttribute('aria-label', open ? 'Hide keyboard' : 'Show keyboard');
  }
  draft.onfocus = draft.onblur = () => queueMicrotask(syncKeyboardBtn);

  window.addEventListener('srv:keyboard', e => {
    if (!e.detail.open && document.activeElement === draft) {
      draft.blur();
    }
  });

  // Prevent toolbar buttons from stealing focus & dismissing mobile keyboard on mouse/tap.
  for (const id of ['keyboard', 'upload', 'snip-toggle', 'slash-toggle', 'live-toggle', 'pad-toggle', 'send', 'remove-file', 'pad-close']) {
    const btn = $(id);
    if (btn) btn.onmousedown = e => e.preventDefault();
  }

  $('keyboard').onclick = () => {
    if (document.activeElement === draft) draft.blur();
    else draft.focus({ preventScroll: true });
  };
  $('pad-toggle').onclick = () => setPad(true);
  $('pad-close').onclick = () => { setPad(false); draft.focus({ preventScroll: true }); };
  $('snip-toggle').onclick = () => showSnippets($('snippets').hidden);
  $('live-toggle').onclick = () => setLive(!live);
  $('slash-toggle').onclick = () => {
    if (live) { rawInput('/'); return; }
    modelMenu = false;
    draft.value = '/';
    rememberDraft();
  };

  document.addEventListener('pointerdown', e => {
    if (!e.target.closest('#snippets, #snip-toggle')) showSnippets(false);
  });

  document.addEventListener('paste', e => {
    if (appMode !== 'terminal' || dialog.open || !active || ended() || current()?.read_only) return;
    const img = clipboardImage(e.clipboardData);
    if (!img) return;
    e.preventDefault();
    pasteImageToTerminal(img, active).catch(err => notice(err.message || 'Image upload failed'));
  });

  $('upload').onclick = () => $('file').click();
  $('file').onchange = e => {
    const file = e.target.files[0];
    e.target.value = '';
    attachFile(file, active).catch(err => notice(err.message));
  };
  $('remove-file').onclick = () => {
    if (active) {
      revokeThumbUrl(active);
      save('attachment:' + active, null);
    }
    composeState();
  };
  $('send').onclick = () => submit().catch(err => notice(err.message));
}
