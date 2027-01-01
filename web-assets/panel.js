'use strict';

// Multi-server Panel Fleet Controller, Host Telemetry, Workspace Tabbar & Splits, and Ctrl+K Command Palette.
// Strictly uses DOM node creation + textContent for XSS safety.

let panelMode = false;
let panelServers = [];
let activeServer = '';
let panelEventsSocket = null;
let openTabs = []; // session IDs pinned in top tabbar
let splitSessionId = '';
let splitTermEntry = null;
let hostStatsTimer = null;
let tabbarSignature = '';

function apiPrefix() {
  return panelMode && activeServer ? 'api/s/' + encodeURIComponent(activeServer) + '/' : 'api/';
}

async function panelApiReq(method, route, body) {
  const options = { method, headers: {} };
  if (body !== undefined) {
    options.headers['Content-Type'] = 'application/json';
    options.body = JSON.stringify(body);
  }
  const response = await fetch(new URL('api/panel/' + route, base), options);
  if (response.status === 401) { location.reload(); throw Error('Sign in again'); }
  if (!response.ok) throw Object.assign(Error((await response.text()).trim() || 'Request unavailable'), { status: response.status });
  if (response.status !== 204) {
    const txt = await response.text();
    return txt ? JSON.parse(txt) : null;
  }
}

async function serverApiReq(host, method, route, body) {
  const options = { method, headers: {} };
  if (body !== undefined) {
    options.headers['Content-Type'] = 'application/json';
    options.body = JSON.stringify(body);
  }
  const response = await fetch(new URL('api/s/' + encodeURIComponent(host) + '/' + route, base), options);
  if (!response.ok) throw Object.assign(Error((await response.text()).trim() || 'Request unavailable'), { status: response.status });
  if (response.status !== 204) {
    const txt = await response.text();
    return txt ? JSON.parse(txt) : null;
  }
}

async function detectPanelMode() {
  try {
    const res = await fetch(new URL('api/panel/meta', base));
    if (!res.ok) return false;
    const meta = await res.json();
    if (!meta || !meta.panelMode) return false;
    panelMode = true;
    panelServers = Array.isArray(meta.servers) ? meta.servers : [];
    const remembered = prefs('activeServer', '');
    if (remembered && (remembered === 'local-pc' || panelServers.some(s => s.host === remembered))) {
      activeServer = remembered;
    } else {
      const firstNode = panelServers.find(s => s.is_node) || panelServers[0];
      activeServer = firstNode ? firstNode.host : 'local-pc';
    }
    const fleetBox = $('sidebar-fleet');
    if (fleetBox) fleetBox.hidden = false;
    renderFleetSidebar();
    connectPanelEvents();
    refreshPanelServers().catch(() => {});
    return true;
  } catch {
    return false;
  }
}

async function refreshPanelServers() {
  if (!panelMode) return;
  try {
    const rows = await panelApiReq('GET', 'servers');
    if (Array.isArray(rows)) {
      panelServers = rows;
      renderFleetSidebar();
      if (appMode === 'access') renderAccess(true);
    }
  } catch {}
}

function connectPanelEvents() {
  if (!panelMode || panelEventsSocket) return;
  const u = new URL('api/panel/events', base);
  u.protocol = location.protocol === 'https:' ? 'wss:' : 'ws:';
  let ws;
  try { ws = new WebSocket(u.toString()); } catch { return; }
  panelEventsSocket = ws;
  ws.onmessage = e => {
    let msg;
    try { msg = JSON.parse(e.data); } catch { return; }
    if (msg.type === 'fleet' && Array.isArray(msg.servers)) {
      panelServers = msg.servers;
      renderFleetSidebar();
    } else if (msg.type === 'servers_changed') {
      refreshPanelServers();
    } else if (msg.type === 'local_sessions' && activeServer === 'local-pc' && Array.isArray(msg.sessions)) {
      applySessions(msg.sessions);
    }
  };
  ws.onclose = () => {
    if (panelEventsSocket === ws) panelEventsSocket = null;
    setTimeout(connectPanelEvents, 3000);
  };
}

