'use strict';

// Shared Fluid physics & gesture coordinator loaded from ui.js (window.Fluid).

const keyBytes = {
  Enter: '\r',
  Esc: '\x1b',
  Tab: '\t',
  '⇧Tab': '\x1b[Z',
  '←': '\x1b[D',
  '↓': '\x1b[B',
  '↑': '\x1b[A',
  '→': '\x1b[C',
  PgUp: '\x1b[5~',
  PgDn: '\x1b[6~',
  Home: '\x1b[H',
  End: '\x1b[F',
  '^C': '\x03',
  Backspace: '\x7f',
  y: 'y',
  n: 'n'
};

let cancelPadTap = () => {};
let cancelTouchInertia = () => {};
const modifiers = new Set();

function paintModifiers() {
  for (const el of $('mods').children) {
    el.setAttribute('aria-pressed', String(modifiers.has(el.dataset.mod)));
  }
}

function clearModifiers() {
  modifiers.clear();
  paintModifiers();
}

function shortcutBytes(key) {
  const shift = modifiers.has('Shift');
  const alt = modifiers.has('Alt');
  const ctrl = modifiers.has('Ctrl');
  const mod = 1 + Number(shift) + 2 * Number(alt) + 4 * Number(ctrl);
  const raw = keyBytes[key] ?? key;
  if (mod === 1) return raw;
  if (['←', '↓', '↑', '→'].includes(key)) return '\x1b[1;' + mod + raw.at(-1);
  if (key === 'Tab' && mod === 2) return keyBytes['⇧Tab'];
  if (['Tab', 'Enter', 'Backspace', 'Esc'].includes(key)) {
    return '\x1b[' + raw.charCodeAt(0) + ';' + mod + 'u';
  }
  if (key.length !== 1) return raw;
  const upper = key.toUpperCase();
  let ch = shift ? upper : key;
  if (ctrl) {
    if (/^[A-Z@\[\\\]\^_]$/.test(upper)) ch = String.fromCharCode(upper.charCodeAt(0) & 31);
    else if (key === ' ') ch = '\x00';
    else return '\x1b[' + key.codePointAt(0) + ';' + mod + 'u';
  }
  return (alt ? '\x1b' : '') + ch;
}

function sendKey(key) {
  if (!linkReady || !socket || socket.readyState !== WebSocket.OPEN || !active || ended() || current()?.read_only) {
    notice('Session is not writable');
    return false;
  }
  socket.send(JSON.stringify({ type: 'raw', text: shortcutBytes(key) }));
  clearModifiers();
  if (prefs('haptics', true)) navigator.vibrate?.(6);
  return true;
}

function interrupt() {
  if (!sendKey('^C')) return;
  if (nativeSelectionIn($('stage'))) window.getSelection().removeAllRanges();
  term?.clearSelection();
}

function cShortcut(copyOnly) {
  const draft = $('draft');
  const draftSel = document.activeElement === draft && draft.value.slice(draft.selectionStart, draft.selectionEnd);
  const selected = draftSel || outputSelection();
  if (selected || copyOnly) copyOutput(selected);
  else interrupt();
}

function handleCShortcut(e) {
  if (!active || dialog.open || e.isComposing || e.keyCode === 229 || e.altKey || modifiers.has('Alt')) return;
  if (e.code !== 'KeyC' && e.key.toLowerCase() !== 'c') return;
  const ctrl = e.ctrlKey || modifiers.has('Ctrl');
  const shift = e.shiftKey || modifiers.has('Shift');
  if (!ctrl && !(e.metaKey && outputSelection())) return;
  const draft = $('draft');
  if (!shift && !modifiers.size) {
    if (e.target === draft && draft.selectionStart !== draft.selectionEnd) return;
    const sel = window.getSelection();
    if (!sel.isCollapsed && !$('stage').contains(sel.anchorNode)) return;
  }
  e.preventDefault();
  e.stopPropagation();
  cShortcut(shift);
}

// =====================================================================
// Native-Feel Inertial Touch Scroll Engine (Normal + Alt-Screen / Mouse)
// =====================================================================
function isAltScreen() {
  if (!term) return false;
  return term.buffer.active.type === 'alternate' || term.buffer.active === term.buffer.alternate;
}

function activeMouseMode() {
  return term?.modes?.mouseTrackingMode || 'none';
}

