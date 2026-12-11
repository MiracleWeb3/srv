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
let stableStageH = 0;

const measureCtx = document.createElement('canvas').getContext('2d');

function isMobileViewport() {
  return matchMedia('(pointer: coarse)').matches || window.innerWidth < 900;
}

function defaultFontSize() {
  return matchMedia('(max-width: 520px)').matches ? 11 : 13;
}

function cellWidth(size) {
  measureCtx.font = size + 'px "JetBrains Mono", ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace';
  return measureCtx.measureText('W').width || size * 0.6;
}

function geometry() {
  const stage = $('stage');
  const coarse = matchMedia('(pointer: coarse)').matches;
  const padX = coarse ? 8 : 16;
  const padY = coarse ? 6 : 16;
  const inner = Math.max(1, (stage?.clientWidth || window.innerWidth) - padX);
  const rawH = Math.max(1, (stage?.clientHeight || window.innerHeight) - padY);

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
  if (!entry || !entry.term || !isMobileViewport()) return false;
  if (widthMode) return false;
  const g = geometry();
  return entry.externalSize || entry.term.cols > g.cols + 8;
}

function computeWideMetrics(entry) {
  const stage = $('stage');
  const screen = $('terminal')?.querySelector('.xterm-screen');
  if (!entry || !stage || !screen) return null;
  const padX = matchMedia('(pointer: coarse)').matches ? 8 : 16;
  const padY = matchMedia('(pointer: coarse)').matches ? 6 : 16;
  const viewW = Math.max(1, stage.clientWidth - padX);
  const viewH = Math.max(1, stage.clientHeight - padY);
  const screenW = Math.max(1, screen.offsetWidth);
  const screenH = Math.max(1, screen.offsetHeight);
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

  const maxPanX = Math.max(0, Math.ceil(screenW * scale - viewW));
  const maxPanY = Math.max(0, Math.ceil(screenH * scale - viewH));
  return { viewW, viewH, screenW, screenH, fitScale, readableScale, scale, maxPanX, maxPanY };
}

function updateWideBar(entry = termPool.get(active)) {
  const bar = $('wide-bar');
  if (!bar) return;
  const show = appMode === 'terminal' && view === 'terminal' && !!active && isWideExternalSession(entry);
  bar.hidden = !show;
  if (!show || !entry?.term) return;
  $('wide-size').textContent = 'PC ' + entry.term.cols + '×' + entry.term.rows;
  const zoomBtn = $('wide-zoom');
  const isFit = entry.wideZoomMode === 'fit' && !entry.customScale;
  zoomBtn.textContent = isFit ? 'Readable' : 'Fit width';
  zoomBtn.setAttribute('aria-pressed', String(isFit));
}

function applyTerminalTransform(entry = termPool.get(active)) {
  const termEl = $('terminal');
  if (!termEl || !entry || !entry.term || $('terminal-view').hidden) {
    updateWideBar(entry);
    return;
  }
  const wide = isWideExternalSession(entry);
  updateWideBar(entry);

  if (!wide) {
    entry.panX = 0;
    entry.panY = 0;
    const screen = termEl.querySelector('.xterm-screen');
    const width = screen?.offsetWidth;
    const g = geometry();
    termEl.style.transform = (width && widthMode)
      ? 'scaleX(' + Math.min(1, g.inner / width) + ')'
      : '';
    return;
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
  termEl.style.transform = `translate3d(${-Math.round(entry.panX)}px, ${-Math.round(entry.panY)}px, 0) scale(${m.scale.toFixed(4)})`;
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
    if (entry && isWideExternalSession(entry)) {
      entry.followBottom = true;
      applyTerminalTransform(entry);
    }
    const tv = $('terminal-view');
    if (tv) tv.scrollTop = tv.scrollHeight;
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
  new ResizeObserver(() => scheduleSize(false)).observe($('stage'));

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
    setView('reader');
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
