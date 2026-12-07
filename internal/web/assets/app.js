'use strict';

const $ = id => document.getElementById(id), base = new URL('./', location.href);
const store = name => 'srv:' + base.pathname + ':' + name;
const prefs = (name, fallback) => { try { return JSON.parse(localStorage.getItem(store(name))) ?? fallback; } catch { return fallback; } };
const save = (name, value) => localStorage.setItem(store(name), JSON.stringify(value));
const dialog = $('dialog'), content = $('content');

const TERM_POOL_MAX = 4;
const termPool = new Map(); // id -> { id, revision, term, container, socket, linkReady, liveEnded, waitingNonce, probeAt, heartbeat, retry, backoff, latencyMs, netText, historyLines, deferred, deferredSize, needSnapshot, scrollTop, atBottom, viewScrollTop, needsReconnect }

let sessions = [], catalog, active = '', socket = null, term = null, toastTimer, wakeLock, refreshSeq = 0;
let awaitingSession = true;
let appMode = 'terminal'; // 'terminal' | 'grid' | 'files' | 'access'
let board = false, boardSignature = '', sidebarSignature = '', folderRequest = 0;
let launchCatalog, teamLaunch = false, launchWorker = '';
let view = prefs('view', 'terminal'), linkReady = false, historyLines = [];
let recentStatus = new Map();
let liveEnded = false, sheetKind = '', rowSignature = '';
let authReloading = false, drawerOpen = false, backArmed = false, inPopState = false;
let pendingSessionId = '', pendingSessionUntil = 0, gridPreviewTimer = null;

// Real-time /api/events WebSocket state
let eventsSocket = null, eventsConnected = false, eventsRetry = null, eventsBackoff = 500;

const target = (op, id = active) => 'sessions/' + id + '/' + op;
const current = () => sessions.find(s => s.id === active);
const ended = () => !!(liveEnded || current()?.exited);
const isOwner = () => !!(catalog && (catalog.isAdmin || catalog.canInvite));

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
  toastTimer = setTimeout(() => $('notice').textContent = '', 3600);
}

function button(text, action) {
  const el = document.createElement('button');
  el.type = 'button';
  el.textContent = text;
  el.onclick = async () => { try { await action(); } catch (e) { notice(e.message); } };
  return el;
}

async function apiReq(method, route, body, headers = {}, signal) {
  const options = { method, headers: { ...headers }, signal };
  if (body !== undefined) {
    options.headers['Content-Type'] = 'application/json';
    options.body = JSON.stringify(body);
  }
  const response = await fetch(new URL(apiPrefix() + route, base), options);
  if (response.status === 401) { if (!authReloading) { authReloading = true; location.reload(); } throw Error('Sign in again'); }
  if (!response.ok) throw Object.assign(Error((await response.text()).trim() || 'Request unavailable'), { status: response.status });
  if (response.status !== 204) {
    const txt = await response.text();
    return txt ? JSON.parse(txt) : null;
  }
}

async function api(route, body, png = false, headers = {}, signal) {
  const options = body === undefined
    ? {}
    : { method: 'POST', headers: { 'Content-Type': png ? (body?.type || 'image/png') : 'application/json', ...headers }, signal, body: png ? body : JSON.stringify(body) };
  const response = await fetch(new URL(apiPrefix() + route, base), options);
  if (response.status === 401) { if (!authReloading) { authReloading = true; location.reload(); } throw Error('Sign in again'); }
  if (!response.ok) throw Object.assign(Error((await response.text()).trim() || 'Session unavailable'), { status: response.status });
  if (response.status !== 204) return response.json();
}