function cellCoordsAt(clientX, clientY) {
  const screen = $('terminal')?.querySelector('.xterm-screen');
  if (!screen || !term) return { col: 1, row: 1, cellH: Math.max(12, font * 1.24) };
  const rect = screen.getBoundingClientRect();
  const cols = Math.max(1, term.cols || 80);
  const rows = Math.max(1, term.rows || 24);
  const cellW = Math.max(4, rect.width / cols);
  const cellH = Math.max(8, rect.height / rows);
  const col = clamp(Math.floor((clientX - rect.left) / cellW) + 1, 1, cols);
  const row = clamp(Math.floor((clientY - rect.top) / cellH) + 1, 1, rows);
  return { col, row, cellH };
}

function encodeMouseEvent(btn, col, row, release, sgr) {
  if (sgr !== false) {
    return '\x1b[<' + btn + ';' + col + ';' + row + (release ? 'm' : 'M');
  }
  const c = clamp(col, 1, 223);
  const r = clamp(row, 1, 223);
  const code = release ? 3 : btn;
  return '\x1b[M' + String.fromCharCode(32 + code, 32 + c, 32 + r);
}

function updateScrollFab() {
  const fab = $('scroll-bottom');
  if (!fab) return;
  if (!term || appMode !== 'terminal' || view !== 'terminal' || !active) {
    fab.hidden = true;
    return;
  }
  const entry = termPool.get(active);
  if (isAltScreen() || activeMouseMode() !== 'none') {
    fab.hidden = !((entry?.altScrollUp || 0) >= 6);
  } else {
    const buf = term.buffer.active;
    fab.hidden = (buf.baseY - buf.viewportY) <= 2;
  }
}

function scrollToLiveBottom() {
  cancelTouchInertia();
  if (!term || !active) return;
  const entry = termPool.get(active);
  const mouseMode = activeMouseMode();
  if (mouseMode !== 'none' && socket && socket.readyState === WebSocket.OPEN && !current()?.read_only) {
    const ticks = clamp((entry?.altScrollUp || 12) + 8, 8, 48);
    const col = Math.max(1, Math.floor((term.cols || 80) / 2));
    const row = Math.max(1, Math.floor((term.rows || 24) / 2));
    const seq = encodeMouseEvent(65, col, row, false, entry?.sgrMouse).repeat(ticks);
    socket.send(wsEncoder.encode(seq));
    if (entry) entry.altScrollUp = 0;
  } else if (isAltScreen() && socket && socket.readyState === WebSocket.OPEN && !current()?.read_only) {
    socket.send(wsEncoder.encode('\x1b[6~'.repeat(4)));
    if (entry) entry.altScrollUp = 0;
  } else {
    term.scrollToBottom();
  }
  if (entry) {
    entry.followBottom = true;
    applyTerminalTransform(entry);
  }
  const tv = $('terminal-view');
  if (tv && !(entry && isWideExternalSession(entry))) {
    tv.scrollTop = tv.scrollHeight;
  }
  updateScrollFab();
}

// Positive deltaLines = scroll DOWN toward newest lines.
// Negative deltaLines = scroll UP into older history.
function scrollTerminalLines(deltaLines, clientX, clientY) {
  if (!term || !deltaLines) return false;
  const count = Math.min(8, Math.abs(deltaLines));
  const dir = deltaLines > 0 ? 1 : -1;
  const entry = termPool.get(active);
  const mouseMode = activeMouseMode();
  const alt = isAltScreen();

  if (mouseMode !== 'none') {
    if (!socket || socket.readyState !== WebSocket.OPEN || current()?.read_only) return false;
    const { col, row } = cellCoordsAt(clientX, clientY);
    const btn = dir < 0 ? 64 : 65;
    const seq = encodeMouseEvent(btn, col, row, false, entry?.sgrMouse).repeat(count);
    socket.send(wsEncoder.encode(seq));
    if (entry) {
      entry.altScrollUp = Math.max(0, (entry.altScrollUp || 0) + (dir < 0 ? count : -count));
    }
    updateScrollFab();
    return true;
  }

  if (alt) {
    if (!socket || socket.readyState !== WebSocket.OPEN || current()?.read_only) return false;
    const appKeys = !!term.modes?.applicationCursorKeysMode;
    const key = dir < 0 ? (appKeys ? '\x1bOA' : '\x1b[A') : (appKeys ? '\x1bOB' : '\x1b[B');
    socket.send(wsEncoder.encode(key.repeat(count)));
    if (entry) {
      entry.altScrollUp = Math.max(0, (entry.altScrollUp || 0) + (dir < 0 ? count : -count));
    }
    updateScrollFab();
    return true;
  }

  const buf = term.buffer.active;
  const before = buf.viewportY;
  term.scrollLines(dir * count);
  updateScrollFab();
  return buf.viewportY !== before;
}

