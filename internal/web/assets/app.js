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
let appMode = 'terminal'; // 'terminal' | 'grid' | 'access'
let board = false, boardSignature = '', sidebarSignature = '', folderRequest = 0;
let launchCatalog, teamLaunch = false, launchWorker = '';
let view = prefs('view', 'terminal'), linkReady = false, historyLines = [];
let recentStatus = new Map();
let liveEnded = false, sheetKind = '', rowSignature = '', touching = false;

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
  if (response.status === 401) { location.reload(); throw Error('Войдите снова'); }
  if (!response.ok) throw Object.assign(Error((await response.text()).trim() || 'Запрос недоступен'), { status: response.status });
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
  if (response.status === 401) { location.reload(); throw Error('Войдите снова'); }
  if (!response.ok) throw Object.assign(Error((await response.text()).trim() || 'Сессия недоступна'), { status: response.status });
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
  input.setAttribute('aria-label', 'Имя сессии');
  const hint = document.createElement('span');
  hint.className = 'form-hint';
  hint.textContent = 'Видно всем участникам (веб, телефон, TUI). Оставьте пустым, чтобы вернуть стандартное название.';
  const section = document.createElement('div');
  section.className = 'form-section';
  const lbl = document.createElement('label');
  lbl.className = 'form-label';
  lbl.textContent = 'Название инстанции';
  section.append(lbl, input, hint);
  const cancelBtn = button('Отмена', () => dialog.close());
  cancelBtn.type = 'button';
  cancelBtn.className = 'secondary';
  const saveBtn = document.createElement('button');
  saveBtn.type = 'submit';
  saveBtn.className = 'primary';
  saveBtn.textContent = 'Сохранить';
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
      notice(updated?.name ? 'Имя сессии: ' + updated.name : 'Имя сессии сброшено');
    } catch (err) {
      saveBtn.disabled = false;
      notice(err.message || 'Не удалось переименовать сессию');
    }
  };
  pane('Переименовать сессию', [form], 'rename', 'modal');
  requestAnimationFrame(() => { input.focus(); input.select(); });
}
function status(s) {
  return s.exited ? 'Завершён' : s.waiting ? 'Ждёт ответа' : Date.now() - s.updated < 4000 ? 'Работает' : 'Готово';
}
function uptime(s) {
  const minutes = Math.max(0, Math.floor(((s.exited ? s.updated : Date.now()) - s.started) / 60000));
  const hours = Math.floor(minutes / 60), days = Math.floor(hours / 24);
  return days ? days + ' д ' + hours % 24 + ' ч' : hours ? hours + ' ч ' + minutes % 60 + ' мин' : minutes ? minutes + ' мин' : '<1 мин';
}
function dotClass(label) {
  return 'dot ' + (label === 'Ждёт ответа' ? 'waiting' : label === 'Работает' ? 'busy' : label === 'Готово' ? 'ready' : '');
}

function renderStatus() {
  const s = current(), label = s ? status(s) : '';
  $('signal').className = dotClass(label);
  $('session-name').textContent = s ? title(s) : (appMode === 'access' ? 'Доступы' : appMode === 'files' ? 'Файлы' : 'Сессии');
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
  $('sessions').title = s ? title(s) + ' · ' + label : 'Сессии';
  $('sessions').setAttribute('aria-description', label);
  if (dialog.open && sheetKind === 'sessions') fillSessionSheet();
}

function updateSyncIndicator() {
  const el = $('sb-sync');
  if (!el) return;
  el.classList.toggle('live', eventsConnected);
  el.lastElementChild.textContent = eventsConnected ? 'Онлайн · Push' : (navigator.onLine ? 'Резервный опрос' : 'Нет сети');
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

  const previous = current();
  const nextStatus = new Map(rows.map(s => [s.id, status(s)]));
  if (prefs('vibrate', false) && rows.some(s => recentStatus.get(s.id) === 'Работает' && nextStatus.get(s.id) === 'Готово')) {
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
    ws = new WebSocket(wsURL('api/events'));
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
// Unified View Modes ('terminal' | 'grid' | 'files' | 'access')
// =====================================================================
function setMode(nextMode) {
  if (nextMode === 'access' && !isOwner() && !panelMode) nextMode = 'terminal';
  appMode = nextMode;
  board = nextMode === 'grid';
  boardSignature = '';

  $('nav-terminal')?.setAttribute('aria-pressed', String(nextMode === 'terminal'));
  $('nav-grid')?.setAttribute('aria-pressed', String(nextMode === 'grid'));
  $('nav-files')?.setAttribute('aria-pressed', String(nextMode === 'files'));
  $('nav-access')?.setAttribute('aria-pressed', String(nextMode === 'access'));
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
  }
  if (nextMode === 'grid') {
    renderBoard();
    refresh().catch(e => notice(e.message));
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
    const state = status(s), mark = s.waiting ? '!' : state === 'Работает' ? '●' : state === 'Готово' ? '✓' : '■';
    meta.textContent = mark + ' ' + state + ' · ' + uptime(s) + (s.shared ? ' · Команда' : ' · Личная');
    const preview = document.createElement('pre');
    preview.textContent = (s.preview || []).slice(-8).join('\n') || 'Вывод пока недоступен';
    card.append(head, meta, preview);
    return card;
  });
  if (!cards.length) cards.push(button('＋ Новая сессия', () => newSession(false)));
  grid.replaceChildren(...cards);
  grid.scrollTop = keep;
}