function defaultTitle(s) {
  return (s.dir.split('/').filter(Boolean).pop() || s.dir) + ' · ' + (catalog?.agents.find(a => a.id === s.agent)?.name || s.agent);
}
function title(s) {
  return (s.name && s.name.trim()) ? s.name.trim() : defaultTitle(s);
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
  input.setAttribute('aria-label', 'Session name');
  const hint = document.createElement('span');
  hint.className = 'form-hint';
  hint.textContent = 'Visible to all connected clients (desktop, web, mobile, TUI). Leave empty to restore the default name.';
  const section = document.createElement('div');
  section.className = 'form-section';
  const lbl = document.createElement('label');
  lbl.className = 'form-label';
  lbl.textContent = 'Instance name';
  section.append(lbl, input, hint);
  const cancelBtn = button('Cancel', () => dialog.close());
  cancelBtn.type = 'button';
  cancelBtn.className = 'secondary';
  const saveBtn = document.createElement('button');
  saveBtn.type = 'submit';
  saveBtn.className = 'primary';
  saveBtn.textContent = 'Save';
  const actions = document.createElement('div');
  actions.className = 'modal-actions';
  actions.append(cancelBtn, saveBtn);
  form.append(section, actions);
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
      notice(updated?.name ? 'Session renamed: ' + updated.name : 'Session name reset');
    } catch (err) {
      saveBtn.disabled = false;
      notice(err.message || 'Failed to rename session');
    }
  };
  pane('Rename Session', [form], 'rename', 'modal');
  requestAnimationFrame(() => { input.focus(); input.select(); });
}
function status(s) {
  return s.exited ? 'Exited' : s.waiting ? 'Waiting' : Date.now() - s.updated < 4000 ? 'Running' : 'Ready';
}
function uptime(s) {
  const minutes = Math.max(0, Math.floor(((s.exited ? s.updated : Date.now()) - s.started) / 60000));
  const hours = Math.floor(minutes / 60), days = Math.floor(hours / 24);
  return days ? days + 'd ' + hours % 24 + 'h' : hours ? hours + 'h ' + minutes % 60 + 'm' : minutes ? minutes + 'm' : '<1m';
}
function dotClass(label) {
  return 'dot ' + (label === 'Waiting' ? 'waiting' : label === 'Running' ? 'busy' : label === 'Ready' ? 'ready' : '');
}

function renderStatus() {
  const s = current(), label = s ? status(s) : '';
  $('signal').className = dotClass(label);
  $('session-name').textContent = s ? title(s) : (appMode === 'access' ? 'Access' : appMode === 'files' ? 'Files' : 'Sessions');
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
  $('sessions').title = s ? title(s) + ' · ' + label : 'Sessions';
  $('sessions').setAttribute('aria-description', label);
  if (dialog.open && sheetKind === 'sessions') fillSessionSheet();
}

function updateSyncIndicator() {
  const el = $('sb-sync');
  if (!el) return;
  el.classList.toggle('live', eventsConnected);
  el.lastElementChild.textContent = eventsConnected ? 'Online · Push' : (navigator.onLine ? 'Fallback Poll' : 'Offline');
}

function applySessions(rawRows) {
  const prevById = new Map(sessions.map(s => [s.id, s]));
  const rows = (Array.isArray(rawRows) ? rawRows : [])
    .filter(session => !session.exited)
    .map(s => {
      if (!s.preview && prevById.get(s.id)?.preview) {
        return { ...s, preview: prevById.get(s.id).preview };
      }
      return s;
    });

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

  // Evict dead/exited sessions from termPool (keep active until switched/removed cleanly)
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
    eventsSocket.onopen = null;
    eventsSocket.onmessage = null;
    eventsSocket.onclose = null;
    eventsSocket.onerror = null;
    eventsSocket.close();
    eventsSocket = null;
  }
  updateSyncIndicator();
}

function connectEvents() {
  if (!navigator.onLine) {
    disconnectEvents();
    return;
  }
  if (eventsSocket && (eventsSocket.readyState === WebSocket.OPEN || eventsSocket.readyState === WebSocket.CONNECTING)) return;
  clearTimeout(eventsRetry);
  let ws;
  try {
    ws = new WebSocket(wsURL('api/events?preview=0'));
  } catch {
    scheduleEventsRetry();
    return;
  }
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
    if (msg.type === 'sessions' && Array.isArray(msg.sessions)) {
      applySessions(msg.sessions);
    } else if (msg.type === 'grants' && Array.isArray(msg.grants) && isOwner()) {
      onGrantsUpdate(msg.grants);
    }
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
// Mobile Navigation Drawer & Browser Back Support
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
    if (dialog.open) {
      dialog.close();
    } else if (drawerOpen) {
      setDrawer(false);
    } else if (appMode !== 'terminal') {
      setMode('terminal');
    }
  } finally {
    inPopState = false;
  }
  if (dialog.open || drawerOpen || appMode !== 'terminal') armMobileBack();
});

matchMedia('(min-width: 900px)').addEventListener?.('change', e => {
  if (e.matches && drawerOpen) setDrawer(false);
});

// =====================================================================
// Unified View Modes ('terminal' | 'grid' | 'files' | 'access')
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
  $('grid-toggle').setAttribute('aria-pressed', String(nextMode === 'grid'));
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
  if (typeof renderWorkspaceTabbar === 'function') renderWorkspaceTabbar();
  renderStatus();
}

function setBoard(on) {
  setMode(on ? 'grid' : 'terminal');
}

