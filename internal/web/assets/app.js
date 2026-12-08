'use strict';

const $ = id => document.getElementById(id);
const base = new URL('./', location.href);
const store = name => 'srv:' + base.pathname + ':' + name;
const prefs = (name, fallback) => {
  try { return JSON.parse(localStorage.getItem(store(name))) ?? fallback; }
  catch { return fallback; }
};
const save = (name, value) => localStorage.setItem(store(name), JSON.stringify(value));

const dialog = $('dialog');
const content = $('content');

const TERM_POOL_MAX = 4;
const termPool = new Map();

let sessions = [];
let catalog = null;
let active = '';
let socket = null;
let term = null;
let toastTimer = null;
let wakeLock = null;
let refreshSeq = 0;
let awaitingSession = true;
let appMode = 'terminal'; // 'terminal' | 'grid' | 'files' | 'access'
let board = false;
let boardSignature = '';
let sidebarSignature = '';
let view = prefs('view', 'terminal');
let linkReady = false;
let historyLines = [];
let recentStatus = new Map();
let liveEnded = false;
let sheetKind = '';
let rowSignature = '';
let authReloading = false;
let drawerOpen = false;
let backArmed = false;
let inPopState = false;
let pendingSessionId = '';
let pendingSessionUntil = 0;
let gridPreviewTimer = null;

// Real-time /api/events WebSocket state
let eventsSocket = null;
let eventsConnected = false;
let eventsRetry = null;
let eventsBackoff = 500;

const target = (op, id = active) => 'sessions/' + id + '/' + op;
const current = () => sessions.find(s => s.id === active);
const ended = () => !!(liveEnded || current()?.exited);
const isOwner = () => !!(catalog && (catalog.isAdmin || catalog.canInvite));

const ICONS = {
  plus: ['M12 5v14', 'M5 12h14'],
  close: ['M18 6 6 18', 'M6 6l12 12'],
  edit: ['M12 20h9', 'M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4Z'],
  folder: ['M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z'],
  up: ['M12 19V5', 'M5 12l7-7 7 7'],
  refresh: ['M21 12a9 9 0 1 1-2.64-6.36', 'M21 3v6h-6'],
  download: ['M12 3v12', 'M7 10l5 5 5-5', 'M5 21h14'],
  trash: ['M3 6h18', 'M8 6V4h8v2', 'M19 6l-1 14H6L5 6']
};

function ico(name) {
  const ns = 'http://www.w3.org/2000/svg';
  const s = document.createElementNS(ns, 'svg');
  s.setAttribute('viewBox', '0 0 24 24');
  s.setAttribute('aria-hidden', 'true');
  for (const d of (ICONS[name] || [])) {
    const p = document.createElementNS(ns, 'path');
    p.setAttribute('d', d);
    s.append(p);
  }
  return s;
}

function wsURL(path) {
  const resolved = (path.startsWith('api/') && !path.startsWith('api/panel/'))
    ? apiPrefix() + path.slice(4)
    : path;
  const url = new URL(resolved, base);
  url.protocol = location.protocol === 'https:' ? 'wss:' : 'ws:';
  return url.toString();
}

function notice(message) {
  $('notice').textContent = message;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { $('notice').textContent = ''; }, 3400);
}

function button(text, action) {
  const el = document.createElement('button');
  el.type = 'button';
  el.textContent = text;
  el.onclick = async () => {
    try { await action(); }
    catch (e) { notice(e.message || 'Action failed'); }
  };
  return el;
}

async function apiReq(method, route, body, headers = {}, signal) {
  const options = { method, headers: { ...headers }, signal };
  if (body !== undefined) {
    options.headers['Content-Type'] = 'application/json';
    options.body = JSON.stringify(body);
  }
  const response = await fetch(new URL(apiPrefix() + route, base), options);
  if (response.status === 401) {
    if (!authReloading) { authReloading = true; location.reload(); }
    throw Error('Sign in again');
  }
  if (!response.ok) {
    throw Object.assign(Error((await response.text()).trim() || 'Request unavailable'), { status: response.status });
  }
  if (response.status !== 204) {
    const txt = await response.text();
    return txt ? JSON.parse(txt) : null;
  }
}

async function api(route, body, png = false, headers = {}, signal) {
  const options = body === undefined
    ? {}
    : {
        method: 'POST',
        headers: { 'Content-Type': png ? (body?.type || 'image/png') : 'application/json', ...headers },
        signal,
        body: png ? body : JSON.stringify(body)
      };
  const response = await fetch(new URL(apiPrefix() + route, base), options);
  if (response.status === 401) {
    if (!authReloading) { authReloading = true; location.reload(); }
    throw Error('Sign in again');
  }
  if (!response.ok) {
    throw Object.assign(Error((await response.text()).trim() || 'Session unavailable'), { status: response.status });
  }
  if (response.status !== 204) return response.json();
}

function folderBase(p) {
  if (!p) return '~';
  return p.split('/').filter(Boolean).pop() || p;
}

function agentDisplayName(id) {
  return catalog?.agents?.find(a => a.id === id)?.name || id;
}

function defaultTitle(s) {
  return folderBase(s.dir) + ' · ' + agentDisplayName(s.agent);
}

function title(s) {
  return (s.name && s.name.trim()) ? s.name.trim() : defaultTitle(s);
}

function status(s) {
  return s.exited ? 'Exited' : s.waiting ? 'Waiting' : (Date.now() - s.updated < 4000) ? 'Running' : 'Ready';
}

function uptime(s) {
  const minutes = Math.max(0, Math.floor(((s.exited ? s.updated : Date.now()) - s.started) / 60000));
  const hours = Math.floor(minutes / 60);
  const days = Math.floor(hours / 24);
  return days ? days + 'd ' + (hours % 24) + 'h' : hours ? hours + 'h ' + (minutes % 60) + 'm' : minutes ? minutes + 'm' : '<1m';
}

function dotClass(label) {
  return 'dot ' + (label === 'Waiting' ? 'waiting' : label === 'Running' ? 'busy' : label === 'Ready' ? 'ready' : '');
}

function renameSessionModal(s) {
  if (!s || s.read_only) return;
  const form = document.createElement('form');
  form.className = 'modal-form';

  const input = document.createElement('input');
  input.type = 'text';
  input.maxLength = 80;
  input.placeholder = defaultTitle(s);
  input.value = s.name || '';
  input.autocomplete = 'off';
  input.setAttribute('aria-label', 'Chat name');

  const hint = document.createElement('span');
  hint.className = 'form-hint';
  hint.textContent = 'Synced across mobile, web, and desktop. Leave empty to reset.';

  const sec = document.createElement('div');
  sec.className = 'form-section';
  const lbl = document.createElement('label');
  lbl.className = 'form-label';
  lbl.textContent = 'Chat name';
  sec.append(lbl, input, hint);

  const cancelBtn = button('Cancel', () => dialog.close());
  cancelBtn.className = 'secondary';
  const saveBtn = document.createElement('button');
  saveBtn.type = 'submit';
  saveBtn.className = 'primary';
  saveBtn.textContent = 'Save';

  const actions = document.createElement('div');
  actions.className = 'modal-actions';
  actions.append(cancelBtn, saveBtn);
  form.append(sec, actions);

  form.onsubmit = async e => {
    e.preventDefault();
    saveBtn.disabled = true;
    try {
      const updated = await api(target('name', s.id), { name: input.value.trim() });
      const idx = sessions.findIndex(x => x.id === s.id);
      if (idx >= 0 && updated) sessions[idx] = { ...sessions[idx], ...updated };
      dialog.close();
      renderSidebar();
      if (appMode === 'grid') renderBoard();
      if (appMode === 'access' && isOwner()) renderAccess(true);
      renderStatus();
      notice(updated?.name ? 'Renamed: ' + updated.name : 'Name reset');
    } catch (err) {
      saveBtn.disabled = false;
      notice(err.message || 'Rename failed');
    }
  };

  pane('Rename Chat', [form], 'rename', 'modal');
  requestAnimationFrame(() => { input.focus(); input.select(); });
}

function renderStatus() {
  const s = current();
  const label = s ? status(s) : '';
  $('signal').className = dotClass(label);
  $('session-name').textContent = s
    ? title(s)
    : (appMode === 'access' ? 'Access' : appMode === 'files' ? 'Files' : appMode === 'grid' ? 'Grid' : 'Chats');

  const wb = $('header-worker-badge');
  if (wb) {
    if (s && s.worker && appMode !== 'access') {
      wb.textContent = s.worker;
      wb.hidden = false;
    } else {
      wb.hidden = true;
    }
  }

  const hvs = $('header-view-switch');
  if (hvs) hvs.hidden = appMode !== 'terminal' || !active;

  const badge = $('drawer-badge');
  if (badge) {
    badge.hidden = !sessions.some(x => x.id !== active && x.waiting);
  }

  $('sessions').title = s ? title(s) + ' · ' + label : 'Chats';
  $('sessions').setAttribute('aria-description', label);
  if (dialog.open && sheetKind === 'sessions') fillSessionSheet();
}