$('grid-toggle').onclick = () => setMode(appMode === 'grid' ? 'terminal' : 'grid');
$('access-toggle').onclick = () => setMode(appMode === 'access' ? 'terminal' : 'access');
$('nav-terminal').onclick = () => setMode('terminal');
$('nav-grid').onclick = () => setMode('grid');
$('nav-files').onclick = () => setMode('files');
$('nav-access').onclick = () => setMode('access');
$('sb-new-session').onclick = () => newSession(false);
$('sb-settings').onclick = settings;

// =====================================================================
// Desktop Sidebar Session Tree («Мои (root)» + «Команда» grouped by worker)
// =====================================================================
function makeSidebarItem(s) {
  const st = status(s);
  const item = button('', () => {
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
  subEl.textContent = (customName ? dirBase + ' · ' : '') + agentName + (s.shared ? ' · команда' : '');
  body.append(nameEl, subEl);

  const meta = document.createElement('div');
  meta.className = 'sb-item-meta';
  if (!s.read_only) {
    const ren = document.createElement('span');
    ren.className = 'sb-item-rename';
    ren.textContent = '✎';
    ren.title = 'Переименовать сессию';
    ren.setAttribute('role', 'button');
    ren.setAttribute('aria-label', 'Переименовать сессию');
    ren.onclick = e => { e.stopPropagation(); renameSessionModal(s); };
    meta.append(ren);
  }
  if (s.waiting) {
    const w = document.createElement('span');
    w.className = 'sb-wait-pill';
    w.textContent = 'Ждёт';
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
  myTitle.textContent = owner ? 'Мои (root)' : 'Мои сессии';
  const myCount = document.createElement('span');
  myCount.className = 'sb-section-count';
  myCount.textContent = String(mine.length);
  const myAdd = button('＋', () => newSession(false));
  myAdd.className = 'sb-mini-add';
  myAdd.setAttribute('aria-label', 'Новая личная сессия');
  myAdd.title = 'Новая личная сессия';
  myHead.append(myTitle, myCount, myAdd);
  mySection.append(myHead);

  if (mine.length) {
    for (const s of mine) mySection.append(makeSidebarItem(s));
  } else {
    const hint = document.createElement('div');
    hint.className = 'sb-empty-hint';
    hint.textContent = 'Нет активных сессий';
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
      tTitle.textContent = 'Команда';
      const tCount = document.createElement('span');
      tCount.className = 'sb-section-count';
      tCount.textContent = String(teamSessionsCount);
      const tAdd = button('＋', () => newSession(true));
      tAdd.className = 'sb-mini-add';
      tAdd.setAttribute('aria-label', 'Запустить сессию для команды');
      tAdd.title = 'Запустить сессию для команды';
      teamHead.append(tTitle, tCount, tAdd);
      teamSection.append(teamHead);

      if (byWorker.size === 0) {
        const hint = document.createElement('div');
        hint.className = 'sb-empty-hint';
        hint.textContent = 'Добавьте воркера в «Доступы»';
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
          const wAdd = button('＋', () => newSession(!g && workerId === 'team' ? true : workerId));
          wAdd.className = 'sb-mini-add';
          wAdd.setAttribute('aria-label', 'Запустить для ' + workerId);
          wAdd.title = 'Запустить сессию для ' + (g?.label || workerId);
          wHead.append(wAdd);
          group.append(wHead);

          if (list.length) {
            for (const s of list) group.append(makeSidebarItem(s));
          } else {
            const empty = document.createElement('div');
            empty.className = 'sb-empty-hint';
            empty.textContent = g?.status === 'paused' ? 'На паузе' : 'Нет сессий';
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
  if (appMode === 'terminal' && active) {
    if (value === 'reader') scheduleReader();
    else scheduleSize();
  }
}
$('mode-reader').onclick = () => { setView('reader'); dialog.close(); };
$('mode-terminal').onclick = () => { setView('terminal'); dialog.close(); };
$('hdr-mode-reader').onclick = () => setView('reader');
$('hdr-mode-terminal').onclick = () => setView('terminal');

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
    scrollback: 2500,
    theme: {
      background: '#1F1F1F',
      foreground: '#CCCCCC',
      cursor: '#AEAFAD',
      cursorAccent: '#1F1F1F',
      selectionBackground: 'rgba(38, 79, 120, 0.72)',
      black: '#000000',
      red: '#CD3131',
      green: '#0DBC79',
      yellow: '#E5E510',
      blue: '#2472C8',
      magenta: '#BC3FBC',
      cyan: '#11A8CD',
      white: '#E5E5E5',
      brightBlack: '#666666',
      brightRed: '#F14C4C',
      brightGreen: '#23D18B',
      brightYellow: '#F5F543',
      brightBlue: '#3B8EEA',
      brightMagenta: '#D670D6',
      brightCyan: '#29B8DB',
      brightWhite: '#E5E5E5'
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
  touching = false;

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
    $('latency').lastElementChild.textContent = entry.latencyMs + ' мс';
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
  if (!entry || !term || touching || nativeSelectionIn($('terminal'))) return;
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
  touching = true;
  selectedByTimer = false;
  if (!e.isPrimary) return;
  pressOrigin = { x: e.clientX, y: e.clientY };
  longPress = setTimeout(() => { selectedByTimer = selectWordAt(e.clientX, e.clientY); }, 580);
});
$('terminal').addEventListener('pointermove', e => {
  if (pressOrigin && Math.hypot(e.clientX - pressOrigin.x, e.clientY - pressOrigin.y) > 9) clearPress();
});
$('terminal').addEventListener('touchend', e => {
  if (selectedByTimer && e.cancelable) e.preventDefault();
  selectedByTimer = false;
}, { passive: false });
for (const name of ['pointerup', 'pointercancel']) {
  document.addEventListener(name, () => {
    if (!touching) return;
    clearPress();
    touching = false;
    setTimeout(flushSelection, 180);
  });
}
$('terminal').addEventListener('mousedown', e => {
  if (matchMedia('(pointer:coarse)').matches && e.target.closest('.xterm-rows')) e.stopPropagation();
}, true);
document.addEventListener('selectionchange', flushSelection);

function connectEntry(entry) {
  if (!entry || !termPool.has(entry.id)) return;
  disconnectEntry(entry);
  entry.netText = '↻ Сеть…';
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
        entry.netText = '↻ Сеть…';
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
    timeout(5000);
  }
  entry.probe = probe;

  timeout(5000);
  ws.onopen = () => { if (ws === entry.socket) probe(); };
  ws.onmessage = e => {
    if (ws !== entry.socket || !termPool.has(entry.id)) return;
    const f = JSON.parse(e.data);
    if (f.type === 'ping') { if (entry.id === active && !entry.waitingNonce) probe(); return; }
    if (f.type === 'pong') {
      if (f.text !== entry.waitingNonce) return;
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
          $('latency').lastElementChild.textContent = entry.latencyMs + ' мс';
          $('latency').hidden = false;
        }
        drainQueue();
        scheduleSize();
      }
      return;
    }

    if (entry.id === active && (touching || nativeSelectionIn($('terminal')))) {
      if (!entry.needSnapshot) {
        entry.deferredSize += f.data.length;
        if (entry.deferredSize <= 512 * 1024) entry.deferred.push(f);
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
    entry.netText = '↻ Сеть…';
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
      entry.probeAt = performance.now();
      entry.waitingNonce = crypto.randomUUID();
      try { entry.socket.send(JSON.stringify({ type: 'ping', text: entry.waitingNonce })); }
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
      entry.netText = '↻ Сеть…';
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
  catch { save('wake', false); notice('Удержание экрана недоступно'); }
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
  if (!dialog.open) dialog.showModal();
}

function fillSessionSheet() {
  const signature = JSON.stringify(sessions.map(s => [s.id, s.worker || '', s.id === active, title(s), status(s), uptime(s), s.shared, s.read_only]));
  if (signature === rowSignature) return;
  rowSignature = signature;
  const items = sessions.map(s => {
    const row = button('', () => { if (appMode !== 'terminal') setMode('terminal'); select(s.id); dialog.close(); });
    row.className = 'session-row';
    row.dataset.id = s.id;
    row.setAttribute('aria-current', String(s.id === active));
    const dot = document.createElement('i'), label = document.createElement('span'), name = document.createElement('strong');
    const detail = document.createElement('small'), tag = document.createElement('small');
    dot.className = dotClass(status(s));
    name.textContent = (s.worker ? '[' + s.worker + '] ' : '') + title(s);
    tag.textContent = status(s) + ' · ' + uptime(s);
    detail.textContent = s.dir + ' · ' + (s.shared ? 'Доступна команде' : 'Только я');
    label.append(name, detail);
    row.append(dot, label, tag);
    return row;
  });
  const add = button('＋ Запустить агента', () => newSession(false));
  add.className = 'primary';
  items.push(add);
  const focused = content.contains(document.activeElement) ? document.activeElement.dataset.id : null;
  content.replaceChildren(...items);
  if (focused) items.find(b => b.dataset.id === focused)?.focus({ preventScroll: true });
}

function showSessions() { rowSignature = ''; pane('Активные сессии', [], 'sessions'); fillSessionSheet(); }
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
  const items = Object.keys(launchCatalog.hosts).map(h => button(h === 'local' ? 'Этот сервер' : h, () => pickDir(h)));
  if (isOwner() && !teamLaunch && !launchWorker) {
    items.push(button('Запустить для команды', () => newSession(true)));
  }
  const heading = launchWorker
    ? 'Запуск для @' + launchWorker
    : teamLaunch ? 'Запуск для команды' : '1 · Сервер';
  pane(heading, items);
}
$('first').onclick = $('new-session').onclick = () => newSession(false);

async function pickDir(host, path = '') {
  if (!path) path = launchCatalog?.hosts?.[host]?.[0] || '~';
  const ticket = ++folderRequest;
  const field = noAutocorrect(document.createElement('input'));
  field.placeholder = '~/projects/my-app';
  field.setAttribute('aria-label', 'Путь к папке');
  const next = () => { if (field.value.trim()) pickDir(host, field.value.trim()); };
  field.onkeydown = e => { if (e.key === 'Enter') next(); };
  const saved = prefs('recent:' + launchKey(host), []);
  const recent = [...new Set([...saved, ...sessions.filter(s => s.host === host && !s.read_only && !teamLaunch && !launchWorker && !s.worker).slice().reverse().map(s => s.dir)])].slice(0, 8);
  const chips = document.createElement('section');
  chips.className = 'recent-projects';
  if (recent.length) {
    const label = document.createElement('strong');
    label.textContent = 'Недавние проекты';
    chips.append(label, ...recent.map(dir => button(dir, () => startWithDefault(host, dir))));
  }
  const folders = document.createElement('section');
  folders.className = 'folder-list';
  const currentPath = document.createElement('strong');
  currentPath.textContent = path;
  const actions = document.createElement('div');
  actions.className = 'folder-actions';
  const open = button('Открыть здесь', () => startWithDefault(host, currentPath.textContent));
  open.className = 'primary';
  actions.append(open, button('Выбрать агента', () => pickAgent(host, currentPath.textContent)));
  const manual = document.createElement('details'), summary = document.createElement('summary');
  summary.textContent = 'Перейти по пути';
  manual.append(summary, field, button('Перейти', next));
  const roots = document.createElement('div');
  roots.className = 'folder-actions';
  const rootChoices = isOwner() && !launchWorker && !teamLaunch
    ? ['/', '~', '/opt', '/var/www']
    : (launchCatalog?.hosts?.[host]?.length ? launchCatalog.hosts[host] : ['~']);
  roots.append(...rootChoices.map(dir => button(dir, () => pickDir(host, dir))));
  pane('2 · Папка проекта', [
    chips, roots, currentPath, actions, folders,
    ...(launchCatalog.hosts[host] || []).filter(dir => !recent.includes(dir)).map(dir => button(dir, () => pickAgent(host, dir))),
    manual,
    button('← Серверы', () => newSession(launchWorker || teamLaunch))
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
      info.textContent = 'Папка не найдена: ' + result.path;
      items.push(info);
      if (result.suggestion) {
        const hint = document.createElement('p');
        hint.textContent = 'Возможно, вы имели в виду:';
        const sugBtn = button('▸ ' + result.suggestion, () => pickDir(host, result.suggestion));
        sugBtn.className = 'primary';
        items.push(hint, sugBtn);
      }
      if (result.can_create) {
        const createBtn = button('+ Создать папку', async () => {
          createBtn.disabled = true;
          try {
            const q = launchQuery();
            const created = await api(q ? 'dirs?' + q : 'dirs', { host, path: result.path });
            notice('Папка создана: ' + created.path);
            pickDir(host, created.path);
          } catch (err) {
            createBtn.disabled = false;
            notice(err.message || 'Не удалось создать папку');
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
  notice('Нет доступных агентов');
}
function pickAgent(host, dir) {
  const nameInput = document.createElement('input');
  nameInput.type = 'text';
  nameInput.maxLength = 80;
  nameInput.placeholder = 'Название инстанции (опционально, напр. авторизация)';
  nameInput.autocomplete = 'off';
  nameInput.setAttribute('aria-label', 'Название инстанции');
  pane('3 · Агент', [
    nameInput,
    ...launchCatalog.agents.map(a => button(a.name, () => startSession(host, dir, a.id, nameInput.value))),
    button('← Папки', () => pickDir(host, dir))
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
  notice('Скопировано');
}

function outputSelection() {
  const area = $(view === 'reader' ? 'reader' : 'terminal');
  if (nativeSelectionIn(area)) return window.getSelection().toString();
  return view === 'terminal' ? term?.getSelection() || '' : '';
}

function copyOutput(selection) {
  clearModifiers();
  const text = selection || (term && bufferLines(term, true).join('\n'));
  if (!text) { notice('На экране нет текста'); return; }
  copyText(text).catch(() => notice('Браузер не разрешил запись в буфер обмена'));
}

function confirmAction(op) {
  const s = current();
  if (!s) return;
  const label = op === 'close' ? 'Закрыть' : op === 'shell' ? 'Выйти в шелл' : 'Перезапустить';
  pane(label + ' ' + title(s) + '?', [
    button(label, async () => {
      const created = await api(target(op, s.id), {});
      dialog.close();
      if (op === 'close') disposePoolEntry(s.id);
      await refresh();
      if (created && active !== created.id) select(created.id);
    }),
    button('Отмена', () => dialog.close())
  ]);
}

function settings() {
  const row = fontRow();
  const wake = button('', async () => { save('wake', !prefs('wake', false)); await updateWake(); wakeLabel(); });
  const wakeLabel = () => wake.textContent = 'Не гасить экран · ' + (prefs('wake', false) ? 'вкл' : 'выкл');
  wakeLabel();
  const buzz = button('', () => { save('vibrate', !prefs('vibrate', false)); buzzLabel(); });
  const buzzLabel = () => buzz.textContent = 'Вибрация при готовности · ' + (prefs('vibrate', false) ? 'вкл' : 'выкл');
  buzzLabel();

  const items = [row, wake, buzz, button('Быстрые промпты…', editSnippets)];

  if (isOwner()) {
    items.unshift(button('Управление доступами (Доступы)', () => { dialog.close(); setMode('access'); }));
  }

  const s = current();
  if (s?.can_share) {
    items.unshift(button(s.shared ? 'Доступна команде' : 'Только я', () => {
      pane('Видимость сессии', [
        button('Только я', () => changeVisibility(s.id, false)),
        button('Доступна команде' + (s.share_read_only ? ' · просмотр' : ''), () => changeVisibility(s.id, true))
      ]);
    }));
  }
  if (s && !s.read_only) {
    items.unshift(button('✎ Переименовать сессию', () => renameSessionModal(s)));
    items.push(button('↻ Перерисовать экран', async () => { await api(target('redraw'), {}); dialog.close(); }));
    if (!s.shell && !s.exited) items.push(button('↩ Выйти в шелл', () => confirmAction('shell')));
    items.push(button('Перезапустить агента', () => confirmAction('restart')), button('Закрыть сессию', () => confirmAction('close')));
  }
  if (active && term) items.push(button('Копировать весь экран', () => copyText(bufferLines(term, true).join('\n'))));
  pane('Действия', items, 'settings');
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
    notice('Сервер ' + (activeServer || '') + ': ' + (e.message || 'недоступен'));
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

  // On desktop (>= 900px), auto-select the most recent session immediately instead of popping a sheet
  if (sessions.length) {
    if (matchMedia('(min-width: 900px)').matches) {
      select(sessions.find(s => s.id === prefs('last', ''))?.id || sessions[0].id);
    } else {
      showSessions();
    }
  } else {
    $('empty').hidden = false;
  }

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
  net('Нет связи');
  setTimeout(() => location.reload(), 4000);
});
