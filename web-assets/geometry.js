'use strict';

const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));

let widthMode = 0;
let font = 13;
let sizeTimer = null;
let resizeFlight = false;
let sizeDirty = false;
let sizeForcePending = false;
let lastStageW = 0;
let lastStageH = 0;
let cachedStageW = 0;
let cachedStageH = 0;
let stableStageH = 0;

const measureCtx = document.createElement('canvas').getContext('2d');
const cellWidthStore = window.SrvPerf
  ? window.SrvPerf.createCellWidthCache(size => {
      measureCtx.font = size + 'px "JetBrains Mono", ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace';
      return measureCtx.measureText('W').width || size * 0.6;
    })
  : null;
const transformGuard = window.SrvPerf ? window.SrvPerf.createTransformGuard() : null;
let cachedCoarse = matchMedia('(pointer: coarse)').matches;
let cachedMobile = cachedCoarse || window.innerWidth < 900;
let cachedNarrow = window.innerWidth <= 520;
let cachedScreenKey = '';
let cachedScreenW = 0;
let cachedScreenH = 0;

function refreshViewportFlags() {
  cachedCoarse = matchMedia('(pointer: coarse)').matches;
  cachedMobile = cachedCoarse || window.innerWidth < 900;
  cachedNarrow = window.innerWidth <= 520;
}

function isMobileViewport() {
  return cachedMobile;
}

function defaultFontSize() {
  return cachedNarrow ? 11 : 13;
}

function cellWidth(size) {
  if (cellWidthStore) return cellWidthStore.get(size);
  measureCtx.font = size + 'px "JetBrains Mono", ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace';
  return measureCtx.measureText('W').width || size * 0.6;
}

function readStageSize() {
  if (cachedStageW > 0 && cachedStageH > 0) return { w: cachedStageW, h: cachedStageH };
  const stage = $('stage');
  cachedStageW = stage?.clientWidth || window.innerWidth;
  cachedStageH = stage?.clientHeight || window.innerHeight;
  return { w: cachedStageW, h: cachedStageH };
}

function invalidateStageMetrics() {
  cachedStageW = 0;
  cachedStageH = 0;
  cachedScreenKey = '';
  transformGuard?.reset();
}

function geometry() {
  const coarse = cachedCoarse;
  const padX = coarse ? 8 : 16;
  const padY = coarse ? 6 : 16;
  const st = readStageSize();
  const inner = Math.max(1, st.w - padX);
  const rawH = Math.max(1, st.h - padY);

  const kbOpen = !!(window.srvViewport && window.srvViewport.isKeyboardOpen());
  if (!kbOpen && rawH > 120) {
    stableStageH = rawH;
  }
  const effectiveH = (kbOpen && coarse && stableStageH > rawH) ? stableStageH : rawH;

  const cols = widthMode || clamp(Math.floor(inner / cellWidth(font)), 20, 240);
  const pixels = widthMode
    ? clamp(Math.floor((inner / cols / cellWidth(1)) * 100) / 100, 5, 20)
    : font;
  const rowH = Math.max(1, Math.ceil(pixels * 1.24));
  const rows = clamp(Math.floor(effectiveH / rowH), 6, 240);
  return { cols, rows, pixels, inner, viewH: rawH };
}

function isWideExternalSession(entry = termPool.get(active)) {
  if (!entry || !entry.term || !cachedMobile) return false;
  if (widthMode) return false;
  if (entry.externalSize) return true;
  const g = geometry();
  return entry.term.cols > g.cols + 8;
}

function readScreenDims(entry) {
  const t = entry?.term;
  if (!t) return null;
  const fz = t.options.fontSize || font;
  const key = entry.id + ':' + t.cols + 'x' + t.rows + '@' + fz;
  if (key === cachedScreenKey && cachedScreenW > 1 && cachedScreenH > 1) {
    return { screenW: cachedScreenW, screenH: cachedScreenH };
  }
  const screen = $('terminal')?.querySelector('.xterm-screen');
  if (!screen) return null;
  const w = screen.offsetWidth;
  const h = screen.offsetHeight;
  if (w > 1 && h > 1) {
    cachedScreenKey = key;
    cachedScreenW = w;
    cachedScreenH = h;
    return { screenW: w, screenH: h };
  }
  return null;
}