function updateSyncIndicator() {
  const el = $('sb-sync');
  if (!el) return;
  el.classList.toggle('live', eventsConnected);
  el.lastElementChild.textContent = eventsConnected ? 'Live' : (navigator.onLine ? 'Syncing' : 'Offline');
}

function applySessions(rawRows) {
  const prevById = new Map(sessions.map(s => [s.id, s]));
  const rows = (Array.isArray(rawRows) ? rawRows : [])
    .filter(session => !session.exited)
    .map(s => (!s.preview && prevById.get(s.id)?.preview) ? { ...s, preview: prevById.get(s.id).preview } : s);

  if (pendingSessionId) {
    if (rows.some(s => s.id === pendingSessionId)) {
      pendingSessionId = '';
    } else if (Date.now() < pendingSessionUntil) {
      const pending = prevById.get(pendingSessionId);
      if (pending) rows.push(pending);
    } else {
      pendingSessionId = '';
    }
  }

  const previous = current();
  const nextStatus = new Map(rows.map(s => [s.id, status(s)]));
  if (prefs('vibrate', false) && rows.some(s => recentStatus.get(s.id) === 'Running' && nextStatus.get(s.id) === 'Ready')) {
    navigator.vibrate?.(45);
  }
  recentStatus = nextStatus;
  sessions = rows;

  const liveIds = new Set(rows.map(s => s.id));
  for (const id of Array.from(termPool.keys())) {
    if (!liveIds.has(id) && id !== active) disposePoolEntry(id);
  }

  if (!awaitingSession && (!active || !liveIds.has(active))) {
    if (active && !liveIds.has(active)) disposePoolEntry(active);
    select(rows.find(s => s.id === prefs('last', ''))?.id || rows[0]?.id || '');
  }

  const cur = current();
  if (previous?.id === active && cur && previous.revision !== cur.revision) select(active, true);
  if (previous?.shell !== cur?.shell) composeState();
  $('composer').hidden = appMode !== 'terminal' || !active || !!cur?.read_only;
  $('empty').hidden = appMode !== 'terminal' || !!active;

  renderSidebar();
  if (typeof renderWorkspaceTabbar === 'function') renderWorkspaceTabbar();
  if (appMode === 'grid') renderBoard();
  if (appMode === 'access' && (isOwner() || panelMode)) renderAccess();
  renderStatus();
  drainQueue();
}

async function refresh() {
  const seq = ++refreshSeq;
  const rows = await api(board ? 'sessions?preview=1' : 'sessions');
  if (seq !== refreshSeq) return;
  applySessions(rows);
}

// =====================================================================
// Real-time /api/events WebSocket
// =====================================================================
function disconnectEvents() {
  clearTimeout(eventsRetry);
  eventsRetry = null;
  eventsConnected = false;
  if (eventsSocket) {
    eventsSocket.onopen = eventsSocket.onmessage = eventsSocket.onclose = eventsSocket.onerror = null;
    eventsSocket.close();
    eventsSocket = null;
  }
  updateSyncIndicator();
}

function connectEvents() {
  if (!navigator.onLine) { disconnectEvents(); return; }
  if (eventsSocket && (eventsSocket.readyState === WebSocket.OPEN || eventsSocket.readyState === WebSocket.CONNECTING)) return;
  clearTimeout(eventsRetry);
  let ws;
  try { ws = new WebSocket(wsURL('api/events?preview=0')); }
  catch { scheduleEventsRetry(); return; }
  eventsSocket = ws;
  ws.onopen = () => {
    if (ws !== eventsSocket) return;
    eventsConnected = true;
    eventsBackoff = 500;
    updateSyncIndicator();
  };
  ws.onmessage = e => {
    if (ws !== eventsSocket) return;
    let msg;
    try { msg = JSON.parse(e.data); } catch { return; }
    if (msg.type === 'sessions' && Array.isArray(msg.sessions)) applySessions(msg.sessions);
    else if (msg.type === 'grants' && Array.isArray(msg.grants) && isOwner()) onGrantsUpdate(msg.grants);
  };
  ws.onclose = () => {
    if (ws !== eventsSocket) return;
    eventsSocket = null;
    eventsConnected = false;
    updateSyncIndicator();
    scheduleEventsRetry();
  };
  ws.onerror = () => ws.close();
}

function scheduleEventsRetry() {
  clearTimeout(eventsRetry);
  if (!navigator.onLine) return;
  const jitter = Math.round(eventsBackoff * (0.85 + Math.random() * 0.3));
  eventsRetry = setTimeout(connectEvents, jitter);
  eventsBackoff = Math.min(10000, eventsBackoff * 2);
}

// =====================================================================
// Mobile Drawer & Browser Back Support
// =====================================================================
function armMobileBack() {
  if (inPopState || backArmed || matchMedia('(min-width: 900px)').matches) return;
  try {
    history.pushState({ srvBack: true }, '');
    backArmed = true;
  } catch {}
}

function setDrawer(open) {
  drawerOpen = !!open && !matchMedia('(min-width: 900px)').matches;
  document.body.classList.toggle('drawer-open', drawerOpen);
  const bd = $('drawer-backdrop');
  if (bd) bd.hidden = !drawerOpen;
  $('drawer-toggle')?.setAttribute('aria-expanded', String(drawerOpen));
  if (drawerOpen) armMobileBack();
}

window.addEventListener('popstate', () => {
  backArmed = false;
  inPopState = true;
  try {
    if (dialog.open) dialog.close();
    else if (drawerOpen) setDrawer(false);
    else if (appMode !== 'terminal') setMode('terminal');
  } finally {
    inPopState = false;
  }
  if (dialog.open || drawerOpen || appMode !== 'terminal') armMobileBack();
});

matchMedia('(min-width: 900px)').addEventListener?.('change', e => {
  if (e.matches && drawerOpen) setDrawer(false);
});

// Swipe left on open drawer to close smoothly.
(() => {
  const sb = $('sidebar');
  if (!sb) return;
  let sx = 0, sy = 0, tracking = false;
  sb.addEventListener('touchstart', e => {
    if (!drawerOpen || e.touches.length !== 1) return;
    sx = e.touches[0].clientX;
    sy = e.touches[0].clientY;
    tracking = true;
  }, { passive: true });
  sb.addEventListener('touchend', e => {
    if (!tracking || !drawerOpen) return;
    tracking = false;
    const t = e.changedTouches[0];
    const dx = t.clientX - sx;
    const dy = t.clientY - sy;
    if (dx < -56 && Math.abs(dx) > Math.abs(dy) * 1.4) setDrawer(false);
  }, { passive: true });
})();

// =====================================================================
// View Modes ('terminal' | 'grid' | 'files' | 'access')
// =====================================================================
function setMode(nextMode) {
  if (nextMode === 'access' && !isOwner() && !panelMode) nextMode = 'terminal';
  setDrawer(false);
  appMode = nextMode;
  board = nextMode === 'grid';
  boardSignature = '';
  clearInterval(gridPreviewTimer);
  gridPreviewTimer = null;

  $('nav-terminal')?.setAttribute('aria-pressed', String(nextMode === 'terminal'));
  $('nav-grid')?.setAttribute('aria-pressed', String(nextMode === 'grid'));
  $('nav-files')?.setAttribute('aria-pressed', String(nextMode === 'files'));
  $('nav-access')?.setAttribute('aria-pressed', String(nextMode === 'access'));
  $('files-toggle')?.setAttribute('aria-pressed', String(nextMode === 'files'));
  $('grid-toggle')?.setAttribute('aria-pressed', String(nextMode === 'grid'));
  $('access-toggle')?.setAttribute('aria-pressed', String(nextMode === 'access'));

  $('stage').hidden = nextMode === 'access' || nextMode === 'files';
  $('files-view').hidden = nextMode !== 'files';
  $('access-view').hidden = nextMode !== 'access';
  $('session-grid').hidden = nextMode !== 'grid';
  $('composer').hidden = nextMode !== 'terminal' || !active || !!current()?.read_only;
  $('empty').hidden = nextMode !== 'terminal' || !!active;

  if (nextMode !== 'terminal') {
    setPad(false);
    if (dialog.open) dialog.close();
    armMobileBack();
  }
  if (nextMode === 'grid') {
    renderBoard();
    refresh().catch(e => notice(e.message));
    gridPreviewTimer = setInterval(() => {
      if (!document.hidden && appMode === 'grid') refresh().catch(() => {});
    }, 3000);
  } else if (nextMode === 'files') {
    if (typeof renderFilesView === 'function') renderFilesView();
  } else if (nextMode === 'access') {
    openAccessView();
  } else {
    setView(view, false);
  }
  updateScrollFab();
  if (typeof updateWideBar === 'function') updateWideBar();
  if (typeof renderWorkspaceTabbar === 'function') renderWorkspaceTabbar();
  renderStatus();
}