function renderBoard() {
  const signature = JSON.stringify(sessions.map(s => [s.id, s.name || '', s.worker || '', s.updated, s.preview, s.waiting, s.shared, uptime(s)]));
  if (signature === boardSignature) return;
  boardSignature = signature;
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
    const state = status(s), mark = s.waiting ? '!' : state === 'Running' ? '●' : state === 'Ready' ? '✓' : '■';
    meta.textContent = mark + ' ' + state + ' · ' + uptime(s) + (s.shared ? ' · Team' : ' · Personal');
    const preview = document.createElement('pre');
    preview.textContent = (s.preview || []).slice(-8).join('\n') || 'Output not available yet';
    card.append(head, meta, preview);
    return card;
  });
  if (!cards.length) cards.push(button('+ New Session', () => newSession(false)));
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
// Desktop & Mobile Drawer Session Tree (Personal + Team grouped by worker)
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
  const dirBase = s.dir.split('/').filter(Boolean).pop() || s.dir;
  const agentName = catalog?.agents.find(a => a.id === s.agent)?.name || s.agent;
  const customName = s.name ? s.name.trim() : '';
  const nameEl = document.createElement('span');
  nameEl.className = 'sb-item-title';
  nameEl.textContent = customName || dirBase;
  const subEl = document.createElement('span');
  subEl.className = 'sb-item-sub';
  subEl.textContent = (customName ? dirBase + ' · ' : '') + agentName + (s.shared ? ' · team' : '');
  body.append(nameEl, subEl);

  const meta = document.createElement('div');
  meta.className = 'sb-item-meta';
  if (!s.read_only) {
    const actRow = document.createElement('div');
    actRow.className = 'sb-item-actions';
    const ren = document.createElement('span');
    ren.className = 'sb-item-rename';
    ren.textContent = '✎';
    ren.title = 'Rename session';
    ren.setAttribute('role', 'button');
    ren.setAttribute('aria-label', 'Rename session');
    ren.onclick = e => { e.stopPropagation(); setDrawer(false); renameSessionModal(s); };
    const cls = document.createElement('span');
    cls.className = 'sb-item-rename sb-item-close';
    cls.textContent = '×';
    cls.title = 'Close session';
    cls.setAttribute('role', 'button');
    cls.setAttribute('aria-label', 'Close session');
    cls.onclick = e => { e.stopPropagation(); setDrawer(false); confirmAction('close', s); };
    actRow.append(ren, cls);
    meta.append(actRow);
  }
  if (s.waiting) {
    const w = document.createElement('span');
    w.className = 'sb-wait-pill';
    w.textContent = 'Waiting';
    meta.append(w);
  }
  const up = document.createElement('span');
  up.textContent = uptime(s);
  meta.append(up);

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

  // Personal sessions (owner's own sessions where !s.worker, or worker's own sessions when non-owner)
  const mine = owner ? sessions.filter(s => !s.worker) : sessions;
  const mySection = document.createElement('div');
  mySection.className = 'sb-section';
  const myHead = document.createElement('div');
  myHead.className = 'sb-section-head';
  const myTitle = document.createElement('span');
  myTitle.textContent = owner ? 'Personal (root)' : 'My Sessions';
  const myCount = document.createElement('span');
  myCount.className = 'sb-section-count';
  myCount.textContent = String(mine.length);
  const myAdd = button('+', () => newSession(false));
  myAdd.className = 'sb-mini-add';
  myAdd.setAttribute('aria-label', 'New personal session');
  myAdd.title = 'New personal session';
  myHead.append(myTitle, myCount, myAdd);
  mySection.append(myHead);

  if (mine.length) {
    for (const s of mine) mySection.append(makeSidebarItem(s));
  } else {
    const hint = document.createElement('div');
    hint.className = 'sb-empty-hint';
    hint.textContent = 'No active sessions';
    mySection.append(hint);
  }
  sections.push(mySection);

  // Team sessions grouped by worker (Owner view)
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
      const teamSessionsCount = sessions.filter(s => !!s.worker).length;
      const teamHead = document.createElement('div');
      teamHead.className = 'sb-section-head';
      const tTitle = document.createElement('span');
      tTitle.textContent = 'Team';
      const tCount = document.createElement('span');
      tCount.className = 'sb-section-count';
      tCount.textContent = String(teamSessionsCount);
      const tAdd = button('+', () => newSession(true));
      tAdd.className = 'sb-mini-add';
      tAdd.setAttribute('aria-label', 'Launch session for team');
      tAdd.title = 'Launch session for team';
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
          const wAdd = button('+', () => newSession(!g && workerId === 'team' ? true : workerId));
          wAdd.className = 'sb-mini-add';
          wAdd.setAttribute('aria-label', 'Launch for ' + workerId);
          wAdd.title = 'Launch session for ' + (g?.label || workerId);
          wHead.append(wAdd);
          group.append(wHead);

          if (list.length) {
            for (const s of list) group.append(makeSidebarItem(s));
          } else {
            const empty = document.createElement('div');
            empty.className = 'sb-empty-hint';
            empty.textContent = g?.status === 'paused' ? 'Paused' : 'No sessions';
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
// Pooled xterm.Terminal Cache (0ms Session Switching, LRU up to 4)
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
    entry.socket.onopen = null;
    entry.socket.onmessage = null;
    entry.socket.onclose = null;
    entry.socket.onerror = null;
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
  if (!entry) return;
  const vp = entry.container.querySelector('.xterm-viewport');
  if (vp) {
    entry.scrollTop = vp.scrollTop;
    entry.atBottom = vp.scrollHeight - vp.clientHeight - vp.scrollTop < 24;
  }
  entry.viewScrollTop = $('terminal-view').scrollTop;
}