function computeWideMetrics(entry) {
  if (!entry) return null;
  const dims = readScreenDims(entry);
  if (!dims) return null;
  const padX = cachedCoarse ? 8 : 16;
  const padY = cachedCoarse ? 6 : 16;
  const st = readStageSize();
  const viewW = Math.max(1, st.w - padX);
  const viewH = Math.max(1, st.h - padY);
  const { screenW, screenH } = dims;
  const fitScale = Math.min(1, viewW / screenW);
  const readableScale = Math.min(1, Math.max(fitScale, 9.5 / Math.max(5, entry.term.options.fontSize || font)));

  let scale;
  if (entry.customScale && entry.customScale > 0) {
    scale = clamp(entry.customScale, Math.min(fitScale, 0.25), 1.8);
  } else if (entry.wideZoomMode === 'fit') {
    scale = fitScale;
  } else {
    scale = readableScale;
  }

  const contentH = activeContentBottomPx(entry, screenH);
  const maxPanX = Math.max(0, Math.ceil(screenW * scale - viewW));
  const maxPanY = Math.max(0, Math.ceil(contentH * scale - viewH + 8));
  return { viewW, viewH, screenW, screenH, contentH, fitScale, readableScale, scale, maxPanX, maxPanY };
}

function updateWideBar(entry = termPool.get(active)) {
  const bar = $('wide-bar');
  if (!bar) return;
  const show = appMode === 'terminal' && view === 'terminal' && !!active && isWideExternalSession(entry);
  const cols = (show && entry?.term) ? entry.term.cols : 0;
  const rows = (show && entry?.term) ? entry.term.rows : 0;
  const isFit = !!(show && entry && entry.wideZoomMode === 'fit' && !entry.customScale);
  if (transformGuard && !transformGuard.shouldUpdateWideBar(show, cols, rows, isFit)) return;
  bar.hidden = !show;
  if (!show) return;
  $('wide-size').textContent = 'PC ' + cols + '×' + rows;
  const zoomBtn = $('wide-zoom');
  zoomBtn.textContent = isFit ? 'Readable' : 'Fit width';
  zoomBtn.setAttribute('aria-pressed', String(isFit));
}

function activeContentBottomPx(entry, screenH) {
  const t = entry?.term;
  if (!t || !t.rows || screenH <= 0) return screenH;
  const buf = t.buffer?.active;
  if (!buf) return screenH;
  const rows = t.rows;
  let lastActiveRow;
  if (window.SrvPerf) {
    if (!entry._reusableCell && typeof buf.getNullCell === 'function') {
      entry._reusableCell = buf.getNullCell();
    }
    lastActiveRow = window.SrvPerf.scanActiveContentBottomRow(buf, rows, entry._reusableCell);
  } else {
    const atLiveBottom = (buf.baseY - buf.viewportY) <= 1;
    const topRow = typeof buf.viewportY === 'number' ? buf.viewportY : (buf.baseY || 0);
    lastActiveRow = atLiveBottom ? clamp(buf.cursorY || 0, 0, rows - 1) : 0;
    for (let r = rows - 1; r > lastActiveRow; r--) {
      const line = buf.getLine(topRow + r);
      if (line && line.translateToString(true).trim().length > 0) {
        lastActiveRow = r;
        break;
      }
    }
  }
  const rowH = screenH / Math.max(1, rows);
  return Math.min(screenH, Math.ceil((lastActiveRow + 2.0) * rowH));
}