function installTouchScroll() {
  const viewEl = $('terminal-view');
  if (!viewEl) return;

  let mode = 'idle'; // 'idle' | 'pending' | 'vscroll' | 'hscroll' | 'pinch' | 'longpress'
  let startX = 0, startY = 0, lastX = 0, lastY = 0, lastT = 0, startT = 0;
  let accumY = 0, vy = 0, vx = 0;
  let inertiaRaf = 0;
  let pinch = null;
  let longPressTimer = null;

  function clearLongPress() {
    if (longPressTimer) {
      clearTimeout(longPressTimer);
      longPressTimer = null;
    }
  }

  function stopInertia() {
    if (inertiaRaf) {
      cancelAnimationFrame(inertiaRaf);
      inertiaRaf = 0;
    }
  }
  cancelTouchInertia = () => { clearLongPress(); stopInertia(); };

  function stepSize(clientX, clientY) {
    const { cellH } = cellCoordsAt(clientX, clientY);
    return Math.max(10, cellH * 0.88);
  }

  function flushVertical(clientX, clientY) {
    const entry = termPool.get(active);
    if (entry && isWideExternalSession(entry)) {
      const p = panWideTerminal(0, accumY);
      if (Math.abs(p.usedY) > 0.25) {
        accumY -= p.usedY;
        if (Math.abs(accumY) < 1) return true;
      }
    }

    // When soft keyboard makes #terminal-view shorter than #terminal, scroll container first
    // (strictly skipped for wide external sessions which pan exclusively via CSS transform).
    if (!(entry && isWideExternalSession(entry))) {
      const maxOverflow = viewEl.scrollHeight - viewEl.clientHeight;
      if (maxOverflow > 2) {
        const wantDelta = -accumY;
        if ((wantDelta < 0 && viewEl.scrollTop > 0) || (wantDelta > 0 && viewEl.scrollTop < maxOverflow)) {
          const nextTop = clamp(viewEl.scrollTop + wantDelta, 0, maxOverflow);
          const consumed = nextTop - viewEl.scrollTop;
          viewEl.scrollTop = nextTop;
          accumY += consumed;
          if (Math.abs(accumY) < 1) return true;
        }
      }
    }

    const step = stepSize(clientX, clientY);
    const lines = Math.trunc(accumY / step);
    if (!lines) return true;
    accumY -= lines * step;
    return scrollTerminalLines(-lines, clientX, clientY);
  }

  function startHorizontalInertia() {
    stopInertia();
    let prev = performance.now();
    function tick(now) {
      const dt = Math.min(48, Math.max(4, now - prev));
      prev = now;
      vx *= Math.pow(0.92, dt / 16.67);
      if (Math.abs(vx) < 0.04) { inertiaRaf = 0; return; }
      const p = panWideTerminal(vx * dt, 0);
      if (Math.abs(p.usedX) < 0.2) { inertiaRaf = 0; return; }
      inertiaRaf = requestAnimationFrame(tick);
    }
    inertiaRaf = requestAnimationFrame(tick);
  }

  function startInertia(x, y) {
    stopInertia();
    let prev = performance.now();
    function tick(now) {
      const dt = Math.min(48, Math.max(4, now - prev));
      prev = now;
      vy *= Math.pow(0.935, dt / 16.67);
      if (Math.abs(vy) < 0.04) {
        inertiaRaf = 0;
        return;
      }
      accumY += vy * dt;
      const moved = flushVertical(x, y);
      if (!moved && !isAltScreen() && activeMouseMode() === 'none') {
        inertiaRaf = 0;
        return;
      }
      inertiaRaf = requestAnimationFrame(tick);
    }
    inertiaRaf = requestAnimationFrame(tick);
  }

  const touchDist = ts => Math.hypot(ts[1].clientX - ts[0].clientX, ts[1].clientY - ts[0].clientY);
  const scrollOwner = Symbol('terminal-scroll');

  // Capture phase ensures our engine runs cleanly before xterm v6's internal Gesture listener.
  viewEl.addEventListener('touchstart', e => {
    if ($('terminal-view').hidden || !term) return;
    if (window.Fluid?.gesture?.active() && !window.Fluid.gesture.isOwnedBy(scrollOwner)) {
      mode = 'idle';
      return;
    }
    if (typeof navTransition !== 'undefined' && navTransition) {
      mode = 'idle';
      return;
    }
    stopInertia();
    clearLongPress();

    if (e.touches.length === 2) {
      if (window.Fluid?.gesture && !window.Fluid.gesture.claim(scrollOwner)) return;
      mode = 'pinch';
      const entry = termPool.get(active);
      if (entry && isWideExternalSession(entry)) {
        const m = computeWideMetrics(entry);
        pinch = { dist: touchDist(e.touches), wideScale: m ? m.scale : 1 };
      } else {
        pinch = { dist: touchDist(e.touches), font: geometry().pixels };
      }
      e.preventDefault();
      e.stopPropagation();
      return;
    }
    if (e.touches.length !== 1) return;

    const t = e.touches[0];
    // Yield left-edge bezel (<= 28px) cleanly to the iOS interactive back-swipe gesture.
    if (
      typeof isMobileViewport === 'function' && isMobileViewport() &&
      typeof mobileInChat !== 'undefined' && mobileInChat &&
      appMode === 'terminal' && !dialog.open && !drawerOpen &&
      t.clientX <= 28 && !isWideExternalSession(termPool.get(active))
    ) {
      mode = 'idle';
      return;
    }

    mode = 'pending';
    startX = lastX = t.clientX;
    startY = lastY = t.clientY;
    startT = lastT = performance.now();
    accumY = 0;
    vy = 0;
    vx = 0;
    longPressTimer = setTimeout(() => {
      longPressTimer = null;
      if (mode !== 'pending') return;
      mode = 'longpress';
      stopInertia();
      window.Fluid?.gesture?.release(scrollOwner);
      if (prefs('haptics', true)) navigator.vibrate?.(14);
      const { row } = cellCoordsAt(startX, startY);
      if (typeof openCopyOverlay === 'function') openCopyOverlay({ screenRow: row });
    }, 400);
  }, { passive: false, capture: true });

  viewEl.addEventListener('touchmove', e => {
    if (mode === 'longpress') {
      if (e.cancelable) e.preventDefault();
      return;
    }
    if (mode === 'pinch') {
      clearLongPress();
      if (e.touches.length === 2 && pinch) {
        e.preventDefault();
        e.stopPropagation();
        const ratio = touchDist(e.touches) / Math.max(1, pinch.dist);
        const entry = termPool.get(active);
        if (pinch.wideScale && entry && isWideExternalSession(entry)) {
          const m = computeWideMetrics(entry);
          const minS = m ? Math.min(m.fitScale, 0.25) : 0.25;
          entry.customScale = clamp(pinch.wideScale * ratio, minS, 1.8);
          applyTerminalTransform(entry);
        } else if (pinch.font) {
          manualFont(pinch.font * ratio);
        }
      }
      return;
    }
    if (e.touches.length !== 1 || mode === 'idle') return;

    const t = e.touches[0];
    const now = performance.now();
    const dx = t.clientX - lastX;
    const dy = t.clientY - lastY;
    const dt = Math.max(1, now - lastT);
    const totalX = t.clientX - startX;
    const totalY = t.clientY - startY;

    if (mode === 'pending') {
      if (Math.hypot(totalX, totalY) < 7) return;
      clearLongPress();
      if (window.Fluid?.gesture && !window.Fluid.gesture.claim(scrollOwner)) {
        mode = 'idle';
        return;
      }
      const entry = termPool.get(active);
      const wide = entry && isWideExternalSession(entry);
      const wideMetrics = wide ? computeWideMetrics(entry) : null;
      const canPanX = wide ? !!(wideMetrics && wideMetrics.maxPanX > 2) : (viewEl.scrollWidth > viewEl.clientWidth + 2);
      mode = (canPanX && Math.abs(totalX) > Math.abs(totalY) * 1.15) ? 'hscroll' : 'vscroll';
    }

    e.preventDefault();
    e.stopPropagation();

    if (mode === 'hscroll') {
      const entry = termPool.get(active);
      if (entry && isWideExternalSession(entry)) {
        const instVx = dx / dt;
        vx = vx * 0.45 + instVx * 0.55;
        panWideTerminal(dx, 0, true);
      } else {
        viewEl.scrollLeft -= dx;
      }
    } else if (mode === 'vscroll') {
      const instVy = dy / dt;
      vy = vy * 0.45 + instVy * 0.55;
      accumY += dy;
      flushVertical(t.clientX, t.clientY);
    }

    lastX = t.clientX;
    lastY = t.clientY;
    lastT = now;
  }, { passive: false, capture: true });

  function finishTouch(e) {
    clearLongPress();
    if (mode === 'longpress') {
      if (e.touches.length === 0) mode = 'idle';
      if (e.cancelable) e.preventDefault();
      return;
    }
    if (mode === 'pinch') {
      if (e.touches.length < 2) {
        pinch = null;
        mode = 'idle';
        window.Fluid?.gesture?.release(scrollOwner);
      }
      return;
    }
    const prevMode = mode;
    mode = 'idle';
    window.Fluid?.gesture?.release(scrollOwner);

    if (prevMode === 'hscroll') {
      if (e.cancelable) e.preventDefault();
      const entry = termPool.get(active);
      if (entry && isWideExternalSession(entry)) {
        if (Math.abs(entry.overshootX || 0) > 0.5) {
          springBackWideOvershoot(entry);
          return;
        }
        const sinceLast = performance.now() - lastT;
        if (sinceLast < 90 && Math.abs(vx) > 0.14) {
          startHorizontalInertia();
        }
      }
      return;
    }

    if (prevMode === 'vscroll') {
      if (e.cancelable) e.preventDefault();
      const sinceLast = performance.now() - lastT;
      if (sinceLast < 90 && Math.abs(vy) > 0.14) {
        startInertia(lastX, lastY);
      }
      return;
    }

    if (prevMode === 'pending' && e.type === 'touchend') {
      const elapsed = performance.now() - startT;
      if (elapsed < 340 && !e.target.closest('a')) {
        const mouseMode = activeMouseMode();
        if (mouseMode !== 'none' && socket && socket.readyState === WebSocket.OPEN && !current()?.read_only) {
          const entry = termPool.get(active);
          const { col, row } = cellCoordsAt(lastX, lastY);
          const press = encodeMouseEvent(0, col, row, false, entry?.sgrMouse);
          const release = encodeMouseEvent(0, col, row, true, entry?.sgrMouse);
          socket.send(wsEncoder.encode(press + release));
          if (prefs('haptics', true)) navigator.vibrate?.(4);
        }
      }
    }
  }

  viewEl.addEventListener('touchend', finishTouch, { passive: false, capture: true });
  viewEl.addEventListener('touchcancel', finishTouch, { passive: false, capture: true });
}