function setBoard(on) {
  setMode(on ? 'grid' : 'terminal');
}

function renderBoard() {
  const sig = JSON.stringify(sessions.map(s => [s.id, s.name || '', s.worker || '', s.updated, s.preview, s.waiting, s.shared, uptime(s)]));
  if (sig === boardSignature) return;
  boardSignature = sig;
  const grid = $('session-grid');
  const keep = grid.scrollTop;

  const cards = sessions.map(s => {
    const card = button('', () => { setMode('terminal'); select(s.id); });
    card.className = 'session-card' + (s.waiting ? ' is-waiting' : '');
    card.dataset.id = s.id;

    const head = document.createElement('div');
    head.className = 'session-card-head';
    const dot = document.createElement('i');
    dot.className = dotClass(status(s));
    const name = document.createElement('strong');
    name.textContent = title(s);
    head.append(dot, name);
    if (s.worker) {
      const chip = document.createElement('span');
      chip.className = 'worker-chip';
      chip.textContent = s.worker;
      head.append(chip);
    }

    const meta = document.createElement('small');
    const st = status(s);
    meta.textContent = st + ' · ' + uptime(s) + (s.shared ? ' · Team' : ' · Personal');

    const preview = document.createElement('pre');
    preview.textContent = (s.preview || []).slice(-8).join('\n') || 'Waiting for output…';

    card.append(head, meta, preview);
    return card;
  });

  if (!cards.length) {
    const add = button('New Chat', () => newSession(false));
    add.className = 'primary';
    cards.push(add);
  }
  grid.replaceChildren(...cards);
  grid.scrollTop = keep;
}

$('drawer-toggle').onclick = () => setDrawer(!drawerOpen);
$('drawer-backdrop').onclick = () => setDrawer(false);
$('sb-close').onclick = () => setDrawer(false);
$('files-toggle').onclick = () => setMode(appMode === 'files' ? 'terminal' : 'files');
$('grid-toggle').onclick = () => setMode(appMode === 'grid' ? 'terminal' : 'grid');
$('access-toggle').onclick = () => setMode(appMode === 'access' ? 'terminal' : 'access');
$('nav-terminal').onclick = () => setMode('terminal');
$('nav-grid').onclick = () => setMode('grid');
$('nav-files').onclick = () => setMode('files');
$('nav-access').onclick = () => setMode('access');
$('sb-new-session').onclick = () => { setDrawer(false); newSession(false); };
$('sb-palette').onclick = () => { setDrawer(false); openCommandPalette(); };
$('sb-settings').onclick = () => { setDrawer(false); settings(); };

// =====================================================================
// Sidebar Session Tree
// =====================================================================
function makeSidebarItem(s) {
  const st = status(s);
  const item = button('', () => {
    setDrawer(false);
    if (appMode !== 'terminal') setMode('terminal');
    select(s.id);
  });
  item.className = 'sb-item';
  item.dataset.id = s.id;
  item.setAttribute('aria-current', String(s.id === active));

  const dot = document.createElement('i');
  dot.className = dotClass(st);

  const body = document.createElement('div');
  body.className = 'sb-item-body';
  const dirBase = folderBase(s.dir);
  const aName = agentDisplayName(s.agent);
  const custom = s.name ? s.name.trim() : '';

  const nameEl = document.createElement('span');
  nameEl.className = 'sb-item-title';
  nameEl.textContent = custom || dirBase;
  const subEl = document.createElement('span');
  subEl.className = 'sb-item-sub';
  subEl.textContent = (custom ? dirBase + ' · ' : '') + aName + (s.shared ? ' · team' : '');
  body.append(nameEl, subEl);

  const meta = document.createElement('div');
  meta.className = 'sb-item-meta';
  if (s.waiting) {
    const w = document.createElement('span');
    w.className = 'sb-wait-pill';
    w.textContent = 'Wait';
    meta.append(w);
  }
  const up = document.createElement('span');
  up.textContent = uptime(s);
  meta.append(up);

  if (!s.read_only) {
    const actRow = document.createElement('div');
    actRow.className = 'sb-item-actions';

    const ren = document.createElement('span');
    ren.className = 'sb-item-act';
    ren.setAttribute('role', 'button');
    ren.setAttribute('aria-label', 'Rename ' + title(s));
    ren.title = 'Rename';
    ren.append(ico('edit'));
    ren.onclick = e => { e.stopPropagation(); setDrawer(false); renameSessionModal(s); };

    const cls = document.createElement('span');
    cls.className = 'sb-item-act danger';
    cls.setAttribute('role', 'button');
    cls.setAttribute('aria-label', 'Close ' + title(s));
    cls.title = 'Close';
    cls.append(ico('close'));
    cls.onclick = e => { e.stopPropagation(); setDrawer(false); confirmAction('close', s); };

    actRow.append(ren, cls);
    meta.append(actRow);
  }

  item.append(dot, body, meta);
  return item;
}

function renderSidebar() {
  const container = $('sidebar-sessions');
  if (!container) return;

  const owner = isOwner();
  const sig = JSON.stringify([
    owner,
    active,
    sessions.map(s => [s.id, s.name || '', s.worker || '', s.dir, s.agent, status(s), s.waiting, s.shared, uptime(s)]),
    owner ? grants.map(g => [g.id, g.label || '', g.status]) : []
  ]);
  if (sig === sidebarSignature) return;
  sidebarSignature = sig;

  const keepScroll = container.scrollTop;
  const sections = [];

  const mine = owner ? sessions.filter(s => !s.worker) : sessions;
  const mySection = document.createElement('div');
  mySection.className = 'sb-section';
  const myHead = document.createElement('div');
  myHead.className = 'sb-section-head';
  const myTitle = document.createElement('span');
  myTitle.textContent = owner ? 'Personal' : 'My Chats';
  const myCount = document.createElement('span');
  myCount.className = 'sb-section-count';
  myCount.textContent = String(mine.length);
  const myAdd = button('', () => { setDrawer(false); newSession(false); });
  myAdd.className = 'sb-mini-add';
  myAdd.setAttribute('aria-label', 'New personal chat');
  myAdd.title = 'New personal chat';
  myAdd.append(ico('plus'));
  myHead.append(myTitle, myCount, myAdd);
  mySection.append(myHead);

  if (mine.length) {
    for (const s of mine) mySection.append(makeSidebarItem(s));
  } else {
    const hint = document.createElement('div');
    hint.className = 'sb-empty-hint';
    hint.textContent = 'No active chats';
    mySection.append(hint);
  }
  sections.push(mySection);

  if (owner) {
    const byWorker = new Map();
    for (const g of grants) byWorker.set(g.id, []);
    for (const s of sessions) {
      if (!s.worker) continue;
      if (!byWorker.has(s.worker)) byWorker.set(s.worker, []);
      byWorker.get(s.worker).push(s);
    }

    if (byWorker.size > 0 || catalog?.canInvite) {
      const teamSection = document.createElement('div');
      teamSection.className = 'sb-section';
      const teamCount = sessions.filter(s => !!s.worker).length;
      const teamHead = document.createElement('div');
      teamHead.className = 'sb-section-head';
      const tTitle = document.createElement('span');
      tTitle.textContent = 'Team';
      const tCount = document.createElement('span');
      tCount.className = 'sb-section-count';
      tCount.textContent = String(teamCount);
      const tAdd = button('', () => { setDrawer(false); newSession(true); });
      tAdd.className = 'sb-mini-add';
      tAdd.setAttribute('aria-label', 'New team chat');
      tAdd.title = 'New team chat';
      tAdd.append(ico('plus'));
      teamHead.append(tTitle, tCount, tAdd);
      teamSection.append(teamHead);

      if (byWorker.size === 0) {
        const hint = document.createElement('div');
        hint.className = 'sb-empty-hint';
        hint.textContent = 'Add a worker in Access';
        teamSection.append(hint);
      } else {
        for (const [workerId, list] of byWorker.entries()) {
          const g = grantForWorker(workerId);
          const group = document.createElement('div');
          group.className = 'sb-worker-group';
          const wHead = document.createElement('div');
          wHead.className = 'sb-worker-head';
          const stDot = document.createElement('i');
          stDot.className = 'sb-worker-status' + (g ? ' ' + g.status : '');
          const wName = document.createElement('span');
          wName.textContent = g?.label || workerId;
          wHead.append(stDot, wName);
          if (g?.label && g.label !== workerId) {
            const slug = document.createElement('span');
            slug.className = 'sb-worker-slug';
            slug.textContent = workerId;
            wHead.append(slug);
          }
          const wAdd = button('', () => { setDrawer(false); newSession(!g && workerId === 'team' ? true : workerId); });
          wAdd.className = 'sb-mini-add';
          wAdd.setAttribute('aria-label', 'New chat for ' + workerId);
          wAdd.title = 'New chat for ' + (g?.label || workerId);
          wAdd.append(ico('plus'));
          wHead.append(wAdd);
          group.append(wHead);

          if (list.length) {
            for (const s of list) group.append(makeSidebarItem(s));
          } else {
            const empty = document.createElement('div');
            empty.className = 'sb-empty-hint';
            empty.textContent = g?.status === 'paused' ? 'Paused' : 'No active chats';
            group.append(empty);
          }
          teamSection.append(group);
        }
      }
      sections.push(teamSection);
    }
  }

  container.replaceChildren(...sections);
  container.scrollTop = keepScroll;
}