function applyTerminalTransform(entry = termPool.get(active)) {
  const termEl = $('terminal');
  const tv = $('terminal-view');
  if (!termEl || !entry || !entry.term || tv?.hidden) {
    updateWideBar(entry);
    return;
  }
  const wide = isWideExternalSession(entry);
  updateWideBar(entry);

  if (!wide) {
    entry.panX = 0;
    entry.panY = 0;
    const dims = readScreenDims(entry);
    const g = geometry();
    const nextTransform = (dims && widthMode)
      ? 'scaleX(' + Math.min(1, g.inner / dims.screenW) + ')'
      : '';
    if (!transformGuard || transformGuard.shouldApplyTransform(nextTransform)) {
      termEl.style.transform = nextTransform;
    }
    if (tv && dims && dims.screenH > 0) {
      const kbOpen = !!(window.srvViewport && window.srvViewport.isKeyboardOpen());
      const st = readStageSize();
      const maxScroll = Math.max(0, dims.screenH - st.h + 8);
      if (maxScroll <= 0) {
        if (tv.scrollTop !== 0) tv.scrollTop = 0;
      } else if (kbOpen || entry.followBottom !== false) {
        const activeBottom = activeContentBottomPx(entry, dims.screenH);
        const want = clamp(Math.ceil(activeBottom - st.h + 14), 0, maxScroll);
        if (Math.abs(tv.scrollTop - want) > 1) tv.scrollTop = want;
      }
    }
    return;
  }

  // Wide external PC sessions pan strictly via CSS transform; NEVER allow #terminal-view
  // scrollTop/scrollLeft to stack a second offset on top (which pushed content into black void).
  if (tv) {
    if (tv.scrollTop !== 0) tv.scrollTop = 0;
    if (tv.scrollLeft !== 0) tv.scrollLeft = 0;
  }

  const m = computeWideMetrics(entry);
  if (!m) return;
  if (entry.followBottom !== false) {
    entry.panY = m.maxPanY;
  }
  entry.panX = clamp(entry.panX || 0, 0, m.maxPanX);
  entry.overshootX = 0;
  entry.rawOvershootX = 0;
  entry.panY = clamp(entry.panY || 0, 0, m.maxPanY);
  if (!transformGuard || transformGuard.shouldApplyWideNums(entry.panX, entry.panY, m.scale)) {
    termEl.style.transform = `translate3d(${-Math.round(entry.panX)}px, ${-Math.round(entry.panY)}px, 0) scale(${m.scale.toFixed(4)})`;
  }
}

function syncKeyboardTerminalView() {
  const entry = termPool.get(active);
  if (!entry || !entry.term || $('terminal-view')?.hidden) return;
  const kbOpen = !!(window.srvViewport && window.srvViewport.isKeyboardOpen());
  if (kbOpen) {
    if (!(window.visualViewport && window.visualViewport.scale > 1.02) && (window.scrollY || window.scrollX)) {
      window.scrollTo(0, 0);
    }
    entry.followBottom = true;
    // Reset horizontal pan to left margin where TUI prompts live if user was way out in blank cols.
    if (isWideExternalSession(entry)) {
      const m = computeWideMetrics(entry);
      if (m && (entry.panX || 0) > m.viewW * 0.5) {
        const buf = entry.term.buffer?.active;
        const curPx = buf ? (buf.cursorX || 0) * (m.screenW / Math.max(1, entry.term.cols)) * m.scale : 0;
        if (curPx < m.viewW * 0.9) entry.panX = 0;
      }
    }
  }
  applyTerminalTransform(entry);
}

let wideOvershootSpring = null;

function springBackWideOvershoot(entry = termPool.get(active)) {
  if (!entry) return;
  if (wideOvershootSpring) { wideOvershootSpring.cancel(); wideOvershootSpring = null; }
  const start = entry.overshootX || 0;
  entry.rawOvershootX = 0;
  if (Math.abs(start) < 0.5) {
    entry.overshootX = 0;
    applyTerminalTransform(entry);
    return;
  }
  const m = computeWideMetrics(entry);
  if (!m) { entry.overshootX = 0; return; }
  wideOvershootSpring = window.Fluid.spring({
    from: start,
    to: 0,
    response: 0.34,
    damping: 0.94,
    onUpdate(v) {
      entry.overshootX = v;
      const effX = (entry.panX || 0) + v;
      $('terminal').style.transform = `translate3d(${-Math.round(effX)}px, ${-Math.round(entry.panY || 0)}px, 0) scale(${m.scale.toFixed(4)})`;
    },
    onDone() {
      entry.overshootX = 0;
      wideOvershootSpring = null;
      applyTerminalTransform(entry);
    }
  });
}