// =====================================================================
// Key Buttons & Touchpad
// =====================================================================
function keyButton(key, label = key, repeatable = false) {
  const el = document.createElement('button');
  el.type = 'button';
  el.textContent = label;
  el.setAttribute('aria-label', key);

  let pointer = null;
  let timeout = null;
  let repeat = null;
  let x = 0;
  let y = 0;
  let held = false;
  let owner = '';

  function clear() {
    pointer = null;
    clearTimeout(timeout);
    clearInterval(repeat);
    timeout = null;
    repeat = null;
    el.classList.remove('pressed');
  }

  el.onmousedown = e => e.preventDefault();
  el.onpointerdown = e => {
    if (e.pointerType !== 'touch') e.preventDefault();
    if (!e.isPrimary || e.button !== 0 || pointer !== null) return;
    pointer = e.pointerId;
    owner = active;
    x = e.clientX;
    y = e.clientY;
    held = false;
    el.classList.add('pressed');
    if (repeatable) {
      timeout = setTimeout(() => {
        if (owner !== active || document.hidden) { clear(); return; }
        held = true;
        sendKey(key);
        repeat = setInterval(() => {
          if (owner !== active || document.hidden) clear();
          else sendKey(key);
        }, 85);
      }, 320);
    }
  };

  el.onpointermove = e => {
    if (pointer === e.pointerId && Math.hypot(e.clientX - x, e.clientY - y) > 10) clear();
  };

  el.onpointerup = e => {
    if (pointer !== e.pointerId) return;
    if (!held && active === owner) sendKey(key);
    clear();
  };

  el.onpointercancel = el.onlostpointercapture = clear;
  el.onclick = e => {
    // Keyboard / assistive activation (detail === 0).
    if (e.detail === 0) sendKey(key);
  };
  return el;
}