// =====================================================================
// Pooled xterm.Terminal Cache (Instant Switch, 2500-Line Scrollback)
// =====================================================================
function net(text) {
  if (text || !linkReady || ended()) $('latency').hidden = true;
  const inHeader = !!active && !!text && !ended();
  $('network').hidden = !inHeader;
  $('network').textContent = text;
  $('connection').textContent = text;
  $('connection').hidden = !text || inHeader;
}

function disconnectEntry(entry) {
  if (!entry) return;
  entry.linkReady = false;
  entry.waitingNonce = '';
  entry.probe = null;
  clearTimeout(entry.heartbeat);
  clearTimeout(entry.retry);
  entry.heartbeat = null;
  entry.retry = null;
  if (entry.socket) {
    entry.socket.onopen = entry.socket.onmessage = entry.socket.onclose = entry.socket.onerror = null;
    entry.socket.close();
    entry.socket = null;
  }
  if (entry.id === active) {
    linkReady = false;
    socket = null;
    $('latency').hidden = true;
  }
}

function disposePoolEntry(id) {
  const entry = termPool.get(id);
  if (!entry) return;
  disconnectEntry(entry);
  try { entry.term.dispose(); } catch {}
  entry.container.remove();
  termPool.delete(id);
  if (active === id) {
    term = null;
    socket = null;
    linkReady = false;
    historyLines = [];
  }
}

function evictOverflowPool() {
  while (termPool.size > TERM_POOL_MAX) {
    const oldest = Array.from(termPool.keys()).find(k => k !== active);
    if (!oldest) break;
    disposePoolEntry(oldest);
  }
}

function saveActiveScroll(entry) {
  if (!entry || !entry.term) return;
  const buf = entry.term.buffer.active;
  entry.viewportY = buf.viewportY;
  entry.atBottom = (buf.baseY - buf.viewportY) <= 2;
  entry.viewScrollTop = $('terminal-view').scrollTop;
}

function restoreActiveScroll(entry) {
  if (!entry || !entry.term) return;
  requestAnimationFrame(() => {
    if (entry.id !== active) return;
    if (entry.atBottom) entry.term.scrollToBottom();
    else if (typeof entry.viewportY === 'number') entry.term.scrollToLine(entry.viewportY);
    $('terminal-view').scrollTop = entry.viewScrollTop || 0;
    updateScrollFab();
  });
}

function setView(value, remember = true) {
  view = value;
  if (remember) save('view', value);
  $('terminal-view').hidden = appMode !== 'terminal' || !active || value === 'reader';
  $('reader').hidden = appMode !== 'terminal' || !active || value !== 'reader';
  $('mode-terminal').setAttribute('aria-pressed', String(value === 'terminal'));
  $('mode-reader').setAttribute('aria-pressed', String(value === 'reader'));
  $('hdr-mode-terminal')?.setAttribute('aria-pressed', String(value === 'terminal'));
  $('hdr-mode-reader')?.setAttribute('aria-pressed', String(value === 'reader'));
  $('sb-mode-terminal')?.setAttribute('aria-pressed', String(value === 'terminal'));
  $('sb-mode-reader')?.setAttribute('aria-pressed', String(value === 'reader'));
  if (appMode === 'terminal' && active) {
    if (value === 'reader') scheduleReader();
    else scheduleSize(remember);
  }
  updateScrollFab();
  if (typeof applyTerminalTransform === 'function') applyTerminalTransform();
}

$('mode-reader').onclick = () => { setView('reader'); dialog.close(); };
$('mode-terminal').onclick = () => { setView('terminal'); dialog.close(); };
$('hdr-mode-reader').onclick = () => setView('reader');
$('hdr-mode-terminal').onclick = () => setView('terminal');
$('sb-mode-reader').onclick = () => { setDrawer(false); if (appMode !== 'terminal') setMode('terminal'); setView('reader'); };
$('sb-mode-terminal').onclick = () => { setDrawer(false); if (appMode !== 'terminal') setMode('terminal'); setView('terminal'); };

function createPoolEntry(id) {
  const s = sessions.find(x => x.id === id);
  const container = document.createElement('div');
  container.className = 'term-slot';
  container.dataset.session = id;

  const t = new Terminal({
    cols: s?.cols || 80,
    rows: s?.rows || 24,
    fontFamily: '"JetBrains Mono", ui-monospace, "SF Mono", SFMono-Regular, Menlo, Monaco, Consolas, monospace',
    fontSize: font,
    lineHeight: 1.22,
    minimumContrastRatio: 4.5,
    scrollback: 2500,
    theme: {
      background: '#0D0F12',
      foreground: '#E8EDF5',
      cursor: '#60A5FA',
      cursorAccent: '#0D0F12',
      selectionBackground: 'rgba(59, 130, 246, 0.34)',
      black: '#1E2430',
      red: '#F87171',
      green: '#34D399',
      yellow: '#FBBF24',
      blue: '#60A5FA',
      magenta: '#C084FC',
      cyan: '#22D3EE',
      white: '#E2E8F0',
      brightBlack: '#64748B',
      brightRed: '#FCA5A5',
      brightGreen: '#6EE7B7',
      brightYellow: '#FDE047',
      brightBlue: '#93C5FD',
      brightMagenta: '#D8B4FE',
      brightCyan: '#67E8F9',
      brightWhite: '#F8FAFC'
    }
  });

  t.loadAddon(new WebLinksAddon.WebLinksAddon((_, uri) => {
    try {
      const u = new URL(uri);
      if (['http:', 'https:'].includes(u.protocol)) window.open(u.href, '_blank', 'noopener,noreferrer');
    } catch {}
  }));

  const entry = {
    id,
    revision: s?.revision || '',
    term: t,
    container,
    socket: null,
    linkReady: false,
    liveEnded: false,
    waitingNonce: '',
    probeAt: 0,
    heartbeat: null,
    retry: null,
    backoff: 250,
    latencyMs: 0,
    netText: '',
    historyLines: [],
    viewportY: 0,
    atBottom: true,
    viewScrollTop: 0,
    needsReconnect: false,
    sgrMouse: true,
    altScrollUp: 0,
    externalSize: !!(isMobileViewport() && s?.cols && s.cols > geometry().cols + 8),
    wideZoomMode: 'readable',
    customScale: 0,
    panX: 0,
    panY: 0,
    followBottom: true,
    takeoverUntil: 0
  };

  $('terminal').replaceChildren(container);
  t.open(container);
  noAutocorrect(t.textarea);
  if (matchMedia('(pointer: coarse)').matches) t.textarea.inputMode = 'none';

  t.onScroll(() => {
    if (entry.id === active) updateScrollFab();
  });

  t.attachCustomKeyEventHandler(ev => {
    if (ev.type === 'keydown' && ev.key === 'Enter' && !ev.altKey && !ev.metaKey) {
      if (ev.ctrlKey) {
        if (!current()?.read_only && entry.socket?.readyState === WebSocket.OPEN) {
          entry.socket.send(wsEncoder.encode(ev.shiftKey ? '\x1b[13;6u' : '\x1b[13;5u'));
        }
        return false;
      }
      if (ev.shiftKey) {
        if (!current()?.read_only && entry.socket?.readyState === WebSocket.OPEN) {
          entry.socket.send(wsEncoder.encode('\x1b\r'));
        }
        return false;
      }
    }
    return true;
  });

  t.onData(text => {
    if (entry.id !== active) return;
    if (!current()?.read_only && entry.socket?.readyState === WebSocket.OPEN) {
      entry.socket.send(wsEncoder.encode(text));
    }
  });

  termPool.set(id, entry);
  evictOverflowPool();
  return entry;
}