function panWideTerminal(dx, dy, allowOvershoot = false) {
  const entry = termPool.get(active);
  if (!entry || !isWideExternalSession(entry)) return { usedX: 0, usedY: 0, maxPanX: 0, maxPanY: 0 };
  const m = computeWideMetrics(entry);
  if (!m) return { usedX: 0, usedY: 0, maxPanX: 0, maxPanY: 0 };
  if (wideOvershootSpring) { wideOvershootSpring.cancel(); wideOvershootSpring = null; }

  const prevX = entry.panX || 0;
  const prevY = entry.panY || 0;
  // Drag finger right (+dx) pans viewport left (panX decreases).
  // Track cumulative raw overshoot linearly so rubberband() is never applied recursively.
  const rawX = prevX + (entry.rawOvershootX || 0) - dx;
  const nextX = clamp(rawX, 0, m.maxPanX);
  const nextY = clamp(prevY - dy, 0, m.maxPanY);
  let rawOvershootX = 0;
  let overshootX = 0;
  if (allowOvershoot && window.Fluid) {
    if (rawX < 0) {
      rawOvershootX = rawX;
      overshootX = window.Fluid.rubberband(rawOvershootX, m.viewW, 0.38);
    } else if (rawX > m.maxPanX) {
      rawOvershootX = rawX - m.maxPanX;
      overshootX = window.Fluid.rubberband(rawOvershootX, m.viewW, 0.38);
    }
  }
  entry.panX = nextX;
  entry.rawOvershootX = rawOvershootX;
  entry.overshootX = overshootX;
  entry.panY = nextY;
  entry.followBottom = (m.maxPanY - nextY) <= 4;
  $('terminal').style.transform = `translate3d(${-Math.round(nextX + overshootX)}px, ${-Math.round(nextY)}px, 0) scale(${m.scale.toFixed(4)})`;
  return { usedX: prevX - nextX, usedY: prevY - nextY, maxPanX: m.maxPanX, maxPanY: m.maxPanY };
}

function fitFont() {
  if (!term || $('terminal-view').hidden) return;
  $('terminal-view').classList.toggle('fixed-cols', !!widthMode);
  const entry = termPool.get(active);
  const g = geometry();
  const targetPx = isWideExternalSession(entry) ? font : g.pixels;
  if (term.options.fontSize !== targetPx) {
    term.options.fontSize = targetPx;
  }
  applyTerminalTransform(entry);
}

function scheduleSize(force = false) {
  fitFont();
  const entry = termPool.get(active);
  const mobile = isMobileViewport();

  // Never fight a wider PC client over PTY size unless the user explicitly taps "Fit phone" or changes settings.
  if (mobile && entry && entry.externalSize && force !== 'takeover' && force !== 'explicit') {
    return;
  }

  const stage = $('stage');
  const w = stage?.clientWidth || 0;
  const h = stage?.clientHeight || 0;
  const kbOpen = !!(window.srvViewport && window.srvViewport.isKeyboardOpen());
  const coarse = matchMedia('(pointer: coarse)').matches;

  if (kbOpen && coarse && force !== 'takeover' && force !== 'explicit') {
    syncKeyboardTerminalView();
    return;
  }

  const stageChanged = Math.abs(w - lastStageW) > 4 || Math.abs(h - lastStageH) > 4;
  if (!force && !stageChanged) return;
  if (stageChanged && !kbOpen) {
    lastStageW = w;
    lastStageH = h;
  }
  if (force) sizeForcePending = force;
  clearTimeout(sizeTimer);
  const delay = force ? 80 : (coarse ? 280 : 140);
  sizeTimer = setTimeout(() => sendSize(sizeForcePending), delay);
}

async function sendSize(force = false) {
  sizeForcePending = false;
  const entry = termPool.get(active);
  if (!linkReady || !active || ended() || current()?.read_only || document.hidden || $('terminal-view').hidden) return;

  const mobile = isMobileViewport();
  if (mobile && entry && entry.externalSize && force !== 'takeover' && force !== 'explicit') {
    return;
  }
  if (window.srvViewport?.isKeyboardOpen() && matchMedia('(pointer: coarse)').matches && force !== 'takeover' && force !== 'explicit') {
    return;
  }
  if (resizeFlight) {
    sizeDirty = true;
    if (force) sizeForcePending = force;
    return;
  }
  const { cols, rows } = geometry();
  if (cols === term.cols && rows === term.rows) return;

  if (entry && force === 'takeover') {
    entry.externalSize = false;
    entry.takeoverUntil = Date.now() + 2500;
    entry.customScale = 0;
    entry.wideZoomMode = 'readable';
    entry.panX = 0;
    entry.panY = 0;
  }

  resizeFlight = true;
  const id = active;
  try {
    await api(target('resize', id), { cols, rows }, false, {}, AbortSignal.timeout(5000));
  } catch (e) {
    if (id === active && linkReady && e.status) notice(e.message);
  } finally {
    resizeFlight = false;
    if (sizeDirty) {
      const f = sizeForcePending;
      sizeDirty = false;
      scheduleSize(f);
    }
  }
}