// =====================================================================
// Native Select & Copy Overlay (Phone Long-Press + Desktop Mouse-Mode Bypass)
// =====================================================================
let copyOverlayPickedText = '';
let copyOverlayLastSel = '';
let copyOverlayLastSelAt = 0;

function extractCopyOverlayLines(screenRow = 0) {
  if (!term) return { lines: [], pickedIdx: -1 };
  const buf = term.buffer.active;
  const maxBufRows = 600;
  const startBufRow = Math.max(0, buf.length - maxBufRows);
  const targetBufRow = screenRow > 0
    ? clamp(buf.viewportY + (screenRow - 1), 0, Math.max(0, buf.length - 1))
    : -1;

  const prefix = (startBufRow === 0 && historyLines?.length) ? historyLines.slice(-250) : [];
  const lines = prefix.slice();
  let pickedIdx = -1;
  for (let i = startBufRow; i < buf.length; i++) {
    const line = buf.getLine(i);
    if (!line) continue;
    const text = line.translateToString(true);
    if (line.isWrapped && lines.length > prefix.length) {
      lines[lines.length - 1] += text;
    } else {
      lines.push(text);
    }
    if (i === targetBufRow) pickedIdx = lines.length - 1;
  }
  while (lines.length && !lines[lines.length - 1].trim() && lines.length - 1 > pickedIdx) {
    lines.pop();
  }
  return { lines, pickedIdx };
}