function select(id, force = false) {
  if (id === active && term && !force) return;
  awaitingSession = false;
  cancelPadTap();
  cancelTouchInertia();

  if (active && active !== id) {
    const prev = termPool.get(active);
    if (prev) {
      clearTimeout(prev.heartbeat);
      clearTimeout(prev.retry);
      prev.heartbeat = prev.retry = null;
      if (!prev.liveEnded && (!prev.socket || prev.socket.readyState !== WebSocket.OPEN)) {
        disconnectEntry(prev);
        prev.needsReconnect = true;
      }
      saveActiveScroll(prev);
      $('term-park').append(prev.container);
    }
  }
  if (force && id) disposePoolEntry(id);

  active = id;
  save('last', id);
  resetReader();

  $('empty').hidden = appMode !== 'terminal' || !!id;
  $('composer').hidden = appMode !== 'terminal' || !id || !!current()?.read_only;

  if (!id) {
    term = null;
    socket = null;
    linkReady = false;
    liveEnded = false;
    historyLines = [];
    $('terminal').replaceChildren();
    loadComposer();
    renderStatus();
    renderSidebar();
    net('');
    setView(view, false);
    if (typeof updateWideBar === 'function') updateWideBar();
    return;
  }

  let entry = termPool.get(id);
  const reused = !!entry;
  if (reused) {
    termPool.delete(id);
    termPool.set(id, entry);
    $('terminal').replaceChildren(entry.container);
  } else {
    if (appMode === 'terminal') $('terminal-view').hidden = false;
    entry = createPoolEntry(id);
  }

  term = entry.term;
  socket = entry.socket;
  linkReady = entry.linkReady;
  liveEnded = entry.liveEnded;
  historyLines = entry.historyLines;

  loadComposer();
  renderStatus();
  renderSidebar();
  if (typeof renderWorkspaceTabbar === 'function') renderWorkspaceTabbar();
  net(entry.netText);
  if (entry.linkReady && entry.latencyMs && !ended()) {
    $('latency').firstElementChild.textContent = entry.latencyMs + ' ms';
    $('latency').hidden = false;
  } else {
    $('latency').hidden = true;
  }

  setView(view, false);
  if (reused) {
    fitFont();
    restoreActiveScroll(entry);
    if (!entry.liveEnded && (!entry.socket || entry.socket.readyState === WebSocket.CLOSED || entry.socket.readyState === WebSocket.CLOSING || entry.needsReconnect)) {
      entry.needsReconnect = false;
      connectEntry(entry);
    } else if (entry.linkReady) {
      entry.probe?.();
      drainQueue();
    }
  } else {
    fitFont();
    connectEntry(entry);
  }
}