function restoreActiveScroll(entry) {
  if (!entry) return;
  requestAnimationFrame(() => {
    if (entry.id !== active) return;
    const vp = entry.container.querySelector('.xterm-viewport');
    if (vp) {
      if (entry.atBottom) {
        entry.term.scrollToBottom();
      } else {
        vp.scrollTop = entry.scrollTop;
      }
    }
    $('terminal-view').scrollTop = entry.viewScrollTop || 0;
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

  // xterm 6 uses its DOM renderer when no canvas/WebGL addon is loaded.
  const t = new Terminal({
    cols: s?.cols || 80,
    rows: s?.rows || 24,
    fontFamily: '"JetBrains Mono", ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace',
    fontSize: font,
    minimumContrastRatio: 4.5,
    scrollback: matchMedia('(pointer:coarse)').matches ? 800 : 2500,
    theme: {
      background: '#1F1F1F',
      foreground: '#F0F2F5',
      brightBlack: '#8D99AE',
      cursor: '#ECEEF2',
      cursorAccent: '#1F1F1F',
      selectionBackground: 'rgba(0, 120, 212, 0.30)'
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
    deferred: [],
    deferredSize: 0,
    needSnapshot: false,
    scrollTop: 0,
    atBottom: true,
    viewScrollTop: 0,
    needsReconnect: false
  };

  $('terminal').replaceChildren(container);
  t.open(container);
  noAutocorrect(t.textarea);
  if (matchMedia('(pointer:coarse)').matches) t.textarea.inputMode = 'none';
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
  clearPress();

  // Park previously active terminal container cleanly (NO dispose, NO reconnect!)
  if (active && active !== id) {
    const prev = termPool.get(active);
    if (prev) {
      clearTimeout(prev.heartbeat);
      clearTimeout(prev.retry);
      prev.heartbeat = null;
      prev.retry = null;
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
    return;
  }

  let entry = termPool.get(id);
  const reused = !!entry;
  if (reused) {
    // Touch LRU order
    termPool.delete(id);
    termPool.set(id, entry);
    $('terminal').replaceChildren(entry.container);
  } else {
    if (appMode === 'terminal') $('terminal-view').hidden = false;
    entry = createPoolEntry(id);
  }

  // Sync globals to active pooled entry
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
    $('latency').lastElementChild.textContent = entry.latencyMs + ' ms';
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

function writeEntryFrame(entry, f) {
  const resized = entry.term.cols !== f.cols || entry.term.rows !== f.rows;
  if (resized) {
    entry.term.resize(f.cols, f.rows);
    if (entry.id === active) fitFont();
  }
  if (f.snapshot) entry.historyLines = [];
  if (f.history) entry.historyLines = entry.historyLines.concat(f.history).slice(-2500);
  if (entry.id === active) historyLines = entry.historyLines;
  entry.term.write(f.data, () => {
    if (entry.id === active) {
      if (resized || widthMode) fitFont();
      if (view === 'reader') scheduleReader();
    }
  });
  if (f.clipboard && entry.id === active) {
    copyText(f.clipboard).catch(() => {});
  }
}

function flushSelection() {
  const entry = termPool.get(active);
  if (!entry || !term || pressOrigin || nativeSelectionIn($('terminal'))) return;
  if (entry.needSnapshot) {
    entry.needSnapshot = false;
    entry.deferred = [];
    entry.deferredSize = 0;
    connectEntry(entry);
  } else if (entry.deferred.length) {
    for (const frame of entry.deferred) writeEntryFrame(entry, frame);
    entry.deferred = [];
    entry.deferredSize = 0;
    scheduleReader();
  }
}

// Touch emulation and some WebViews omit the browser's word-selection gesture.
function selectWordAt(x, y) {
  const rows = $('terminal').querySelector('.xterm-rows');
  if (!rows || nativeSelectionIn(rows)) return false;
  const caret = document.caretPositionFromPoint?.(x, y), range = document.createRange();
  const hit = caret || document.caretRangeFromPoint?.(x, y);
  const node = caret?.offsetNode || hit?.startContainer;
  if (node?.nodeType !== Node.TEXT_NODE || !rows.contains(node)) return false;
  const offset = caret?.offset ?? hit.startOffset;
  const word = Array.from(node.textContent.matchAll(/[^\s]+/gu)).find(m => m.index <= offset && offset <= m.index + m[0].length);
  if (!word) return false;
  range.setStart(node, word.index);
  range.setEnd(node, word.index + word[0].length);
  const selection = window.getSelection();
  selection.removeAllRanges();
  selection.addRange(range);
  return true;
}

let longPress, pressOrigin, selectedByTimer = false;
function clearPress() { clearTimeout(longPress); pressOrigin = null; }
$('terminal').addEventListener('pointerdown', e => {
  if (e.pointerType !== 'touch') return;
  clearPress();
  selectedByTimer = false;
  if (!e.isPrimary) return;
  pressOrigin = { x: e.clientX, y: e.clientY };
  longPress = setTimeout(() => { selectedByTimer = selectWordAt(e.clientX, e.clientY); }, 580);
});
$('terminal').addEventListener('pointermove', e => {
  if (pressOrigin && Math.hypot(e.clientX - pressOrigin.x, e.clientY - pressOrigin.y) > 9) {
    clearPress();
    flushSelection();
  }
});
$('terminal').addEventListener('touchend', e => {
  if (selectedByTimer && e.cancelable) e.preventDefault();
  selectedByTimer = false;
}, { passive: false });
for (const name of ['pointerup', 'pointercancel']) {
  document.addEventListener(name, () => {
    if (!pressOrigin) return;
    clearPress();
    setTimeout(flushSelection, 140);
  });
}
$('terminal').addEventListener('mousedown', e => {
  if (matchMedia('(pointer:coarse)').matches && e.target.closest('.xterm-rows')) e.stopPropagation();
}, true);
document.addEventListener('selectionchange', flushSelection);

function connectEntry(entry) {
  if (!entry || !termPool.has(entry.id)) return;
  disconnectEntry(entry);
  entry.netText = '↻ Reconnecting…';
  if (entry.id === active) net(entry.netText);

  const url = new URL(apiPrefix() + target('stream', entry.id), base);
  url.searchParams.set('v', '2');
  if (matchMedia('(pointer:fine)').matches) {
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
        entry.netText = '↻ Reconnecting…';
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
          $('latency').lastElementChild.textContent = entry.latencyMs + ' ms';
          $('latency').hidden = false;
        }
        drainQueue();
        if (!wasReady) scheduleSize(true);
      }
      return;
    }

    if (entry.id === active && (pressOrigin || nativeSelectionIn($('terminal')))) {
      if (!entry.needSnapshot) {
        entry.deferredSize += f.data.length;
        if (entry.deferredSize <= 1024 * 1024) entry.deferred.push(f);
        else { entry.deferred = []; entry.needSnapshot = true; }
      }
    } else {
      if (entry.id === active) flushSelection();
      if (entry.socket === ws) writeEntryFrame(entry, f);
    }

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
    entry.netText = '↻ Reconnecting…';
    if (entry.id === active) {
      linkReady = false;
      net(entry.netText);
      entry.retry = setTimeout(() => connectEntry(entry), entry.backoff);
      entry.backoff = Math.min(5000, entry.backoff * 2);
    } else {
      // Parked terminal: reconnect lazily on next switch to save sockets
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
    if (!entry.socket || entry.socket.readyState !== WebSocket.OPEN) {
      connectEntry(entry);
    } else if (!entry.waitingNonce) {
      try { entry.probe?.(); }
      catch { connectEntry(entry); }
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
      entry.netText = '↻ Reconnecting…';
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
  catch { save('wake', false); notice('Screen wake lock is unavailable'); }
}

// =====================================================================
// Bottom Sheets & Modals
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
  const signature = JSON.stringify(sessions.map(s => [s.id, s.worker || '', s.id === active, title(s), status(s), uptime(s), s.shared, s.read_only]));
  if (signature === rowSignature) return;
  rowSignature = signature;
  const keepScroll = content.scrollTop;
  const items = sessions.map(s => {
    const row = button('', () => { if (appMode !== 'terminal') setMode('terminal'); select(s.id); dialog.close(); });
    row.className = 'session-row';
    row.dataset.id = s.id;
    row.setAttribute('aria-current', String(s.id === active));
    const dot = document.createElement('i'), label = document.createElement('span'), name = document.createElement('strong');
    const detail = document.createElement('small'), side = document.createElement('div'), tag = document.createElement('small');
    dot.className = dotClass(status(s));
    name.textContent = (s.worker ? '[' + s.worker + '] ' : '') + title(s);
    tag.textContent = status(s) + ' · ' + uptime(s);
    detail.textContent = s.dir + ' · ' + (s.shared ? 'Shared with team' : 'Personal');
    label.append(name, detail);
    side.className = 'session-row-side';
    side.append(tag);
    if (!s.read_only) {
      const btns = document.createElement('div');
      btns.className = 'session-row-actions';
      const ren = document.createElement('span');
      ren.className = 'session-row-act';
      ren.textContent = '✎';
      ren.setAttribute('role', 'button');
      ren.setAttribute('aria-label', 'Rename ' + title(s));
      ren.onclick = e => { e.stopPropagation(); renameSessionModal(s); };
      const cls = document.createElement('span');
      cls.className = 'session-row-act danger';
      cls.textContent = '×';
      cls.setAttribute('role', 'button');
      cls.setAttribute('aria-label', 'Close ' + title(s));
      cls.onclick = e => { e.stopPropagation(); confirmAction('close', s); };
      btns.append(ren, cls);
      side.append(btns);
    }
    row.append(dot, label, side);
    return row;
  });
  const add = button('+ Launch Agent', () => newSession(false));
  add.className = 'primary';
  items.push(add);
  const focused = content.contains(document.activeElement) ? document.activeElement.dataset.id : null;
  content.replaceChildren(...items);
  content.scrollTop = keepScroll;
  if (focused) items.find(b => b.dataset.id === focused)?.focus({ preventScroll: true });
}

function showSessions() { rowSignature = ''; pane('Active Sessions', [], 'sessions'); fillSessionSheet(); }
$('sessions').onclick = showSessions;
$('session-name').ondblclick = e => { const s = current(); if (s && !s.read_only) { e.stopPropagation(); renameSessionModal(s); } };
$('dismiss').onclick = () => dialog.close();
dialog.onclick = e => { if (e.target === dialog) dialog.close(); };

const sheet = dialog.querySelector('.sheet'), head = dialog.querySelector('.sheet-head');
let drag = null;
head.onpointerdown = e => {
  if (e.target.closest('button') || !e.isPrimary || dialog.dataset.mode === 'modal') return;
  drag = e.clientY;
  head.setPointerCapture(e.pointerId);
};
head.onpointermove = e => { if (drag !== null) sheet.style.transform = 'translateY(' + Math.max(0, e.clientY - drag) + 'px)'; };
head.onpointerup = e => { if (drag !== null && e.clientY - drag > 52) dialog.close(); drag = null; sheet.style.transform = ''; };
head.onpointercancel = dialog.onclose = () => { drag = null; sheet.style.transform = ''; delete dialog.dataset.mode; };

// =====================================================================
// Session Launch Flow (Owner personal, Team, or Specific Worker)
// =====================================================================
function launchQuery() {
  if (launchWorker) return 'worker=' + encodeURIComponent(launchWorker);
  if (teamLaunch) return 'execution=team';
  return '';
}

async function newSession(targetOpt = false) {
  if (!catalog) return;
  if (typeof targetOpt === 'string' && targetOpt) {
    launchWorker = targetOpt;
    teamLaunch = false;
  } else {
    launchWorker = '';
    teamLaunch = targetOpt === true;
  }
  const q = launchQuery();
  launchCatalog = q ? await api('catalog?' + q) : catalog;
  const items = Object.keys(launchCatalog.hosts).map(h => button(h === 'local' ? 'This Server' : h, () => pickDir(h)));
  if (isOwner() && !teamLaunch && !launchWorker) {
    items.push(button('Launch for Team', () => newSession(true)));
  }
  const heading = launchWorker
    ? 'Launch for @' + launchWorker
    : teamLaunch ? 'Launch for Team' : '1 · Server';
  pane(heading, items);
}
$('first').onclick = $('new-session').onclick = () => newSession(false);

async function pickDir(host, path = '') {
  if (!path) path = launchCatalog?.hosts?.[host]?.[0] || '~';
  const ticket = ++folderRequest;
  const field = noAutocorrect(document.createElement('input'));
  field.placeholder = '~/projects/my-app';
  field.setAttribute('aria-label', 'Folder path');
  const next = () => { if (field.value.trim()) pickDir(host, field.value.trim()); };
  field.onkeydown = e => { if (e.key === 'Enter') next(); };
  const saved = prefs('recent:' + launchKey(host), []);
  const recent = [...new Set([...saved, ...sessions.filter(s => s.host === host && !s.read_only && !teamLaunch && !launchWorker && !s.worker).slice().reverse().map(s => s.dir)])].slice(0, 8);
  const chips = document.createElement('section');
  chips.className = 'recent-projects';
  if (recent.length) {
    const label = document.createElement('strong');
    label.textContent = 'Recent Projects';
    chips.append(label, ...recent.map(dir => button(dir, () => startWithDefault(host, dir))));
  }
  const folders = document.createElement('section');
  folders.className = 'folder-list';
  const currentPath = document.createElement('strong');
  currentPath.textContent = path;
  const actions = document.createElement('div');
  actions.className = 'folder-actions';
  const open = button('Open Here', () => startWithDefault(host, currentPath.textContent));
  open.className = 'primary';
  actions.append(open, button('Choose Agent', () => pickAgent(host, currentPath.textContent)));
  const manual = document.createElement('details'), summary = document.createElement('summary');
  summary.textContent = 'Go to path';
  manual.append(summary, field, button('Go', next));
  const roots = document.createElement('div');
  roots.className = 'folder-actions';
  const rootChoices = isOwner() && !launchWorker && !teamLaunch
    ? ['/', '~', '/opt', '/var/www']
    : (launchCatalog?.hosts?.[host]?.length ? launchCatalog.hosts[host] : ['~']);
  roots.append(...rootChoices.map(dir => button(dir, () => pickDir(host, dir))));
  pane('2 · Project Folder', [
    chips, roots, currentPath, actions, folders,
    ...(launchCatalog.hosts[host] || []).filter(dir => !recent.includes(dir)).map(dir => button(dir, () => pickAgent(host, dir))),
    manual,
    button('← Servers', () => newSession(launchWorker || teamLaunch))
  ], 'folders');
  try {
    const params = { host, path };
    if (launchWorker) params.worker = launchWorker;
    else if (teamLaunch) params.execution = 'team';
    const result = await api('dirs?' + new URLSearchParams(params));
    if (ticket !== folderRequest || sheetKind !== 'folders' || !dialog.open) return;
    currentPath.textContent = result.path;
    if (result.missing) {
      actions.hidden = true;
      const items = [];
      const info = document.createElement('p');
      info.textContent = 'Folder not found: ' + result.path;
      items.push(info);
      if (result.suggestion) {
        const hint = document.createElement('p');
        hint.textContent = 'Did you mean:';
        const sugBtn = button('▸ ' + result.suggestion, () => pickDir(host, result.suggestion));
        sugBtn.className = 'primary';
        items.push(hint, sugBtn);
      }
      if (result.can_create) {
        const createBtn = button('+ Create Folder', async () => {
          createBtn.disabled = true;
          try {
            const q = launchQuery();
            const created = await api(q ? 'dirs?' + q : 'dirs', { host, path: result.path });
            notice('Created folder: ' + created.path);
            pickDir(host, created.path);
          } catch (err) {
            createBtn.disabled = false;
            notice(err.message || 'Failed to create folder');
          }
        });
        if (!result.suggestion) createBtn.className = 'primary';
        items.push(createBtn);
      }
      folders.replaceChildren(...items);
      return;
    }
    actions.hidden = false;
    folders.replaceChildren(
      ...(result.parent !== result.path ? [button('↑ ' + result.parent, () => pickDir(host, result.parent))] : []),
      ...result.dirs.map(dir => button('▸ ' + dir, () => pickDir(host, result.path.replace(/\/$/, '') + '/' + dir)))
    );
  } catch (e) {
    if (ticket === folderRequest && sheetKind === 'folders' && dialog.open) folders.textContent = e.message;
  }
}

let starting = false;
function launchKey(host) { return (launchWorker ? 'w:' + launchWorker + ':' : teamLaunch ? 'team:' : '') + host; }
async function startSession(host, dir, id, name = '') {
  if (starting) return;
  starting = true;
  try {
    const { cols, rows } = geometry();
    const q = launchQuery();
    const body = { host, dir, agent: id, cols, rows };
    if (name && name.trim()) body.name = name.trim();
    const s = await api(q ? 'sessions?' + q : 'sessions', body);
    const key = launchKey(host);
    save('agent:' + key, id);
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
function startWithDefault(host, dir) {
  const id = prefs('agent:' + launchKey(host), '');
  if (id && launchCatalog.agents.some(a => a.id === id)) return startSession(host, dir, id);
  if (launchCatalog.agents.length) return startSession(host, dir, launchCatalog.agents[0].id);
  notice('No available agents');
}
function pickAgent(host, dir) {
  const nameInput = document.createElement('input');
  nameInput.type = 'text';
  nameInput.maxLength = 80;
  nameInput.placeholder = 'Instance name (optional, e.g. auth-refactor)';
  nameInput.autocomplete = 'off';
  nameInput.setAttribute('aria-label', 'Instance name');
  pane('3 · Agent', [
    nameInput,
    ...launchCatalog.agents.map(a => button(a.name, () => startSession(host, dir, a.id, nameInput.value))),
    button('← Folders', () => pickDir(host, dir))
  ]);
}

// =====================================================================
// Clipboard & Actions Menu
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
  return view === 'terminal' ? term?.getSelection() || '' : '';
}

function copyOutput(selection) {
  clearModifiers();
  const text = selection || (term && bufferLines(term, true).join('\n'));
  if (!text) { notice('No text on screen'); return; }
  copyText(text).catch(() => notice('Browser denied clipboard access'));
}

function confirmAction(op, targetSession = current()) {
  const s = targetSession;
  if (!s) return;
  const label = op === 'close' ? 'Close' : op === 'shell' ? 'Drop to Shell' : 'Restart';
  const confirmBtn = button(label, async () => {
    const created = await api(target(op, s.id), {});
    dialog.close();
    if (op === 'close') disposePoolEntry(s.id);
    await refresh();
    if (created && active !== created.id) select(created.id);
  });
  if (op === 'close') confirmBtn.className = 'danger';
  pane(label + ' ' + title(s) + '?', [
    confirmBtn,
    button('Cancel', () => dialog.close())
  ]);
}

function settings() {
  const row = fontRow();
  const wake = button('', async () => { save('wake', !prefs('wake', false)); await updateWake(); wakeLabel(); });
  const wakeLabel = () => wake.textContent = 'Keep screen awake · ' + (prefs('wake', false) ? 'on' : 'off');
  wakeLabel();
  const buzz = button('', () => { save('vibrate', !prefs('vibrate', false)); buzzLabel(); });
  const buzzLabel = () => buzz.textContent = 'Vibrate when ready · ' + (prefs('vibrate', false) ? 'on' : 'off');
  buzzLabel();

  const items = [row, wake, buzz, button('Quick Prompts…', editSnippets)];

  if (typeof openCommandPalette === 'function') {
    items.unshift(button('⌘K Command Palette', () => { dialog.close(); openCommandPalette(); }));
  }
  items.unshift(button('Files Manager', () => { dialog.close(); setMode('files'); }));
  if (isOwner()) {
    items.unshift(button('Access Control', () => { dialog.close(); setMode('access'); }));
  }
  if (panelMode) {
    items.unshift(button('Switch Server (' + (activeServer || 'local') + ')', () => { dialog.close(); setDrawer(true); }));
  }

  const s = current();
  if (s?.can_share) {
    items.unshift(button(s.shared ? 'Shared with team' : 'Personal only', () => {
      pane('Session Visibility', [
        button('Personal only', () => changeVisibility(s.id, false)),
        button('Shared with team' + (s.share_read_only ? ' · read-only' : ''), () => changeVisibility(s.id, true))
      ]);
    }));
  }
  if (s && !s.read_only) {
    items.unshift(button('✎ Rename session', () => renameSessionModal(s)));
    items.push(button('↻ Redraw screen', async () => { await api(target('redraw'), {}); dialog.close(); }));
    if (!s.shell && !s.exited) items.push(button('↩ Drop to shell', () => confirmAction('shell')));
    items.push(button('Restart agent', () => confirmAction('restart')), button('Close session', () => confirmAction('close')));
  }
  if (active && term) items.push(button('Copy entire screen', () => copyText(bufferLines(term, true).join('\n'))));
  pane('Actions', items, 'settings');
}
async function changeVisibility(id, shared) { await api(target('visibility', id), { shared }); dialog.close(); await refresh(); }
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

  // Restore the most recent live session immediately on both desktop and mobile
  // so browser reloads never drop the user back into a blank modal screen.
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

  // Slow fallback poll ONLY when /api/events WebSocket is disconnected
  setInterval(() => {
    if (!document.hidden && !eventsConnected && activeServer !== 'local-pc') {
      refresh().catch(() => {});
      if (appMode === 'access' && isOwner()) fetchGrants().catch(() => {});
    }
  }, 4000);

  // Local clock tick for relative uptimes & busy->ready transitions (zero network)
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