function isCopyOverlayOpen() {
  const ov = $('copy-overlay');
  return !!(ov && !ov.hidden);
}

function currentCopyOverlaySelection() {
  const ov = $('copy-overlay');
  if (ov && !ov.hidden && nativeSelectionIn(ov)) {
    const live = window.getSelection().toString();
    if (live) {
      copyOverlayLastSel = live;
      copyOverlayLastSelAt = performance.now();
      return live;
    }
  }
  // Protect against mobile Chrome/Safari collapsing selection on touchstart before click fires.
  if (copyOverlayLastSel && (performance.now() - copyOverlayLastSelAt) < 700) {
    return copyOverlayLastSel;
  }
  return '';
}

function syncCopyOverlaySelection() {
  const ov = $('copy-overlay');
  if (!ov || ov.hidden) return;
  const sel = nativeSelectionIn(ov) ? window.getSelection().toString() : '';
  if (sel) {
    copyOverlayLastSel = sel;
    copyOverlayLastSelAt = performance.now();
  }
  const primaryBtn = $('copy-overlay-primary');
  const hint = $('copy-overlay-hint');
  if (!primaryBtn || !hint) return;
  if (sel) {
    const n = sel.length;
    primaryBtn.textContent = n > 1 ? `Copy (${n})` : 'Copy';
    hint.textContent = `${n} selected`;
  } else if (copyOverlayPickedText) {
    primaryBtn.textContent = 'Copy Line';
    hint.textContent = 'Select text';
  } else {
    primaryBtn.textContent = 'Copy Screen';
    hint.textContent = 'Select text';
  }
}

function syncTermSelectionFab() {
  const fab = $('sel-copy-fab');
  if (!fab) return;
  if (isCopyOverlayOpen() || !term || appMode !== 'terminal' || view !== 'terminal') {
    fab.hidden = true;
    return;
  }
  const sel = term.getSelection() || '';
  if (!sel) {
    fab.hidden = true;
    return;
  }
  const lbl = $('sel-copy-label');
  if (lbl) lbl.textContent = sel.length > 1 ? `Copy (${sel.length})` : 'Copy';
  fab.hidden = false;
}