function renderFleetSidebar() {
  const box = $('sidebar-fleet');
  if (!box || !panelMode) return;
  const head = el('div', { className: 'sb-section-head' },
    el('span', { text: 'Servers' }),
    el('span', { className: 'sb-section-count', text: String(panelServers.length) }),
    Object.assign(button('+', () => openAddServerModal()), { className: 'sb-mini-add', title: 'Add server (Smart Onboarding)' })
  );
  const items = [head];

  const makeServerBtn = (host, label, badge, dotCls, isSSHOnly) => {
    const row = el('div', { className: 'sb-server-row' });
    if (activeServer === host) row.setAttribute('data-current', 'true');
    const btn = button('', () => switchServer(host));
    btn.className = 'sb-server-btn';
    btn.setAttribute('aria-current', String(activeServer === host));
    const dot = el('i', { className: 'dot ' + dotCls });
    const name = el('span', { className: 'sb-server-name', text: label });
    const right = el('span', { className: 'sb-server-meta', text: badge });
    btn.append(dot, name, right);
    row.append(btn);
    if (isSSHOnly) {
      const setupBtn = button('↗', () => openAddServerModal(host, host));
      setupBtn.className = 'sb-item-act';
      setupBtn.title = 'Set up HTTPS node (Smart Onboarding)';
      setupBtn.setAttribute('aria-label', 'Set up HTTPS node for ' + label);
      row.append(setupBtn);
    }
    return row;
  };

  for (const s of panelServers) {
    const dotCls = s.waiting_count > 0 ? 'waiting' : s.reachable ? 'ready' : '';
    const badge = s.is_node
      ? (s.sessions_count ? s.sessions_count + ' sess.' : (s.latency_ms ? s.latency_ms + 'ms' : 'node'))
      : 'SSH';
    items.push(makeServerBtn(s.host, s.host, badge, dotCls, !s.is_node));
  }
  items.push(makeServerBtn('local-pc', 'Local PC', 'PTY', 'ready', false));
  box.replaceChildren(...items);
}

async function switchServer(host) {
  if (!panelMode || !host || host === activeServer) return;
  if (typeof setDrawer === 'function') setDrawer(false);
  activeServer = host;
  save('activeServer', host);
  renderFleetSidebar();

  // Clear current server state & pool cleanly
  disconnectEvents();
  closeSplitPane();
  for (const id of Array.from(termPool.keys())) disposePoolEntry(id);
  active = '';
  sessions = [];
  grants = [];
  grantsLoaded = false;
  openTabs = [];
  sidebarSignature = '';
  boardSignature = '';
  grantsSignature = '';
  tabbarSignature = '';
  filesPath = '~';

  try {
    catalog = await api('catalog');
    const owner = isOwner();
    $('nav-access').hidden = !owner && !panelMode;
    $('access-toggle').hidden = !owner && !panelMode;
    if ($('tab-access')) $('tab-access').hidden = !owner && !panelMode;
    awaitingSession = false;
    await refresh();
    if (owner) fetchGrants(true).catch(() => {});
    if (activeServer !== 'local-pc') connectEvents();
    renderWorkspaceTabbar();
    pollHostStats();
    if (appMode === 'files') renderFilesView('~');
    if (appMode === 'access') renderAccess(true);
  } catch (e) {
    notice('Server ' + host + ': ' + (e.message || 'unreachable'));
    renderSidebar();
    renderStatus();
    if (appMode === 'access') renderAccess(true);
  }
}

// Host CPU / RAM / Disk telemetry bar
function statMeterCell(label, text, pct) {
  const clamped = Math.max(0, Math.min(100, Math.round(pct)));
  const tone = clamped >= 85 ? 'is-hot' : (clamped >= 65 ? 'is-warm' : '');
  const cell = el('div', { className: 'sb-stat-cell' });
  const head = el('div', { className: 'sb-stat-head' },
    el('span', { className: 'sb-stat-label', text: label }),
    el('span', { className: 'sb-stat-val', text })
  );
  const track = el('div', { className: 'sb-stat-track' });
  const fill = el('div', { className: 'sb-stat-fill' + (tone ? ' ' + tone : '') });
  fill.style.width = clamped + '%';
  track.append(fill);
  cell.append(head, track);
  return cell;
}