function selectWidth(value) {
  widthMode = [80, 100].includes(value) ? value : 0;
  save('widthMode', widthMode);
  $('width-mode').value = String(widthMode);
  const entry = termPool.get(active);
  if (entry && widthMode) entry.externalSize = false;
  scheduleSize('explicit');
}

function manualFont(value) {
  font = clamp(Math.round(value * 2) / 2, 5, 20);
  save('font', font);
  const entry = termPool.get(active);
  if (entry && isWideExternalSession(entry)) {
    entry.customScale = 0;
    fitFont();
    return;
  }
  selectWidth(0);
}

function fontRow() {
  const row = document.createElement('div');
  const head = document.createElement('div');
  const size = document.createElement('output');
  const label = document.createElement('span');
  const steppers = document.createElement('div');
  const slider = document.createElement('input');
  slider.type = 'range';
  slider.className = 'ui-range';
  slider.min = 5;
  slider.max = 20;
  slider.step = 0.5;
  slider.setAttribute('aria-label', 'Terminal font size');
  row.className = 'setting-row';
  head.className = 'setting-row-head';
  steppers.className = 'setting-steppers';
  label.textContent = 'Font Size';

  function update() {
    const px = widthMode ? geometry().pixels : font;
    size.textContent = px + ' px';
    slider.value = px;
    const pct = clamp(((px - 5) / 15) * 100, 0, 100);
    slider.style.setProperty('--pct', pct.toFixed(1) + '%');
  }

  $('width-mode').onchange = e => {
    selectWidth(Number(e.target.value));
    update();
  };
  const set = value => {
    manualFont(value);
    update();
  };
  slider.oninput = () => set(Number(slider.value));
  update();

  const titleGroup = document.createElement('div');
  titleGroup.className = 'setting-row-title';
  if (typeof ico === 'function') {
    const lead = document.createElement('span');
    lead.className = 'sheet-row-ico';
    lead.append(ico('textSize'));
    titleGroup.append(lead);
  }
  titleGroup.append(label);

  steppers.append(
    button('A−', () => set(Number(slider.value) - 0.5)),
    size,
    button('A+', () => set(Number(slider.value) + 0.5))
  );
  head.append(titleGroup, steppers);
  row.append(head, slider);
  return row;
}

function installGeometry() {
  widthMode = [80, 100].includes(prefs('widthMode', 0)) ? prefs('widthMode', 0) : 0;
  const savedFont = prefs('font', null);
  font = clamp(Number(savedFont ?? defaultFontSize()) || defaultFontSize(), 5, 20);
  $('width-mode').value = String(widthMode);
  window.srvSyncKeyboardView = syncKeyboardTerminalView;
  window.srvInvalidateStageMetrics = invalidateStageMetrics;
  window.addEventListener('resize', () => { refreshViewportFlags(); invalidateStageMetrics(); }, { passive: true });
  new ResizeObserver(entries => {
    const cr = entries && entries[0] && entries[0].contentRect;
    if (cr && cr.width > 0 && cr.height > 0) {
      cachedStageW = Math.round(cr.width);
      cachedStageH = Math.round(cr.height);
    } else {
      cachedStageW = 0;
      cachedStageH = 0;
    }
    transformGuard?.reset();
    scheduleSize(false);
  }).observe($('stage'));

  $('wide-zoom').onclick = () => {
    const entry = termPool.get(active);
    if (!entry) return;
    const currentlyFit = entry.wideZoomMode === 'fit' && !entry.customScale;
    entry.customScale = 0;
    entry.wideZoomMode = currentlyFit ? 'readable' : 'fit';
    entry.panX = 0;
    entry.followBottom = true;
    applyTerminalTransform(entry);
  };

  $('wide-reader').onclick = () => {
    if (typeof openCopyOverlay === 'function') openCopyOverlay();
    else setView('reader');
  };

  $('wide-takeover').onclick = () => {
    const entry = termPool.get(active);
    if (!entry) return;
    entry.externalSize = false;
    entry.customScale = 0;
    entry.wideZoomMode = 'readable';
    entry.panX = 0;
    entry.panY = 0;
    updateWideBar(entry);
    sendSize('takeover');
    notice('Resized session to phone');
  };
}