function openCopyOverlay(opts = {}) {
  const ov = $('copy-overlay');
  const body = $('copy-overlay-body');
  if (!ov || !body || !term) return;

  const { lines, pickedIdx } = extractCopyOverlayLines(opts.screenRow || 0);
  if (!lines.length) {
    notice('No text on screen');
    return;
  }

  // Dismiss soft keyboard cleanly so full screen is available for text selection.
  if (document.activeElement === $('draft')) $('draft').blur();

  const pre = document.createElement('pre');
  pre.className = 'copy-overlay-pre';
  const frag = document.createDocumentFragment();
  let pickedEl = null;
  for (let i = 0; i < lines.length; i++) {
    const sp = document.createElement('span');
    sp.className = 'copy-line';
    sp.textContent = lines[i] + '\n';
    if (i === pickedIdx) {
      sp.classList.add('is-picked');
      pickedEl = sp;
    }
    frag.append(sp);
  }
  pre.append(frag);
  body.replaceChildren(pre);

  copyOverlayPickedText = (pickedIdx >= 0 && lines[pickedIdx]?.trim()) ? lines[pickedIdx].trim() : '';
  const allBtn = $('copy-overlay-all');
  if (allBtn) allBtn.textContent = copyOverlayPickedText ? 'Screen' : 'All';

  ov.hidden = false;
  $('copy-output')?.setAttribute('aria-pressed', 'true');
  const fab = $('sel-copy-fab');
  if (fab) fab.hidden = true;
  syncCopyOverlaySelection();
  if (typeof armMobileBack === 'function') armMobileBack();

  requestAnimationFrame(() => {
    if (pickedEl) {
      pickedEl.scrollIntoView({ block: 'center', behavior: 'instant' });
      setTimeout(() => pickedEl.classList.remove('is-picked'), 1100);
    } else {
      body.scrollTop = body.scrollHeight;
    }
  });
}

function closeCopyOverlay() {
  const ov = $('copy-overlay');
  if (!ov || ov.hidden) return;
  if (nativeSelectionIn(ov)) window.getSelection()?.removeAllRanges();
  ov.hidden = true;
  copyOverlayPickedText = '';
  copyOverlayLastSel = '';
  copyOverlayLastSelAt = 0;
  $('copy-output')?.setAttribute('aria-pressed', 'false');
}