async function pollHostStats() {
  const box = $('sb-host-stats');
  if (!box) return;
  if (!isOwner() || activeServer === 'local-pc') {
    box.hidden = true;
    return;
  }
  try {
    const st = await apiReq('GET', 'system/stats');
    if (!st || !st.mem_total_mb) { box.hidden = true; return; }
    const cpuPct = st.cpu_cores ? (st.load1 / st.cpu_cores) * 100 : 0;
    const ramPct = Math.round((st.mem_used_mb / st.mem_total_mb) * 100);
    const diskPct = st.disk_total_gb ? Math.round((st.disk_used_gb / st.disk_total_gb) * 100) : 0;
    window.lastHostStats = {
      cpuText: `${st.load1.toFixed(1)}/${st.cpu_cores}`,
      cpuPct,
      ramText: `${ramPct}%`,
      ramPct,
      diskText: `${diskPct}%`,
      diskPct
    };
    box.hidden = false;
    box.replaceChildren(
      statMeterCell('CPU', `${st.load1.toFixed(1)}/${st.cpu_cores}`, cpuPct),
      statMeterCell('RAM', `${ramPct}%`, ramPct),
      statMeterCell('Disk', `${diskPct}%`, diskPct)
    );
    if (typeof renderChatsHub === 'function') renderChatsHub();
  } catch {
    box.hidden = true;
  }
}

function startHostStatsPolling() {
  clearInterval(hostStatsTimer);
  pollHostStats();
  hostStatsTimer = setInterval(() => {
    if (!document.hidden) pollHostStats();
  }, 15000);
}

// =====================================================================
// Workspace Tab Bar & Side-by-Side Split Pane
// =====================================================================
function syncOpenTabs() {
  const liveIds = new Set(sessions.map(s => s.id));
  openTabs = openTabs.filter(id => liveIds.has(id));
  if (active && liveIds.has(active) && !openTabs.includes(active)) {
    openTabs.push(active);
  }
  if (splitSessionId && !liveIds.has(splitSessionId)) {
    closeSplitPane();
  }
}