// Reorder legacy server frames that send ?1000h followed by ?1002l?1003l,
// which causes xterm to reset active mouse protocol to NONE.
const LEGACY_MOUSE_BLOCK = /\x1b\[\?1000([hl])\x1b\[\?1002([hl])\x1b\[\?1003([hl])\x1b\[\?1006([hl])/g;

function normalizeMouseModes(entry, data) {
  if (!data) return data;
  const fixed = data.replace(LEGACY_MOUSE_BLOCK, (_, m0, m2, m3, m6) => {
    const off = [];
    const on = [];
    for (const [code, flag] of [[1000, m0], [1002, m2], [1003, m3], [1006, m6]]) {
      if (flag === 'h') on.push('\x1b[?' + code + 'h');
      else off.push('\x1b[?' + code + 'l');
    }
    entry.mouseEnabled = (m0 === 'h' || m2 === 'h' || m3 === 'h');
    entry.sgrMouse = (m6 === 'h');
    return off.join('') + on.join('');
  });
  const on6 = fixed.lastIndexOf('\x1b[?1006h');
  const off6 = fixed.lastIndexOf('\x1b[?1006l');
  if (on6 > off6) entry.sgrMouse = true;
  else if (off6 > on6) entry.sgrMouse = false;
  return fixed;
}

function writeEntryFrame(entry, f) {
  const payload = normalizeMouseModes(entry, f.data);

  const buf = entry.term.buffer.active;
  const wasNormal = buf.type !== 'alternate' && buf !== entry.term.buffer.alternate;
  const wasAtBottom = (buf.baseY - buf.viewportY) <= 2;
  const keepLine = buf.viewportY;

  const resized = entry.term.cols !== f.cols || entry.term.rows !== f.rows;
  if (resized) {
    entry.term.resize(f.cols, f.rows);
    if (isMobileViewport()) {
      const phoneCols = geometry().cols;
      if (f.cols > phoneCols + 8 && Date.now() > (entry.takeoverUntil || 0)) {
        entry.externalSize = true;
      } else if (f.cols <= phoneCols + 8) {
        entry.externalSize = false;
        entry.customScale = 0;
        entry.panX = 0;
        entry.panY = 0;
      }
    }
    if (entry.id === active) fitFont();
  }
  if (f.snapshot) {
    entry.historyLines = [];
    entry.altScrollUp = 0;
  }
  if (f.history) entry.historyLines = entry.historyLines.concat(f.history).slice(-2500);
  if (entry.id === active) historyLines = entry.historyLines;

  entry.term.write(payload, () => {
    if (wasNormal && !wasAtBottom && !f.snapshot) {
      entry.term.scrollToLine(keepLine);
    }
    if (entry.id === active) {
      if (resized || widthMode || isWideExternalSession(entry)) fitFont();
      if (view === 'reader') scheduleReader();
      updateScrollFab();
    }
  });
  if (f.clipboard && entry.id === active) {
    copyText(f.clipboard).catch(() => {});
  }
}

function connectEntry(entry) {
  if (!entry || !termPool.has(entry.id)) return;
  disconnectEntry(entry);
  entry.netText = 'Reconnecting…';
  if (entry.id === active) net(entry.netText);

  const url = new URL(apiPrefix() + target('stream', entry.id), base);
  url.searchParams.set('v', '2');
  if (matchMedia('(pointer: fine)').matches) {
    url.searchParams.set('fps', '60');
    url.searchParams.set('client', 'desktop');
  }
  url.protocol = location.protocol === 'https:' ? 'wss:' : 'ws:';

  const ws = new WebSocket(url);
  entry.socket = ws;
  if (entry.id === active) socket = ws;

  function timeout(ms) {
    clearTimeout(entry.heartbeat);
    entry.heartbeat = null;
    if (entry.id !== active) return;
    entry.heartbeat = setTimeout(() => {
      const sess = sessions.find(x => x.id === entry.id);
      if (entry.socket === ws && !entry.liveEnded && !sess?.exited && entry.id === active) {
        entry.netText = 'Reconnecting…';
        net(entry.netText);
        connectEntry(entry);
      }
    }, ms);
  }

  function probe() {
    if (entry.id !== active || ws !== entry.socket || ws.readyState !== WebSocket.OPEN) return;
    entry.probeAt = performance.now();
    entry.waitingNonce = crypto.randomUUID();
    ws.send(JSON.stringify({ type: 'ping', text: entry.waitingNonce }));
    timeout(entry.linkReady ? 6000 : 10000);
  }
  entry.probe = probe;

  timeout(10000);
  ws.onopen = () => { if (ws === entry.socket) probe(); };
  ws.onmessage = e => {
    if (ws !== entry.socket || !termPool.has(entry.id)) return;
    const f = JSON.parse(e.data);
    if (f.type === 'ping') { if (entry.id === active && !entry.waitingNonce) probe(); return; }
    if (f.type === 'pong') {
      if (f.text !== entry.waitingNonce) return;
      const wasReady = entry.linkReady;
      entry.waitingNonce = '';
      entry.linkReady = true;
      entry.backoff = 250;
      entry.netText = '';
      entry.latencyMs = Math.max(1, Math.round(performance.now() - entry.probeAt));
      if (entry.id === active) {
        timeout(20000);
        linkReady = true;
        net('');
        if (!ended()) {
          $('latency').firstElementChild.textContent = entry.latencyMs + ' ms';
          $('latency').hidden = false;
        }
        drainQueue();
        if (!wasReady) {
          const curSess = sessions.find(x => x.id === entry.id);
          if (isMobileViewport() && (entry.externalSize || (curSess?.cols && curSess.cols > geometry().cols + 8))) {
            entry.externalSize = true;
            fitFont();
          } else {
            scheduleSize(true);
          }
        }
      }
      return;
    }

    writeEntryFrame(entry, f);

    if (f.exited) {
      clearTimeout(entry.heartbeat);
      entry.linkReady = false;
      entry.liveEnded = true;
      if (entry.id === active) {
        linkReady = false;
        liveEnded = true;
        composeState();
      }
      refresh().catch(() => {});
    }
  };
  ws.onclose = () => {
    if (ws !== entry.socket || !termPool.has(entry.id) || entry.liveEnded) return;
    entry.linkReady = false;
    clearTimeout(entry.heartbeat);
    entry.netText = 'Reconnecting…';
    if (entry.id === active) {
      linkReady = false;
      net(entry.netText);
      entry.retry = setTimeout(() => connectEntry(entry), entry.backoff);
      entry.backoff = Math.min(5000, entry.backoff * 2);
    } else {
      entry.needsReconnect = true;
    }
  };
  ws.onerror = () => ws.close();
}

function resume() {
  if (document.hidden) return;
  connectEvents();
  const entry = termPool.get(active);
  if (entry && !ended()) {
    if (!entry.socket || entry.socket.readyState !== WebSocket.OPEN) connectEntry(entry);
    else if (!entry.waitingNonce) {
      try { entry.probe?.(); } catch { connectEntry(entry); }
    }
  }
  refresh().catch(() => {});
  updateWake();
}

document.addEventListener('visibilitychange', resume);
window.addEventListener('online', () => {
  connectEvents();
  const entry = termPool.get(active);
  if (entry && !ended()) connectEntry(entry);
  refresh().catch(() => {});
});
window.addEventListener('offline', () => {
  disconnectEvents();
  for (const entry of termPool.values()) {
    disconnectEntry(entry);
    if (entry.id === active && !ended()) {
      entry.netText = 'Offline';
      net(entry.netText);
    } else if (!entry.liveEnded) {
      entry.needsReconnect = true;
    }
  }
});

async function updateWake() {
  if (!prefs('wake', false) || document.hidden) {
    await wakeLock?.release().catch(() => {});
    wakeLock = null;
    return;
  }
  if (wakeLock && !wakeLock.released) return;
  try { wakeLock = await navigator.wakeLock.request('screen'); }
  catch { save('wake', false); notice('Screen wake lock unavailable'); }
}

// =====================================================================
// Sheets & Modals
// =====================================================================
function pane(label, items, kind = '', mode = '') {
  $('view-options').hidden = kind !== 'settings';
  sheetKind = kind;
  if (mode) dialog.dataset.mode = mode;
  else delete dialog.dataset.mode;
  $('sheet-title').textContent = label;
  content.replaceChildren(...items);
  content.scrollTop = 0;
  if (!dialog.open) {
    dialog.showModal();
    armMobileBack();
  }
}

function fillSessionSheet() {
  const sig = JSON.stringify(sessions.map(s => [s.id, s.worker || '', s.id === active, title(s), status(s), uptime(s), s.shared, s.read_only]));
  if (sig === rowSignature) return;
  rowSignature = sig;
  const keepScroll = content.scrollTop;

  const items = sessions.map(s => {
    const row = button('', () => {
      if (appMode !== 'terminal') setMode('terminal');
      select(s.id);
      dialog.close();
    });
    row.className = 'session-row';
    row.dataset.id = s.id;
    row.setAttribute('aria-current', String(s.id === active));

    const dot = document.createElement('i');
    dot.className = dotClass(status(s));

    const info = document.createElement('div');
    info.className = 'session-row-info';
    const name = document.createElement('strong');
    name.textContent = (s.worker ? '[' + s.worker + '] ' : '') + title(s);
    const detail = document.createElement('small');
    detail.textContent = s.dir + ' · ' + status(s) + (s.shared ? ' · Team' : '');
    info.append(name, detail);

    const side = document.createElement('div');
    side.className = 'session-row-side';
    const up = document.createElement('span');
    up.className = 'session-row-time';
    up.textContent = uptime(s);
    side.append(up);

    if (!s.read_only) {
      const ren = document.createElement('span');
      ren.className = 'session-row-act';
      ren.setAttribute('role', 'button');
      ren.setAttribute('aria-label', 'Rename ' + title(s));
      ren.append(ico('edit'));
      ren.onclick = e => { e.stopPropagation(); renameSessionModal(s); };

      const cls = document.createElement('span');
      cls.className = 'session-row-act danger';
      cls.setAttribute('role', 'button');
      cls.setAttribute('aria-label', 'Close ' + title(s));
      cls.append(ico('close'));
      cls.onclick = e => { e.stopPropagation(); confirmAction('close', s); };

      side.append(ren, cls);
    }

    row.append(dot, info, side);
    return row;
  });

  const add = button('New Chat', () => newSession(false));
  add.className = 'primary';
  items.push(add);

  content.replaceChildren(...items);
  content.scrollTop = keepScroll;
}

function showSessions() {
  rowSignature = '';
  pane('Chats', [], 'sessions');
  fillSessionSheet();
}
$('sessions').onclick = showSessions;
$('session-name').ondblclick = e => {
  const s = current();
  if (s && !s.read_only) { e.stopPropagation(); renameSessionModal(s); }
};
$('dismiss').onclick = () => dialog.close();
dialog.onclick = e => { if (e.target === dialog) dialog.close(); };

// Swipe down sheet header to close on mobile.
(() => {
  const sheetEl = dialog.querySelector('.sheet');
  const headEl = dialog.querySelector('.sheet-head');
  let dragY = null;
  headEl.onpointerdown = e => {
    if (e.target.closest('button') || !e.isPrimary || dialog.dataset.mode === 'modal') return;
    dragY = e.clientY;
    headEl.setPointerCapture(e.pointerId);
  };
  headEl.onpointermove = e => {
    if (dragY !== null) sheetEl.style.transform = 'translateY(' + Math.max(0, e.clientY - dragY) + 'px)';
  };
  headEl.onpointerup = e => {
    if (dragY !== null && e.clientY - dragY > 56) dialog.close();
    dragY = null;
    sheetEl.style.transform = '';
  };
  headEl.onpointercancel = dialog.onclose = () => {
    dragY = null;
    sheetEl.style.transform = '';
    delete dialog.dataset.mode;
  };
})();

// =====================================================================
// 1-Screen New Chat Sheet (Installed Agents First + Inline Folder Picker)
// =====================================================================
let starting = false;

function launchKey(host, targetVal) {
  return (targetVal && targetVal !== 'personal' ? targetVal + ':' : '') + host;
}

async function startSession(host, dir, agentId, name = '', targetVal = 'personal') {
  if (starting) return;
  starting = true;
  try {
    const { cols, rows } = geometry();
    const q = targetVal === 'team'
      ? 'execution=team'
      : (targetVal && targetVal !== 'personal' ? 'worker=' + encodeURIComponent(targetVal) : '');
    const body = { host, dir, agent: agentId, cols, rows };
    if (name && name.trim()) body.name = name.trim();
    const s = await api(q ? 'sessions?' + q : 'sessions', body);
    const key = launchKey(host, targetVal);
    save('agent:' + key, agentId);
    save('recent:' + key, [dir, ...prefs('recent:' + key, []).filter(p => p !== dir)].slice(0, 8));
    ++refreshSeq;
    pendingSessionId = s.id;
    pendingSessionUntil = Date.now() + 4500;
    sessions.push(s);
    if (appMode !== 'terminal') setMode('terminal');
    select(s.id);
    dialog.close();
    await refresh();
  } finally {
    starting = false;
  }
}

async function newSession(targetOpt = false, presetDir = '') {
  if (!catalog) return;
  let targetVal = 'personal';
  if (typeof targetOpt === 'string' && targetOpt) targetVal = targetOpt;
  else if (targetOpt === true) targetVal = 'team';

  const state = {
    target: targetVal,
    cat: catalog,
    host: 'local',
    agent: '',
    dir: presetDir || '',
    name: '',
    showAllAgents: false,
    browserOpen: false,
    browseTicket: 0,
    loading: false,
    error: ''
  };

  async function loadTargetCatalog() {
    const q = state.target === 'team'
      ? 'execution=team'
      : (state.target !== 'personal' ? 'worker=' + encodeURIComponent(state.target) : '');
    state.cat = q ? await api('catalog?' + q) : catalog;
    const hostList = Object.keys(state.cat.hosts || { local: ['~'] });
    if (!hostList.includes(state.host)) state.host = hostList[0] || 'local';

    const allAgents = state.cat.agents || [];
    const installed = allAgents.filter(a => a.installed !== false);
    const preferred = prefs('agent:' + launchKey(state.host, state.target), '');
    const pool = installed.length ? installed : allAgents;
    if (!state.agent || !allAgents.some(a => a.id === state.agent)) {
      state.agent = pool.find(a => a.id === preferred)?.id || pool[0]?.id || '';
    }

    if (!state.dir) {
      const saved = prefs('recent:' + launchKey(state.host, state.target), []);
      const curDir = (state.target === 'personal' && current() && !current().worker && current().host === state.host)
        ? current().dir
        : '';
      state.dir = curDir || saved[0] || state.cat.hosts?.[state.host]?.[0] || '~';
    }
  }

  try {
    await loadTargetCatalog();
  } catch (e) {
    notice(e.message || 'Failed to load catalog');
    return;
  }

  const form = document.createElement('form');
  form.className = 'nc-form';

  const errBox = document.createElement('div');
  errBox.className = 'form-error';
  errBox.hidden = true;

  const targetSection = document.createElement('div');
  targetSection.className = 'nc-section';
  const hostSection = document.createElement('div');
  hostSection.className = 'nc-section';
  const agentSection = document.createElement('div');
  agentSection.className = 'nc-section';
  const dirSection = document.createElement('div');
  dirSection.className = 'nc-section';
  const browserBox = document.createElement('div');
  browserBox.className = 'nc-browser';
  browserBox.hidden = true;

  const nameInput = document.createElement('input');
  nameInput.type = 'text';
  nameInput.maxLength = 80;
  nameInput.placeholder = 'Optional chat name (e.g. fix-scroll)';
  nameInput.autocomplete = 'off';
  nameInput.setAttribute('aria-label', 'Chat name');
  nameInput.oninput = () => { state.name = nameInput.value; };

  const nameSection = document.createElement('div');
  nameSection.className = 'nc-section';
  const nameLbl = document.createElement('span');
  nameLbl.className = 'nc-label';
  nameLbl.textContent = 'Name (optional)';
  nameSection.append(nameLbl, nameInput);

  const startBtn = document.createElement('button');
  startBtn.type = 'submit';
  startBtn.className = 'primary nc-start-btn';

  function showErr(msg) {
    state.error = msg || '';
    errBox.textContent = state.error;
    errBox.hidden = !state.error;
  }

  function updateStartBtn() {
    const aName = (state.cat.agents || []).find(a => a.id === state.agent)?.name || state.agent || 'Agent';
    const dName = folderBase(state.dir);
    startBtn.disabled = state.loading || !state.agent;
    startBtn.textContent = state.loading ? 'Starting…' : ('Start ' + aName + ' in ' + dName);
  }

  function renderTargetRow() {
    if (!isOwner() || (!catalog?.canInvite && grants.length === 0)) {
      targetSection.hidden = true;
      return;
    }
    targetSection.hidden = false;
    const lbl = document.createElement('span');
    lbl.className = 'nc-label';
    lbl.textContent = 'Workspace';
    const row = document.createElement('div');
    row.className = 'nc-agent-grid';
    const opts = [['personal', 'Personal'], ['team', 'Team'], ...grants.map(g => [g.id, '@' + (g.label || g.id)])];
    for (const [val, label] of opts) {
      const chip = button(label, async () => {
        if (state.target === val) return;
        state.target = val;
        state.dir = '';
        state.browserOpen = false;
        browserBox.hidden = true;
        showErr('');
        await loadTargetCatalog();
        renderAll();
      });
      chip.className = 'nc-chip';
      chip.setAttribute('aria-pressed', String(state.target === val));
      row.append(chip);
    }
    targetSection.replaceChildren(lbl, row);
  }

  function renderHostRow() {
    const hosts = Object.keys(state.cat.hosts || { local: ['~'] });
    if (hosts.length <= 1) {
      hostSection.hidden = true;
      return;
    }
    hostSection.hidden = false;
    const lbl = document.createElement('span');
    lbl.className = 'nc-label';
    lbl.textContent = 'Server';
    const row = document.createElement('div');
    row.className = 'nc-agent-grid';
    for (const h of hosts) {
      const chip = button(h === 'local' ? 'This Server' : h, () => {
        state.host = h;
        state.dir = state.cat.hosts[h]?.[0] || '~';
        renderAll();
      });
      chip.className = 'nc-chip';
      chip.setAttribute('aria-pressed', String(state.host === h));
      row.append(chip);
    }
    hostSection.replaceChildren(lbl, row);
  }

  function renderAgents() {
    const all = state.cat.agents || [];
    const installed = all.filter(a => a.installed !== false);
    const unavailable = all.filter(a => a.installed === false);
    const visible = state.showAllAgents ? all : (installed.length ? installed : all);

    const head = document.createElement('div');
    head.className = 'nc-label-row';
    const lbl = document.createElement('span');
    lbl.className = 'nc-label';
    lbl.textContent = 'Agent';
    head.append(lbl);
    if (unavailable.length && installed.length) {
      const toggle = button(
        state.showAllAgents ? 'Hide unavailable' : ('Show all (' + all.length + ')'),
        () => { state.showAllAgents = !state.showAllAgents; renderAgents(); }
      );
      toggle.className = 'nc-link';
      head.append(toggle);
    }

    const grid = document.createElement('div');
    grid.className = 'nc-agent-grid';
    for (const a of visible) {
      const chip = button(a.name || a.id, () => {
        state.agent = a.id;
        showErr('');
        renderAgents();
        updateStartBtn();
      });
      chip.className = 'nc-chip' + (a.installed === false ? ' is-dim' : '');
      chip.setAttribute('aria-pressed', String(state.agent === a.id));
      grid.append(chip);
    }
    agentSection.replaceChildren(head, grid);
  }

  async function loadFolderBrowser(pathToLoad) {
    const ticket = ++state.browseTicket;
    browserBox.hidden = false;
    browserBox.replaceChildren(Object.assign(document.createElement('div'), { className: 'sb-empty-hint', textContent: 'Loading folders…' }));

    try {
      const params = { host: state.host, path: pathToLoad };
      if (state.target === 'team') params.execution = 'team';
      else if (state.target !== 'personal') params.worker = state.target;
      const res = await api('dirs?' + new URLSearchParams(params));
      if (ticket !== state.browseTicket || !dialog.open) return;

      state.dir = res.path || pathToLoad;
      renderDirSection(false);

      const roots = document.createElement('div');
      roots.className = 'nc-browser-roots';
      const rootChoices = (isOwner() && state.target === 'personal')
        ? ['~', '/root', '/', '/opt', '/srv', '/var/www']
        : (state.cat.hosts?.[state.host]?.length ? state.cat.hosts[state.host] : ['~']);
      for (const r of rootChoices) {
        roots.append(button(r, () => loadFolderBrowser(r)));
      }

      const pathInput = noAutocorrect(document.createElement('input'));
      pathInput.type = 'text';
      pathInput.placeholder = '/path/to/project';
      pathInput.value = state.dir;
      pathInput.setAttribute('aria-label', 'Folder path');
      const go = () => { if (pathInput.value.trim()) loadFolderBrowser(pathInput.value.trim()); };
      pathInput.onkeydown = e => { if (e.key === 'Enter') { e.preventDefault(); go(); } };
      const goBtn = button('Go', go);
      goBtn.className = 'secondary';
      const pathRow = document.createElement('div');
      pathRow.className = 'dir-add-row';
      pathRow.append(pathInput, goBtn);

      const list = document.createElement('div');
      list.className = 'nc-browser-list';

      if (res.missing) {
        const msg = document.createElement('div');
        msg.className = 'sb-empty-hint';
        msg.textContent = 'Folder does not exist: ' + res.path;
        list.append(msg);
        if (res.suggestion) {
          const sug = button('Use ' + res.suggestion, () => loadFolderBrowser(res.suggestion));
          sug.className = 'secondary';
          list.append(sug);
        }
        if (res.can_create) {
          const mk = button('Create folder ' + res.path, async () => {
            mk.disabled = true;
            const q = state.target === 'team'
              ? 'execution=team'
              : (state.target !== 'personal' ? 'worker=' + encodeURIComponent(state.target) : '');
            const created = await api(q ? 'dirs?' + q : 'dirs', { host: state.host, path: res.path });
            notice('Created ' + created.path);
            loadFolderBrowser(created.path);
          });
          mk.className = 'primary';
          list.append(mk);
        }
      } else {
        if (res.parent && res.parent !== res.path) {
          const upBtn = button('', () => loadFolderBrowser(res.parent));
          upBtn.append(ico('up'), document.createTextNode('.. (' + folderBase(res.parent) + ')'));
          list.append(upBtn);
        }
        for (const d of (res.dirs || [])) {
          const full = (res.path === '/' ? '' : res.path.replace(/\/$/, '')) + '/' + d;
          const b = button('', () => loadFolderBrowser(full));
          b.append(ico('folder'), document.createTextNode(d));
          list.append(b);
        }
        if (!res.dirs?.length) {
          const empty = document.createElement('div');
          empty.className = 'sb-empty-hint';
          empty.textContent = 'No subfolders here';
          list.append(empty);
        }
      }

      browserBox.replaceChildren(roots, pathRow, list);
    } catch (e) {
      if (ticket !== state.browseTicket) return;
      browserBox.replaceChildren(Object.assign(document.createElement('div'), { className: 'form-error', textContent: e.message || 'Cannot read folder' }));
    }
  }

  function renderDirSection(syncBrowser = true) {
    const saved = prefs('recent:' + launchKey(state.host, state.target), []);
    const fromSessions = sessions
      .filter(s => s.host === state.host && !s.read_only && (state.target === 'personal' ? !s.worker : s.worker === state.target))
      .slice()
      .reverse()
      .map(s => s.dir);
    const configured = state.cat.hosts?.[state.host] || [];
    const recent = [...new Set([...saved, ...fromSessions, ...configured])].slice(0, 6);

    const head = document.createElement('div');
    head.className = 'nc-label-row';
    const lbl = document.createElement('span');
    lbl.className = 'nc-label';
    lbl.textContent = 'Project folder';
    head.append(lbl);

    const pathBar = document.createElement('div');
    pathBar.className = 'nc-path-bar';
    const pathText = document.createElement('span');
    pathText.className = 'nc-path-text';
    pathText.textContent = state.dir;
    pathText.title = state.dir;

    const browseBtn = button(state.browserOpen ? 'Done' : 'Browse', () => {
      state.browserOpen = !state.browserOpen;
      if (state.browserOpen) loadFolderBrowser(state.dir);
      else browserBox.hidden = true;
      renderDirSection(false);
    });
    browseBtn.className = 'secondary nc-browse-btn';
    pathBar.append(pathText, browseBtn);

    const parts = [head, pathBar];
    if (recent.length) {
      const chips = document.createElement('div');
      chips.className = 'nc-agent-grid';
      for (const dir of recent) {
        const chip = button(folderBase(dir) === '~' ? '~' : folderBase(dir), () => {
          state.dir = dir;
          showErr('');
          renderDirSection(false);
          if (state.browserOpen) loadFolderBrowser(dir);
          updateStartBtn();
        });
        chip.title = dir;
        chip.className = 'nc-chip nc-chip-mono';
        chip.setAttribute('aria-pressed', String(state.dir === dir));
        chips.append(chip);
      }
      parts.push(chips);
    }
    if (syncBrowser && !state.browserOpen) browserBox.hidden = true;
    parts.push(browserBox);
    dirSection.replaceChildren(...parts);
    updateStartBtn();
  }

  function renderAll() {
    renderTargetRow();
    renderHostRow();
    renderAgents();
    renderDirSection();
    updateStartBtn();
  }

  form.onsubmit = async e => {
    e.preventDefault();
    if (!state.agent || state.loading) return;
    showErr('');
    state.loading = true;
    updateStartBtn();
    try {
      await startSession(state.host, state.dir, state.agent, state.name, state.target);
    } catch (err) {
      state.loading = false;
      showErr(err.message || 'Failed to start chat');
      updateStartBtn();
    }
  };

  renderAll();
  form.append(errBox, agentSection, dirSection, targetSection, hostSection, nameSection, startBtn);
  pane('New Chat', [form], 'new-chat');
}

$('first').onclick = $('new-session').onclick = () => newSession(false);

// =====================================================================
// Clipboard & Actions Sheet
// =====================================================================
async function copyText(text) {
  if (navigator.clipboard?.writeText) {
    await navigator.clipboard.writeText(text);
  } else {
    const ta = document.createElement('textarea');
    ta.value = text;
    ta.style.position = 'fixed';
    ta.style.opacity = '0';
    document.body.append(ta);
    ta.select();
    document.execCommand('copy');
    ta.remove();
  }
  notice('Copied');
}

function outputSelection() {
  const area = $(view === 'reader' ? 'reader' : 'terminal');
  if (nativeSelectionIn(area)) return window.getSelection().toString();
  return view === 'terminal' ? (term?.getSelection() || '') : '';
}

function copyOutput(selection) {
  clearModifiers();
  const text = selection || (term && bufferLines(term, true).join('\n'));
  if (!text) { notice('No text on screen'); return; }
  copyText(text).catch(() => notice('Clipboard permission denied'));
}

function confirmAction(op, targetSession = current()) {
  const s = targetSession;
  if (!s) return;
  const label = op === 'close' ? 'Close Chat' : op === 'shell' ? 'Drop to Shell' : 'Restart Agent';
  const confirmBtn = button(label, async () => {
    confirmBtn.disabled = true;
    const created = await api(target(op, s.id), {});
    dialog.close();
    if (op === 'close') disposePoolEntry(s.id);
    await refresh();
    if (created && active !== created.id) select(created.id);
  });
  confirmBtn.className = op === 'close' ? 'danger' : 'primary';
  const cancelBtn = button('Cancel', () => dialog.close());
  cancelBtn.className = 'secondary';
  pane(label + ' · ' + title(s), [confirmBtn, cancelBtn]);
}

function settings() {
  const row = fontRow();

  const wake = button('', async () => { save('wake', !prefs('wake', false)); await updateWake(); wakeLabel(); });
  const wakeLabel = () => { wake.textContent = 'Keep screen awake · ' + (prefs('wake', false) ? 'On' : 'Off'); };
  wakeLabel();

  const buzz = button('', () => { save('vibrate', !prefs('vibrate', false)); buzzLabel(); });
  const buzzLabel = () => { buzz.textContent = 'Vibrate when ready · ' + (prefs('vibrate', false) ? 'On' : 'Off'); };
  buzzLabel();

  const items = [row, wake, buzz, button('Quick Prompts…', editSnippets)];

  if (typeof openCommandPalette === 'function') {
    items.unshift(button('Command Palette', () => { dialog.close(); openCommandPalette(); }));
  }
  items.unshift(
    button('Files', () => { dialog.close(); setMode('files'); }),
    button('Session Grid', () => { dialog.close(); setMode('grid'); })
  );
  if (isOwner()) {
    items.unshift(button('Access Control', () => { dialog.close(); setMode('access'); }));
  }
  if (panelMode) {
    items.unshift(button('Switch Server (' + (activeServer || 'local') + ')', () => { dialog.close(); setDrawer(true); }));
  }

  const s = current();
  if (s?.can_share) {
    items.unshift(button(s.shared ? 'Visibility: Shared with team' : 'Visibility: Personal only', () => {
      pane('Chat Visibility', [
        button('Personal only', () => changeVisibility(s.id, false)),
        button('Shared with team' + (s.share_read_only ? ' · read-only' : ''), () => changeVisibility(s.id, true))
      ]);
    }));
  }
  if (s && !s.read_only) {
    items.unshift(button('Rename chat', () => renameSessionModal(s)));
    items.push(button('Redraw screen', async () => { await api(target('redraw'), {}); dialog.close(); }));
    if (!s.shell && !s.exited) items.push(button('Drop to shell', () => confirmAction('shell')));
    items.push(button('Restart agent', () => confirmAction('restart')));
    const closeBtn = button('Close chat', () => confirmAction('close'));
    closeBtn.className = 'danger';
    items.push(closeBtn);
  }
  if (active && term) {
    items.push(button('Copy visible screen', () => { copyText(bufferLines(term, true).join('\n')); dialog.close(); }));
  }

  pane('Actions & Display', items, 'settings');
}

async function changeVisibility(id, shared) {
  await api(target('visibility', id), { shared });
  dialog.close();
  await refresh();
}
$('menu').onclick = settings;

// =====================================================================
// Initialization
// =====================================================================
async function init() {
  $('queue').onclick = showQueue;
  queueLabel();
  installGeometry();
  installControls();
  installComposer();

  if (typeof detectPanelMode === 'function') {
    await detectPanelMode();
  }

  try {
    catalog = await api('catalog');
  } catch (e) {
    if (!panelMode) throw e;
    catalog = { agents: [], hosts: {} };
    notice('Server ' + (activeServer || '') + ': ' + (e.message || 'unreachable'));
  }

  $('new-session').disabled = false;
  $('sb-new-session').disabled = false;

  const owner = isOwner();
  $('nav-access').hidden = !owner && !panelMode;
  $('access-toggle').hidden = !owner && !panelMode;

  try {
    await refresh();
  } catch (e) {
    if (!panelMode) throw e;
  }
  if (owner) fetchGrants().catch(() => {});

  awaitingSession = false;
  if (sessions.length) {
    select(sessions.find(s => s.id === prefs('last', ''))?.id || sessions[0].id);
  } else {
    $('empty').hidden = false;
  }

  document.addEventListener('keydown', e => {
    if (e.key === 'Escape' && drawerOpen) setDrawer(false);
  });

  if (activeServer !== 'local-pc') connectEvents();
  if (typeof startHostStatsPolling === 'function') startHostStatsPolling();

  setInterval(() => {
    if (!document.hidden && !eventsConnected && activeServer !== 'local-pc') {
      refresh().catch(() => {});
      if (appMode === 'access' && isOwner()) fetchGrants().catch(() => {});
    }
  }, 4000);

  setInterval(() => {
    if (document.hidden) return;
    renderStatus();
    renderSidebar();
    if (appMode === 'grid') renderBoard();
  }, 15000);

  updateWake();
  navigator.serviceWorker?.register('sw.js').catch(() => {});
}

init().catch(e => {
  notice(e.message);
  net('Offline');
  setTimeout(() => location.reload(), 4000);
});