function installControls() {
  document.addEventListener('keydown', handleCShortcut, true);
  document.addEventListener('keydown', e => {
    if (e.key === 'Escape' && !dialog.open && isCopyOverlayOpen()) {
      e.preventDefault();
      e.stopPropagation();
      closeCopyOverlay();
    }
  }, true);
  document.addEventListener('selectionchange', syncCopyOverlaySelection);
  installTouchScroll();

  $('scroll-bottom').onclick = scrollToLiveBottom;
  $('interrupt').onmousedown = e => e.preventDefault();
  $('interrupt').onclick = interrupt;
  $('copy-output').onmousedown = e => e.preventDefault();
  $('copy-output').ontouchstart = () => { if (isCopyOverlayOpen()) currentCopyOverlaySelection(); };
  $('copy-output').onclick = () => {
    if (isCopyOverlayOpen()) {
      const sel = currentCopyOverlaySelection();
      if (sel) {
        copyText(sel).catch(() => notice('Clipboard permission denied'));
      }
      closeCopyOverlay();
      return;
    }
    const sel = outputSelection();
    if (sel) {
      copyText(sel).catch(() => notice('Clipboard permission denied'));
      term?.clearSelection();
      syncTermSelectionFab();
    } else {
      openCopyOverlay();
    }
  };

  $('copy-overlay-primary').onmousedown = e => e.preventDefault();
  $('copy-overlay-primary').ontouchstart = () => { currentCopyOverlaySelection(); };
  $('copy-overlay-primary').onclick = () => {
    const sel = currentCopyOverlaySelection();
    const text = sel || copyOverlayPickedText || (term ? bufferLines(term, true).join('\n') : '');
    if (!text) { notice('No text to copy'); return; }
    copyText(text).then(() => closeCopyOverlay()).catch(() => notice('Clipboard permission denied'));
  };
  $('copy-overlay-all').onmousedown = e => e.preventDefault();
  $('copy-overlay-all').onclick = () => {
    if (!term) return;
    const text = copyOverlayPickedText
      ? bufferLines(term, true).join('\n')
      : historyLines.concat(bufferLines(term, false)).join('\n');
    if (!text) { notice('No text to copy'); return; }
    copyText(text).then(() => closeCopyOverlay()).catch(() => notice('Clipboard permission denied'));
  };
  $('copy-overlay-close').onclick = closeCopyOverlay;

  $('sel-copy-fab').onmousedown = e => e.preventDefault();
  $('sel-copy-fab').onclick = () => {
    const sel = outputSelection();
    if (!sel) { syncTermSelectionFab(); return; }
    copyText(sel).catch(() => notice('Clipboard permission denied'));
    term?.clearSelection();
    if (nativeSelectionIn($('stage'))) window.getSelection()?.removeAllRanges();
    syncTermSelectionFab();
  };

  $('terminal')?.addEventListener('contextmenu', e => {
    const sel = outputSelection();
    if (!sel) return;
    e.preventDefault();
    copyText(sel).catch(() => notice('Clipboard permission denied'));
    term?.clearSelection();
    if (nativeSelectionIn($('terminal'))) window.getSelection()?.removeAllRanges();
    syncTermSelectionFab();
  });

  const modDefs = [['Ctrl', 'Ctrl'], ['Alt', 'Alt']];
  $('mods').replaceChildren(...modDefs.map(([name, label]) => {
    const el = document.createElement('button');
    el.type = 'button';
    el.dataset.mod = name;
    el.textContent = label;
    el.setAttribute('aria-label', name);
    el.setAttribute('aria-pressed', 'false');
    el.title = name + ' · next key';
    el.onmousedown = e => e.preventDefault();
    el.onclick = () => {
      if (modifiers.has(name)) modifiers.delete(name);
      else modifiers.add(name);
      paintModifiers();
    };
    return el;
  }));

  const quickDefs = [
    ['Esc', 'Esc', false],
    ['↑', '↑', true],
    ['↓', '↓', true],
    ['Tab', 'Tab', false],
    ['⇧Tab', '⇧Tab', false],
    ['←', '←', true],
    ['→', '→', true],
    ['PgUp', 'PgUp', true],
    ['PgDn', 'PgDn', true],
    ['y', 'y', false],
    ['n', 'n', false]
  ];
  $('keys').replaceChildren(...quickDefs.map(([k, lbl, rep]) => keyButton(k, lbl, rep)));

  const padDefs = [
    ['←', '←', true],
    ['↓', '↓', true],
    ['↑', '↑', true],
    ['→', '→', true],
    ['Backspace', '⌫', true],
    ['Enter', '↵', false]
  ];
  $('pad-keys').replaceChildren(...padDefs.map(([k, lbl, rep]) => keyButton(k, lbl, rep)));

  // Optional touchpad surface
  const surface = $('trackpad');
  const glyph = surface.querySelector('.pad-cross');
  let touch = null;
  let tap = null;
  let lastPoint = null;
  let flash = null;

  function cancelTap() { clearTimeout(tap); tap = null; }
  cancelPadTap = () => { cancelTap(); touch = null; };

  function signal(label, x, y) {
    const box = surface.getBoundingClientRect();
    surface.style.setProperty('--x', (x - box.left) + 'px');
    surface.style.setProperty('--y', (y - box.top) + 'px');
    surface.classList.remove('feedback');
    void surface.offsetWidth;
    surface.classList.add('feedback');
    glyph.textContent = label;
    clearTimeout(flash);
    flash = setTimeout(() => { surface.classList.remove('feedback'); glyph.textContent = ''; }, 300);
  }

  surface.onpointerdown = e => {
    e.preventDefault();
    if (!e.isPrimary || e.button !== 0) return;
    touch = { id: e.pointerId, x: e.clientX, y: e.clientY, moved: false, at: performance.now() };
    surface.setPointerCapture(e.pointerId);
  };
  surface.onpointermove = e => {
    if (!touch || touch.id !== e.pointerId) return;
    const dx = e.clientX - touch.x;
    const dy = e.clientY - touch.y;
    if (Math.max(Math.abs(dx), Math.abs(dy)) < 24) return;
    cancelTap();
    touch.moved = true;
    const key = Math.abs(dx) > Math.abs(dy) ? (dx > 0 ? '→' : '←') : (dy > 0 ? '↓' : '↑');
    sendKey(key);
    signal(key, e.clientX, e.clientY);
    touch.x = e.clientX;
    touch.y = e.clientY;
  };
  surface.onpointerup = e => {
    if (!touch || touch.id !== e.pointerId) return;
    e.preventDefault();
    const short = !touch.moved && (performance.now() - touch.at) < 420;
    touch = null;
    if (!short) return;
    if (tap && Math.hypot(e.clientX - lastPoint.x, e.clientY - lastPoint.y) < 28) {
      cancelTap();
      sendKey('Esc');
      signal('Esc', e.clientX, e.clientY);
    } else {
      const owner = active;
      lastPoint = { x: e.clientX, y: e.clientY };
      cancelTap();
      tap = setTimeout(() => {
        tap = null;
        if (owner === active) {
          sendKey('Enter');
          signal('↵', lastPoint.x, lastPoint.y);
        }
      }, 240);
    }
  };
  surface.onpointercancel = () => { touch = null; cancelTap(); };
  surface.onclick = e => { if (e.detail === 0) sendKey('Enter'); };
}