function renderWorkspaceTabbar() {
  const bar = $('ws-tabbar');
  if (!bar) return;
  if (window.SrvPerf && !window.SrvPerf.shouldRenderPanel('tabbar', { isMobile: isMobileViewport() })) {
    return;
  }
  syncOpenTabs();
  if (appMode !== 'terminal' || sessions.length === 0) {
    bar.hidden = true;
    tabbarSignature = '';
    return;
  }
  bar.hidden = false;
  const list = openTabs.length ? openTabs : sessions.slice(0, 8).map(s => s.id);
  const byId = new Map(sessions.map(s => [s.id, s]));
  let sig;
  if (window.SrvPerf) {
    let h = window.SrvPerf.fnv1aStr(2166136261 >>> 0, active || '');
    h = window.SrvPerf.fnv1aStr(h, splitSessionId || '');
    h = window.SrvPerf.fnv1aInt(h, list.length);
    for (let i = 0; i < list.length; i++) {
      const s = byId.get(list[i]);
      if (!s) continue;
      h = window.SrvPerf.fnv1aStr(h, s.id);
      h = window.SrvPerf.fnv1aStr(h, title(s));
      h = window.SrvPerf.fnv1aStr(h, status(s));
    }
    sig = h;
  } else {
    sig = JSON.stringify([active, splitSessionId, list.map(id => { const s = byId.get(id); return s ? [id, title(s), status(s)] : null; })]);
  }
  if (sig === tabbarSignature) return;
  tabbarSignature = sig;
  const keepScroll = bar.scrollLeft;
  const nodes = list.map(id => {
    const s = sessions.find(x => x.id === id);
    if (!s) return null;
    const tab = el('div', { className: 'ws-tab', dataset: { active: String(id === active), split: String(id === splitSessionId) } });
    const btn = button('', () => select(id));
    btn.className = 'ws-tab-btn';
    const icoSpan = el('span', { className: 'ws-tab-ico', dataset: { agent: agentBrandKey(s.agent) } }, agentIcon(s.agent));
    btn.append(icoSpan, el('span', { text: title(s) }));
    const st = status(s);
    if (s.waiting || s.exited || st === 'Waiting' || st === 'Ended') {
      btn.append(el('i', { className: dotClass(st) }));
    }
    const closeBtn = el('button', {
      type: 'button',
      className: 'ws-tab-x',
      title: 'Hide tab',
      'aria-label': 'Hide tab',
      onclick(e) {
        e.stopPropagation();
        openTabs = openTabs.filter(x => x !== id);
        if (splitSessionId === id) closeSplitPane();
        renderWorkspaceTabbar();
      }
    }, ico('close'));
    tab.append(btn, closeBtn);
    return tab;
  }).filter(Boolean);

  const addBtn = button('+', () => {
    if (activeServer === 'local-pc') {
      startSession('local', '~', 'shell');
    } else {
      newSession(false);
    }
  });
  addBtn.className = 'ws-tab-action';
  addBtn.title = 'New session';

  const splitBtn = button(splitSessionId ? 'Single Pane' : 'Split', () => toggleSplitPane());
  splitBtn.className = 'ws-tab-action';
  splitBtn.title = 'Split into two side-by-side terminals';

  const cmdBtn = button('⌘K', () => openCommandPalette());
  cmdBtn.className = 'ws-tab-action';
  cmdBtn.title = 'Command palette (Ctrl+K)';

  const spacer = el('div', { className: 'ws-tab-spacer' });
  const prevGlide = bar.querySelector(':scope > .ws-tab-glide');
  bar.replaceChildren(...(prevGlide ? [prevGlide] : []), ...nodes, addBtn, spacer, splitBtn, cmdBtn);
  bar.scrollLeft = keepScroll;
  const activeTab = bar.querySelector('.ws-tab[data-active="true"]');
  if (typeof Fluid !== 'undefined' && Fluid.syncSlidingPill) {
    requestAnimationFrame(() => Fluid.syncSlidingPill(bar, activeTab, 'ws-tab-glide'));
  }
}

function closeSplitPane() {
  const slot = $('terminal-split');
  if (splitTermEntry) {
    const park = $('term-park');
    if (park && splitTermEntry.container.parentNode === slot) {
      park.append(splitTermEntry.container);
    }
    splitTermEntry = null;
  }
  splitSessionId = '';
  if (slot) slot.hidden = true;
  $('terminal-view')?.classList.remove('is-split');
  if (typeof scheduleSize === 'function') setTimeout(() => scheduleSize(true), 40);
}

function toggleSplitPane() {
  if (splitSessionId) {
    closeSplitPane();
    renderWorkspaceTabbar();
    return;
  }
  if (!matchMedia('(min-width: 900px)').matches) {
    notice('Split view is available on wider screens');
    return;
  }
  const other = sessions.find(s => s.id !== active);
  if (!other) {
    notice('Open a second session to split the screen');
    return;
  }
  splitSessionId = other.id;
  const slot = $('terminal-split');
  if (!slot) return;
  let entry = termPool.get(other.id);
  if (!entry) entry = createPoolEntry(other.id);
  splitTermEntry = entry;
  slot.replaceChildren(entry.container);
  slot.hidden = false;
  $('terminal-view')?.classList.add('is-split');
  if (!entry.socket || entry.socket.readyState === WebSocket.CLOSED) connectEntry(entry);
  renderWorkspaceTabbar();
  if (typeof scheduleSize === 'function') setTimeout(() => scheduleSize(true), 60);
}

matchMedia('(min-width: 900px)').addEventListener?.('change', e => {
  if (!e.matches && splitSessionId) {
    closeSplitPane();
    renderWorkspaceTabbar();
  }
});

// =====================================================================
// Quick Command Palette (Ctrl+K / Cmd+K)
// =====================================================================
function openCommandPalette() {
  const input = el('input', {
    type: 'text',
    placeholder: 'Search servers, sessions, actions…',
    autocomplete: 'off',
    'aria-label': 'Command palette'
  });
  const listEl = el('div', { className: 'palette-list' });

  const buildItems = () => {
    const items = [];
    for (const s of sessions) {
      items.push({
        label: '● ' + title(s),
        sub: (s.worker ? '@' + s.worker + ' · ' : '') + s.dir + ' · ' + status(s),
        run() { dialog.close(); if (typeof openMobileChat === 'function') openMobileChat(s.id); else { setMode('terminal'); select(s.id); } }
      });
    }
    if (panelMode) {
      for (const srv of panelServers) {
        items.push({
          label: '⇄ Server: ' + srv.host,
          sub: (srv.is_node ? 'HTTPS node' : 'SSH') + (srv.os ? ' · ' + srv.os : ''),
          run() { dialog.close(); switchServer(srv.host); }
        });
      }
      items.push({ label: 'Local PC Terminal', sub: 'local-pc', run() { dialog.close(); switchServer('local-pc'); } });
      items.push({ label: '+ Add New Server (Smart Onboarding)', sub: 'SSH probe + automated setup', run() { openAddServerModal(); } });
    }
    items.push({ label: '+ New Agent Session', sub: 'Launch an agent on the current server', run() { newSession(false); } });
    const cur = current();
    if (cur && !cur.read_only) {
      items.push({ label: 'Rename Current Session', sub: title(cur), run() { renameSessionModal(cur); } });
    }
    items.push({ label: 'Toggle Split View', sub: '2 side-by-side terminals', run() { dialog.close(); toggleSplitPane(); } });
    items.push({ label: 'Session Preview Grid', sub: 'All agents on one screen', run() { dialog.close(); setMode('grid'); } });
    items.push({ label: 'File Manager', sub: 'Browse and upload files', run() { dialog.close(); setMode('files'); } });
    if (isOwner() || panelMode) {
      items.push({ label: 'Access Control', sub: 'Manage workers and permissions', run() { dialog.close(); setMode('access'); } });
    }
    return items;
  };

  const allItems = buildItems();
  let filtered = allItems;

  function paint() {
    const q = input.value.trim().toLowerCase();
    filtered = q
      ? allItems.filter(it => (it.label + ' ' + it.sub).toLowerCase().includes(q))
      : allItems;
    listEl.replaceChildren(...filtered.slice(0, 14).map(it => {
      const btn = button('', it.run);
      btn.className = 'palette-item';
      btn.append(el('strong', { text: it.label }), el('small', { text: it.sub }));
      return btn;
    }));
    if (!filtered.length) {
      listEl.replaceChildren(el('div', { className: 'sb-empty-hint', text: 'No matches' }));
    }
  }

  input.oninput = paint;
  input.onkeydown = e => {
    if (e.key === 'Enter' && filtered.length) {
      e.preventDefault();
      filtered[0].run();
    }
  };
  paint();
  pane('Command Palette (Ctrl+K)', [input, listEl], 'palette', 'modal');
  requestAnimationFrame(() => input.focus());
}

document.addEventListener('keydown', e => {
  if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && (e.key === 'k' || e.key === 'K')) {
    e.preventDefault();
    openCommandPalette();
  }
  if (((e.ctrlKey || e.metaKey) && e.shiftKey && !e.altKey && (e.key === 'g' || e.key === 'G'))
      || (!e.ctrlKey && !e.metaKey && !e.shiftKey && !e.altKey && e.key === 'F3')) {
    e.preventDefault();
    if (typeof setMode === 'function') setMode(appMode === 'grid' ? 'terminal' : 'grid');
  }
});
