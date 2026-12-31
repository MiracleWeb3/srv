'use strict';

// Owner-only Access Control Center.
// Strictly uses DOM node creation + textContent for XSS safety.
let grants = [];
let grantsLoaded = false;
let grantsLoading = false;
let grantsSignature = '';
let accessRequests = [];
let protectedPaths = [];
let dismissedAccessReqIds = new Set();
let activeWaitingReq = null;

const WORKER_ID_RE = /^[a-z][a-z0-9_-]{1,20}$/;

function el(tag, attrs = {}, ...children) {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v === undefined || v === null || v === false) continue;
    if (k === 'className') node.className = v;
    else if (k === 'text') node.textContent = v;
    else if (k === 'dataset') Object.assign(node.dataset, v);
    else if (k.startsWith('on') && typeof v === 'function') node[k] = v;
    else node.setAttribute(k, String(v));
  }
  for (const child of children) {
    if (child !== undefined && child !== null && child !== false) node.append(child);
  }
  return node;
}

function svgIcon(paths, size = 24) {
  const ns = 'http://www.w3.org/2000/svg';
  const s = document.createElementNS(ns, 'svg');
  s.setAttribute('viewBox', `0 0 ${size} ${size}`);
  s.setAttribute('aria-hidden', 'true');
  for (const d of paths) {
    const p = document.createElementNS(ns, 'path');
    p.setAttribute('d', d);
    s.append(p);
  }
  return s;
}

function grantForWorker(workerId) {
  return grants.find(g => g.id === workerId) || null;
}

function grantStatusInfo(g) {
  const expired = g.expires_at > 0 && g.expires_at * 1000 < Date.now();
  if (g.status === 'revoked') return { cls: 'revoked', label: 'Revoked' };
  if (g.status === 'paused') return { cls: 'paused', label: 'Paused' };
  if (expired) return { cls: 'revoked', label: 'Expired' };
  return { cls: 'active', label: 'Active' };
}

function formatBytesMB(bytes) {
  if (!bytes || bytes <= 0) return '0 MB';
  const mb = bytes / (1024 * 1024);
  if (mb >= 1024) return (mb / 1024).toFixed(1) + ' GB';
  if (mb >= 10) return Math.round(mb) + ' MB';
  return mb.toFixed(1) + ' MB';
}

function formatLimitMB(mb) {
  if (!mb || mb <= 0) return '';
  if (mb >= 1024 && mb % 1024 === 0) return (mb / 1024) + ' GB';
  if (mb >= 1024) return (mb / 1024).toFixed(1) + ' GB';
  return mb + ' MB';
}

function formatCPUTime(usec) {
  if (!usec || usec <= 0) return '0s';
  const sec = usec / 1e6;
  if (sec < 60) return sec.toFixed(sec < 10 ? 1 : 0) + 's';
  const min = Math.floor(sec / 60);
  const rem = Math.round(sec % 60);
  if (min < 60) return min + 'm ' + rem + 's';
  const hr = Math.floor(min / 60);
  return hr + 'h ' + (min % 60) + 'm';
}

function formatExpiry(ts) {
  if (!ts || ts <= 0) return '';
  const d = new Date(ts * 1000);
  const pad = n => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

function workerLiveSessions(workerId) {
  return sessions.filter(s => !s.exited && s.worker === workerId);
}

function updateAccessCountBadge() {
  const badge = $('nav-access-count');
  if (!badge) return;
  const pendingCount = accessRequests.filter(r => r.status === 'pending').length;
  const activeCount = grants.filter(g => g.status === 'active').length;
  if (pendingCount > 0) {
    badge.textContent = `!${pendingCount}`;
    badge.hidden = false;
    badge.classList.add('has-pending');
  } else {
    badge.classList.remove('has-pending');
    badge.textContent = String(activeCount);
    badge.hidden = !grantsLoaded && grants.length === 0;
  }
}

async function fetchAccessRequests() {
  if (!isOwner()) return;
  try {
    const res = await apiReq('GET', 'admin/access-requests');
    if (res && typeof res === 'object') {
      onAccessRequestsUpdate(res.requests || [], res.protected_paths || []);
    }
  } catch {}
}

function onAccessRequestsUpdate(list, paths) {
  if (Array.isArray(list)) accessRequests = list;
  if (Array.isArray(paths)) protectedPaths = paths;
  grantsSignature = '';
  updateAccessCountBadge();
  if (appMode === 'access') renderAccess(true);
  maybeOpenSuperrootApprovalPopup();
}

function maybeOpenSuperrootApprovalPopup() {
  if (!isOwner()) return;
  const pending = accessRequests.filter(r => r.status === 'pending' && !dismissedAccessReqIds.has(r.id));
  if (!pending.length) {
    if (dialog.open && dialog.dataset.view === 'superroot-approval') dialog.close();
    return;
  }
  if (dialog.open && dialog.dataset.view !== 'superroot-approval') return;
  openSuperrootApprovalModal(pending[0], pending.length);
}

async function decideAccessRequest(req, decision) {
  await apiReq('POST', 'admin/access-requests/' + encodeURIComponent(req.id) + '/decide', { decision });
  accessRequests = accessRequests.map(r => r.id === req.id ? {
    ...r,
    status: decision === 'full' ? 'approved_full' : decision === 'read_only' ? 'approved_read' : 'denied'
  } : r);
  dismissedAccessReqIds.delete(req.id);
  grantsSignature = '';
  updateAccessCountBadge();
  const label = decision === 'full' ? 'Full access granted' : decision === 'read_only' ? 'View-only access granted' : 'Access request denied';
  notice(`${label}: ${req.grant_label || req.grant_id} → ${req.protected_root || req.path}`);
  fetchGrants(true).catch(() => {});
  if (appMode === 'access') renderAccess(true);
  const nextPending = accessRequests.filter(r => r.status === 'pending' && !dismissedAccessReqIds.has(r.id));
  if (nextPending.length) {
    openSuperrootApprovalModal(nextPending[0], nextPending.length);
  } else if (dialog.open && dialog.dataset.view === 'superroot-approval') {
    dialog.close();
  }
}

async function revokeGrantPath(g, pathStr) {
  const updated = await apiReq(
    'DELETE',
    'admin/grants/' + encodeURIComponent(g.id) + '/paths?' + new URLSearchParams({ path: pathStr }).toString()
  );
  upsertLocalGrant(updated);
  notice(`Revoked ${pathStr} for "${g.label || g.id}"`);
}

async function saveProtectedPaths(nextPaths) {
  const res = await apiReq('PUT', 'admin/protected-paths', { paths: nextPaths });
  if (res && Array.isArray(res.protected_paths)) {
    protectedPaths = res.protected_paths;
    grantsSignature = '';
    if (appMode === 'access') renderAccess(true);
    notice('Super Root protected folders updated');
  }
}

function describeAccessAction(action) {
  switch (action) {
    case 'session_create': return 'Create a new session in this folder';
    case 'session_command': return 'Modify or access this folder from another session';
    case 'file_read': return 'Browse or view files';
    case 'file_write': return 'Edit, upload, rename, or delete files';
    case 'exec': return 'Run a command targeting this folder';
    default: return action || 'Access protected folder';
  }
}

function openSuperrootApprovalModal(req, pendingTotal = 1) {
  if (!req) return;
  const box = el('div', { className: 'sr-modal' });
  const who = req.grant_label ? `${req.grant_label} (@${req.grant_id})` : `@${req.grant_id}`;
  const hero = el('div', { className: 'sr-hero' },
    el('div', { className: 'sr-hero-top' },
      el('span', { className: 'sr-shield' }, svgIcon(['M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z'])),
      el('div', { className: 'sr-hero-title' },
        el('strong', { text: `${who} requests access` }),
        el('small', { text: describeAccessAction(req.action) + (pendingTotal > 1 ? ` · 1 of ${pendingTotal} pending` : '') })
      )
    ),
    el('div', { className: 'sr-path-box' },
      el('span', { className: 'sr-path-label', text: 'Protected Super Root Folder' }),
      el('code', { className: 'sr-path', text: req.path || req.protected_root }),
      req.protected_root && req.path && req.protected_root !== req.path
        ? el('span', { className: 'sr-meta', text: `Root rule: ${req.protected_root}` })
        : null,
      req.detail ? el('span', { className: 'sr-meta', text: req.detail }) : null
    )
  );
  box.append(hero);

  const denyBtn = button('Deny', () => decideAccessRequest(req, 'deny'));
  denyBtn.className = 'danger';
  const viewBtn = button('View Only', () => decideAccessRequest(req, 'read_only'));
  viewBtn.className = 'secondary';
  const fullBtn = button('Allow Full', () => decideAccessRequest(req, 'full'));
  fullBtn.className = 'primary';
  const laterBtn = button('Later', () => {
    dismissedAccessReqIds.add(req.id);
    dialog.close();
  });
  laterBtn.className = 'secondary';

  box.append(el('div', { className: 'sr-actions-3' }, denyBtn, viewBtn, fullBtn));
  box.append(el('div', { className: 'modal-actions' }, laterBtn));

  pane('Super Root Folder Guard', [box], 'superroot-approval', 'modal');
}

function openSuperrootWaitingModal(payload) {
  if (!payload) return;
  activeWaitingReq = {
    id: payload.request_id || payload.id || '',
    path: payload.path || payload.protected_root || '',
    protected_root: payload.protected_root || payload.path || '',
    action: payload.action || '',
    detail: payload.detail || '',
    status: payload.status || 'pending',
    message: payload.message || ''
  };
  renderSuperrootWaitingModal();
}

function onMyAccessRequestsUpdate(list) {
  if (!Array.isArray(list) || !activeWaitingReq) return;
  const matched = list.find(r =>
    (activeWaitingReq.id && r.id === activeWaitingReq.id) ||
    (activeWaitingReq.protected_root && r.protected_root === activeWaitingReq.protected_root)
  );
  if (!matched) return;
  const changed = matched.status !== activeWaitingReq.status;
  activeWaitingReq = { ...activeWaitingReq, ...matched };
  if (dialog.open && dialog.dataset.view === 'superroot-waiting') {
    renderSuperrootWaitingModal();
  }
  if (changed) {
    if (matched.status === 'approved_full') notice(`Super Root granted Full Access to ${matched.protected_root}`);
    else if (matched.status === 'approved_read') notice(`Super Root granted View-Only Access to ${matched.protected_root}`);
    else if (matched.status === 'denied') notice(`Super Root denied access to ${matched.protected_root}`);
  }
}

function renderSuperrootWaitingModal() {
  const req = activeWaitingReq;
  if (!req) return;
  const st = req.status || 'pending';
  const stInfo = st === 'approved_full'
    ? { cls: 'ok', label: 'Full Access Granted — you can retry now' }
    : st === 'approved_read'
      ? { cls: 'ok', label: 'View-Only Access Granted — you can browse now' }
      : st === 'denied'
        ? { cls: 'danger', label: 'Access Denied by Super Root' }
        : { cls: 'pending', label: 'Waiting for Super Root approval…' };

  const box = el('div', { className: 'sr-modal' },
    el('div', { className: 'sr-hero' },
      el('div', { className: 'sr-hero-top' },
        el('span', { className: 'sr-shield' }, svgIcon(['M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z'])),
        el('div', { className: 'sr-hero-title' },
          el('strong', { text: 'Protected Super Root Folder' }),
          el('small', { text: 'An access request has been sent to Super Root. This window updates live once decided.' })
        )
      ),
      el('div', { className: 'sr-path-box' },
        el('span', { className: 'sr-path-label', text: describeAccessAction(req.action) }),
        el('code', { className: 'sr-path', text: req.path || req.protected_root }),
        req.detail ? el('span', { className: 'sr-meta', text: req.detail }) : null
      ),
      el('div', { className: 'sr-status-pill ' + stInfo.cls, text: stInfo.label })
    ),
    el('div', { className: 'modal-actions' },
      Object.assign(button(st === 'pending' ? 'Close' : 'Done', () => dialog.close()), { className: 'primary' })
    )
  );
  pane('Super Root Folder', [box], 'superroot-waiting', 'modal');
}

function onGrantsUpdate(list) {
  if (!Array.isArray(list)) return;
  grants = list;
  grantsLoaded = true;
  updateAccessCountBadge();
  renderSidebar();
  if (appMode === 'access') renderAccess();
}

async function fetchGrants(force = false) {
  if (!isOwner()) return;
  if (grantsLoading && !force) return;
  grantsLoading = true;
  try {
    const rows = await apiReq('GET', 'admin/grants');
    onGrantsUpdate(Array.isArray(rows) ? rows : []);
  } catch (e) {
    if (appMode === 'access') notice(e.message || 'Failed to load access grants');
  } finally {
    grantsLoading = false;
  }
}

function openAccessView() {
  renderAccess(true);
  if (!grantsLoaded || !eventsConnected) fetchGrants(true);
}

function jumpToWorkerSession(workerId) {
  const list = workerLiveSessions(workerId);
  if (!list.length) {
    notice('Worker "' + workerId + '" has no active sessions');
    return;
  }
  list.sort((a, b) => Number(!!b.waiting) - Number(!!a.waiting) || (b.updated || 0) - (a.updated || 0));
  setMode('terminal');
  select(list[0].id);
}

function upsertLocalGrant(g) {
  if (!g || !g.id) return;
  const idx = grants.findIndex(x => x.id === g.id);
  if (idx >= 0) grants[idx] = g;
  else grants = [...grants, g];
  grantsLoaded = true;
  grantsSignature = '';
  updateAccessCountBadge();
  renderSidebar();
  if (appMode === 'access') renderAccess(true);
}

function removeLocalGrant(id) {
  grants = grants.filter(x => x.id !== id);
  grantsSignature = '';
  updateAccessCountBadge();
  renderSidebar();
  if (appMode === 'access') renderAccess(true);
}

async function toggleGrantPause(g) {
  const nextStatus = g.status === 'active' ? 'paused' : 'active';
  const updated = await apiReq('PATCH', 'admin/grants/' + encodeURIComponent(g.id), { status: nextStatus });
  upsertLocalGrant(updated);
  notice(nextStatus === 'paused' ? `Access "${g.label || g.id}" paused` : `Access "${g.label || g.id}" resumed`);
}

async function kickGrant(g) {
  await apiReq('POST', 'admin/grants/' + encodeURIComponent(g.id) + '/kick', {});
  notice(`Disconnected active sessions for "${g.label || g.id}"`);
  if (!eventsConnected) {
    refresh().catch(() => {});
    fetchGrants(true);
  }
}

function confirmDisconnectGrant(g) {
  const desc = el('p', {
    className: 'form-hint',
    text: `All active terminal sessions and connections for "${g.label || g.id}" (@${g.id}) will be closed immediately.`
  });
  const cancelBtn = button('Cancel', () => dialog.close());
  cancelBtn.className = 'secondary';
  const disconnectBtn = button('Disconnect', async () => {
    disconnectBtn.disabled = true;
    try {
      await kickGrant(g);
      dialog.close();
    } catch (err) {
      disconnectBtn.disabled = false;
      notice(err.message || 'Failed to disconnect worker');
    }
  });
  disconnectBtn.className = 'danger';
  const actions = el('div', { className: 'modal-actions' }, cancelBtn, disconnectBtn);
  pane('Disconnect Worker?', [desc, actions], 'access-disconnect', 'modal');
}

function confirmRotateGrant(g) {
  const desc = el('p', {
    className: 'form-hint',
    text: `The previous invite link and token for "${g.label || g.id}" will stop working immediately and active connections will be dropped.`
  });
  const cancelBtn = button('Cancel', () => dialog.close());
  cancelBtn.className = 'secondary';
  const actions = el('div', { className: 'modal-actions' },
    cancelBtn,
    Object.assign(button('Rotate Token', async () => {
      const updated = await apiReq('POST', 'admin/grants/' + encodeURIComponent(g.id) + '/rotate', {});
      upsertLocalGrant(updated);
      notice('Token rotated');
      openInviteModal(updated);
    }), { className: 'primary' })
  );
  pane('Rotate Token?', [desc, actions], 'access-rotate', 'modal');
}

function confirmDeleteGrant(g) {
  const purgeCheck = el('input', { type: 'checkbox' });
  const purgeRow = el('label', { className: 'switch-row' },
    el('span', {},
      document.createTextNode('Delete Linux user and home directory'),
      el('small', { text: 'purge=1: permanently removes /home/srv-u-' + g.id })
    ),
    purgeCheck
  );
  const desc = el('p', {
    className: 'form-hint',
    text: `Worker "${g.label || g.id}" (@${g.id}) will be removed and all active sessions closed.`
  });
  const delBtn = button('Delete Access', async () => {
    delBtn.disabled = true;
    try {
      const q = purgeCheck.checked ? '?purge=1' : '';
      await apiReq('DELETE', 'admin/grants/' + encodeURIComponent(g.id) + q);
      removeLocalGrant(g.id);
      dialog.close();
      notice(`Access "${g.label || g.id}" deleted`);
    } catch (err) {
      delBtn.disabled = false;
      notice(err.message || 'Failed to delete worker');
    }
  });
  delBtn.className = 'danger';
  const cancelBtn = button('Cancel', () => dialog.close());
  cancelBtn.className = 'secondary';
  const actions = el('div', { className: 'modal-actions' }, cancelBtn, delBtn);
  pane('Delete Worker?', [desc, purgeRow, actions], 'access-delete', 'modal');
}

function formatRelativeAge(ts) {
  if (!ts) return 'never';
  const diff = Math.max(0, Math.floor(Date.now() / 1000) - ts);
  if (diff < 60) return 'just now';
  if (diff < 3600) return `${Math.floor(diff / 60)}m ago`;
  if (diff < 86400) return `${Math.floor(diff / 3600)}h ago`;
  return `${Math.floor(diff / 86400)}d ago`;
}

async function issueNewInvite(g) {
  const updated = await apiReq('POST', 'admin/grants/' + encodeURIComponent(g.id) + '/invite', {});
  upsertLocalGrant(updated);
  notice(`New one-time invite created for "${updated.label || updated.id}"`);
  return updated;
}

async function revokeDevice(g, dev) {
  const updated = await apiReq(
    'DELETE',
    'admin/grants/' + encodeURIComponent(g.id) + '/devices/' + encodeURIComponent(dev.id)
  );
  upsertLocalGrant(updated);
  notice(`Revoked device "${dev.name || dev.id}"`);
}

function openInviteModal(g) {
  const box = el('div', { className: 'invite-box' });
  if (g.status !== 'active') {
    box.append(el('div', {
      className: 'invite-warn',
      text: g.status === 'paused'
        ? 'Access is currently paused — resume it so the invite link works.'
        : 'Access is revoked — rotate keys or reactivate access.'
    }));
  }

  const inviteUrl = g.invite_url || '';
  const inviteCode = g.invite_code || '';
  const cliCmd = inviteUrl ? `srv join '${inviteUrl}'` : (g.join_cmd || '');
  const roleLabel = g.full_access ? 'Full Server (Root)' : (g.read_only ? 'Viewer' : 'Developer');

  const hero = el('div', { className: 'invite-hero' });
  if (inviteUrl && inviteCode) {
    const codeRow = el('div', { className: 'invite-code-row' },
      el('span', { className: 'invite-code-pill', text: inviteCode }),
      el('div', { style: 'display:flex;gap:6px;' },
        Object.assign(button('Copy Code', () => copyText(inviteCode)), { className: 'secondary' }),
        Object.assign(button('New Invite', async () => {
          try {
            const fresh = await issueNewInvite(g);
            openInviteModal(fresh);
          } catch (err) {
            notice(err.message || 'Failed to issue invite');
          }
        }), { className: 'secondary' })
      )
    );
    const linkInput = el('input', { type: 'text', readonly: true, 'aria-label': 'One-time invite link' });
    linkInput.value = inviteUrl;
    linkInput.onclick = () => linkInput.select();
    const copyLinkBtn = button('Copy Invite Link', () => copyText(inviteUrl));
    copyLinkBtn.className = 'primary';

    hero.append(
      el('div', { className: 'invite-meta', text: `${roleLabel} · One-time link · ${g.invite_expires_at ? 'Expires ' + formatExpiry(g.invite_expires_at) : '24h TTL'}` }),
      codeRow,
      el('div', { className: 'copy-row' }, linkInput, copyLinkBtn)
    );
  } else {
    const newBtn = button('Generate One-Time Invite Link', async () => {
      newBtn.disabled = true;
      try {
        const fresh = await issueNewInvite(g);
        openInviteModal(fresh);
      } catch (err) {
        newBtn.disabled = false;
        notice(err.message || 'Failed to issue invite');
      }
    });
    newBtn.className = 'primary';
    hero.append(
      el('div', { className: 'invite-meta', text: 'Previous one-time invite has been used or expired. Connected devices stay signed in.' }),
      newBtn
    );
  }
  box.append(hero);

  // Collapsible QR for phone sign-in
  const qrWrap = el('details', { className: 'access-advanced' },
    el('summary', { text: 'Show QR Code (Mobile)' })
  );
  const qrVer = encodeURIComponent(String(inviteCode || g.token_version || g.updated_at || Date.now()));
  const qrPrefix = typeof apiPrefix === 'function' ? apiPrefix() : 'api/';
  const qrImg = el('img', {
    src: `${qrPrefix}admin/grants/${encodeURIComponent(g.id)}/qr.svg?v=${qrVer}`,
    alt: 'Sign-in QR code for ' + g.id,
    width: 184,
    height: 184
  });
  qrWrap.append(el('div', { className: 'qr-stage' }, el('div', { className: 'qr-frame' }, qrImg)));
  box.append(qrWrap);

  // Collapsible CLI / Desktop direct link
  if (cliCmd) {
    const cliInput = el('input', { type: 'text', readonly: true, 'aria-label': 'CLI join command' });
    cliInput.value = cliCmd;
    cliInput.onclick = () => cliInput.select();
    const copyCliBtn = button('Copy', () => copyText(cliCmd));
    copyCliBtn.className = 'secondary';
    box.append(el('details', { className: 'access-advanced' },
      el('summary', { text: 'CLI / Terminal Join' }),
      el('div', { className: 'copy-block' },
        el('div', { className: 'copy-row' }, cliInput, copyCliBtn)
      )
    ));
  }

  const revokeAllBtn = button('Revoke All Devices', () => confirmRotateGrant(g));
  revokeAllBtn.className = 'danger';
  const doneBtn = button('Done', () => dialog.close());
  doneBtn.className = 'primary';
  box.append(el('div', { className: 'modal-actions' }, revokeAllBtn, doneBtn));

  pane('Invite · ' + (g.label || g.id), [box], 'access-invite', 'modal');
}

function availableAgents() {
  const fromCatalog = (catalog?.agents || []).map(a => ({ id: a.id, name: a.name || a.id }));
  if (fromCatalog.length) return fromCatalog;
  return [
    { id: 'claude', name: 'Claude' },
    { id: 'codex', name: 'Codex' },
    { id: 'opencode', name: 'OpenCode' },
    { id: 'jcode', name: 'JCode' }
  ];
}

function openGrantFormModal(existing = null) {
  const isEdit = !!existing;
  const agents = [...availableAgents()];
  if (Array.isArray(existing?.allowed_agents)) {
    for (const id of existing.allowed_agents) {
      if (!agents.some(a => a.id === id)) agents.push({ id, name: id });
    }
  }

  const state = {
    id: existing?.id || '',
    label: existing?.label || '',
    full_access: existing ? !!existing.full_access : false,
    read_only: existing ? !!existing.read_only : false,
    allow_desktop: existing ? existing.allow_desktop !== false : true,
    allow_web: existing ? existing.allow_web !== false : true,
    allow_shell: existing ? !!existing.allow_shell : false,
    all_agents: existing ? existing.allowed_agents == null : true,
    selected_agents: new Set(Array.isArray(existing?.allowed_agents) ? existing.allowed_agents : agents.map(a => a.id)),
    isolated_agents: new Set(Array.isArray(existing?.isolated_agents) ? existing.isolated_agents : []),
    allowed_dirs: Array.isArray(existing?.allowed_dirs) ? [...existing.allowed_dirs] : [],
    max_sessions: existing ? (existing.max_sessions || 0) : 0,
    memory_mb: existing ? (existing.memory_mb || 0) : 0,
    cpu_percent: existing ? (existing.cpu_percent || 0) : 0,
    expiry_mode: existing?.expires_at ? 'keep' : 'never'
  };

  const form = el('form', { className: 'modal-form' });
  const errorBox = el('div', { className: 'form-error', hidden: true });
  const showError = msg => { errorBox.textContent = msg; errorBox.hidden = !msg; };

  // Identity row
  const idInput = el('input', {
    type: 'text',
    placeholder: 'alex',
    autocomplete: 'off',
    autocapitalize: 'off',
    spellcheck: 'false',
    disabled: isEdit,
    'aria-label': 'Worker ID'
  });
  idInput.value = state.id;
  idInput.oninput = () => {
    idInput.value = idInput.value.toLowerCase().replace(/[^a-z0-9_-]/g, '');
    state.id = idInput.value;
    showError('');
  };

  const labelInput = el('input', {
    type: 'text',
    placeholder: 'Alex · frontend',
    autocomplete: 'off',
    'aria-label': 'Display name or note'
  });
  labelInput.value = state.label;
  labelInput.oninput = () => { state.label = labelInput.value; };

  const idRow = el('div', { className: 'form-grid-2' },
    el('div', { className: 'form-section' },
      el('label', { className: 'form-label', text: 'Worker ID (slug)' }),
      idInput,
      el('span', { className: 'form-hint', text: isEdit ? 'Linux user: srv-u-' + state.id : 'Lowercase a-z, digits, - and _ (2-21 chars)' })
    ),
    el('div', { className: 'form-section' },
      el('label', { className: 'form-label', text: 'Name / Label' }),
      labelInput,
      el('span', { className: 'form-hint', text: 'Shown in the sidebar' })
    )
  );

  // Role cards (Viewer / Developer / Full Server)
  const presetBtns = [];
  let activePreset = existing ? (existing.full_access ? 'full' : (existing.read_only ? 'viewer' : 'developer')) : 'developer';
  if (!existing) {
    state.allow_shell = true;
  }
  const presets = [
    {
      key: 'viewer',
      label: 'Viewer',
      desc: 'Read-only access to chosen folders & shared sessions',
      apply() {
        state.full_access = false;
        state.read_only = true;
        state.allow_shell = false;
        state.allow_desktop = true;
        state.allow_web = true;
        state.all_agents = false;
        state.selected_agents = new Set();
        state.max_sessions = 2;
        state.memory_mb = 1024;
        state.cpu_percent = 100;
      }
    },
    {
      key: 'developer',
      label: 'Developer',
      desc: 'Isolated workspace, project folders, AI agents & shell',
      apply() {
        state.full_access = false;
        state.read_only = false;
        state.allow_shell = true;
        state.allow_desktop = true;
        state.allow_web = true;
        state.all_agents = true;
        state.max_sessions = 6;
        state.memory_mb = 4096;
        state.cpu_percent = 200;
      }
    },
    {
      key: 'full',
      label: 'Full Server',
      desc: 'Unrestricted root access & own revocable devices (no Access Control)',
      apply() {
        state.full_access = true;
        state.read_only = false;
        state.allow_shell = true;
        state.allow_desktop = true;
        state.allow_web = true;
        state.all_agents = true;
        state.isolated_agents.clear();
        state.allowed_dirs = [];
        state.max_sessions = 0;
        state.memory_mb = 0;
        state.cpu_percent = 0;
      }
    }
  ];

  // Controls refs to sync after presets
  const chkFullAccess = el('input', { type: 'checkbox' });
  const chkWeb = el('input', { type: 'checkbox' });
  const chkDesktop = el('input', { type: 'checkbox' });
  const chkShell = el('input', { type: 'checkbox' });
  const chkReadOnly = el('input', { type: 'checkbox' });
  const memInput = el('input', { type: 'number', min: 0, max: 131072, step: 256, placeholder: 'unlimited' });
  const cpuInput = el('input', { type: 'number', min: 0, max: 3200, step: 25, placeholder: 'unlimited' });
  const maxSessInput = el('input', { type: 'number', min: 0, max: 64, step: 1, placeholder: 'unlimited' });
  const agentPicker = el('div', { className: 'pill-picker' });
  const isolatedPicker = el('div', { className: 'pill-picker' });
  const sandboxSections = [];

  function paintPresets() {
    for (const { key, btn } of presetBtns) btn.setAttribute('aria-pressed', String(key === activePreset));
  }

  function paintIsolatedPills() {
    const pills = [
      el('button', {
        type: 'button',
        className: 'toggle-pill',
        text: 'Share owner configs (default)',
        'aria-pressed': String(state.isolated_agents.size === 0),
        onclick() {
          state.isolated_agents.clear();
          paintIsolatedPills();
        }
      })
    ];
    for (const a of agents) {
      const pressed = state.isolated_agents.has(a.id);
      pills.push(el('button', {
        type: 'button',
        className: 'toggle-pill',
        text: a.name,
        'aria-pressed': String(pressed),
        onclick() {
          if (state.isolated_agents.has(a.id)) state.isolated_agents.delete(a.id);
          else state.isolated_agents.add(a.id);
          paintIsolatedPills();
        }
      }));
    }
    isolatedPicker.replaceChildren(...pills);
  }

  function paintAgentPills() {
    const pills = [];
    const allBtn = el('button', {
      type: 'button',
      className: 'toggle-pill',
      text: 'All Agents',
      'aria-pressed': String(state.all_agents),
      onclick() {
        state.all_agents = !state.all_agents;
        if (!state.all_agents && state.selected_agents.size === 0) {
          for (const a of agents) state.selected_agents.add(a.id);
        }
        activePreset = '';
        paintPresets();
        paintAgentPills();
      }
    });
    pills.push(allBtn);

    for (const a of agents) {
      const pressed = !state.all_agents && state.selected_agents.has(a.id);
      const pill = el('button', {
        type: 'button',
        className: 'toggle-pill',
        text: a.name,
        'aria-pressed': String(pressed),
        onclick() {
          if (state.all_agents) {
            state.all_agents = false;
            state.selected_agents = new Set([a.id]);
          } else if (state.selected_agents.has(a.id)) {
            state.selected_agents.delete(a.id);
          } else {
            state.selected_agents.add(a.id);
          }
          activePreset = '';
          paintPresets();
          paintAgentPills();
        }
      });
      pills.push(pill);
    }
    agentPicker.replaceChildren(...pills);
  }

  function syncControlsFromState() {
    chkFullAccess.checked = state.full_access;
    chkWeb.checked = state.allow_web;
    chkDesktop.checked = state.allow_desktop;
    chkShell.checked = state.full_access ? true : state.allow_shell;
    chkReadOnly.checked = state.full_access ? false : state.read_only;
    chkShell.disabled = state.full_access;
    chkReadOnly.disabled = state.full_access;
    memInput.value = state.memory_mb ? String(state.memory_mb) : '';
    cpuInput.value = state.cpu_percent ? String(state.cpu_percent) : '';
    maxSessInput.value = state.max_sessions ? String(state.max_sessions) : '';
    for (const sec of sandboxSections) sec.hidden = state.full_access;
    paintAgentPills();
    paintIsolatedPills();
    paintPresets();
  }

  const presetRow = el('div', { className: 'role-grid' });
  for (const p of presets) {
    const btn = el('button', {
      type: 'button',
      className: 'role-card',
      'aria-pressed': String(p.key === activePreset),
      onclick() {
        p.apply();
        activePreset = p.key;
        syncControlsFromState();
      }
    },
      el('strong', { text: p.label }),
      el('small', { text: p.desc })
    );
    presetBtns.push({ key: p.key, btn });
    presetRow.append(btn);
  }

  chkFullAccess.onchange = () => {
    state.full_access = chkFullAccess.checked;
    if (state.full_access) {
      state.read_only = false;
      state.allow_shell = true;
      state.all_agents = true;
      state.isolated_agents.clear();
      state.allowed_dirs = [];
      state.max_sessions = 0;
      state.memory_mb = 0;
      state.cpu_percent = 0;
    }
    activePreset = state.full_access ? 'full' : '';
    syncControlsFromState();
  };
  chkWeb.onchange = () => { state.allow_web = chkWeb.checked; activePreset = ''; paintPresets(); };
  chkDesktop.onchange = () => { state.allow_desktop = chkDesktop.checked; activePreset = ''; paintPresets(); };
  chkShell.onchange = () => { state.allow_shell = chkShell.checked; activePreset = ''; paintPresets(); };
  chkReadOnly.onchange = () => { state.read_only = chkReadOnly.checked; activePreset = ''; paintPresets(); };
  memInput.oninput = () => { state.memory_mb = Math.max(0, parseInt(memInput.value, 10) || 0); };
  cpuInput.oninput = () => { state.cpu_percent = Math.max(0, parseInt(cpuInput.value, 10) || 0); };
  maxSessInput.oninput = () => { state.max_sessions = Math.max(0, parseInt(maxSessInput.value, 10) || 0); };

  const switches = el('div', { className: 'switch-grid' },
    el('label', { className: 'switch-row' },
      el('span', {}, document.createTextNode('Full Access (Root Server)'), el('small', { text: 'Unrestricted root shell, /root, all files & agents, no quotas (Access Control stays owner-only)' })),
      chkFullAccess
    ),
    el('label', { className: 'switch-row' },
      el('span', {}, document.createTextNode('Web & Mobile Panel'), el('small', { text: 'Browser sign-in via invite link or QR' })),
      chkWeb
    ),
    el('label', { className: 'switch-row' },
      el('span', {}, document.createTextNode('Desktop Client (srv join)'), el('small', { text: 'Desktop authentication with Bearer token' })),
      chkDesktop
    ),
    el('label', { className: 'switch-row' },
      el('span', {}, document.createTextNode('Shell Access (bash)'), el('small', { text: 'Allows launching an interactive shell' })),
      chkShell
    ),
    el('label', { className: 'switch-row' },
      el('span', {}, document.createTextNode('Read-only'), el('small', { text: 'Blocks terminal input, launching, and closing sessions' })),
      chkReadOnly
    )
  );

  // Allowed directories editor
  const dirChips = el('div', { className: 'dir-chips' });
  const dirInput = el('input', {
    type: 'text',
    placeholder: '/srv/projects/my-app',
    autocomplete: 'off',
    spellcheck: 'false',
    'aria-label': 'Add allowed folder'
  });

  function paintDirs() {
    const nodes = [el('span', { className: 'chip mono', text: '~ (home)' })];
    state.allowed_dirs.forEach((dir, idx) => {
      const rm = el('button', {
        type: 'button',
        text: '×',
        'aria-label': 'Remove folder ' + dir,
        onclick() {
          state.allowed_dirs.splice(idx, 1);
          paintDirs();
        }
      });
      nodes.push(el('span', { className: 'dir-chip' }, document.createTextNode(dir), rm));
    });
    dirChips.replaceChildren(...nodes);
  }

  function addDir() {
    const val = dirInput.value.trim();
    if (!val) return;
    if (!val.startsWith('/') && !val.startsWith('~')) {
      showError('Enter an absolute path (for example, /srv/projects/app)');
      return;
    }
    if (!state.allowed_dirs.includes(val)) state.allowed_dirs.push(val);
    dirInput.value = '';
    showError('');
    paintDirs();
  }
  dirInput.onkeydown = e => {
    if (e.key === 'Enter') { e.preventDefault(); addDir(); }
  };
  const dirAddBtn = el('button', { type: 'button', text: 'Add', onclick: addDir });

  // Inline visual directory picker (preserves all typed form fields)
  const dirBrowser = el('div', { className: 'inline-dir-browser', hidden: true });
  let browseTicket = 0;
  let browseCur = '/';

  async function loadInlineDirs(p) {
    const seq = ++browseTicket;
    dirBrowser.hidden = false;
    dirBrowser.replaceChildren(el('div', { className: 'sb-empty-hint', text: 'Loading ' + p + '…' }));
    try {
      const res = await apiReq('GET', 'dirs?' + new URLSearchParams({ host: 'local', path: p }));
      if (seq !== browseTicket) return;
      browseCur = res.path || p;
      const topRow = el('div', { className: 'inline-dir-head' },
        el('code', { text: browseCur }),
        Object.assign(button('✓ Add current', () => {
          if (!state.allowed_dirs.includes(browseCur)) state.allowed_dirs.push(browseCur);
          paintDirs();
          dirBrowser.hidden = true;
        }), { className: 'primary' }),
        Object.assign(button('×', () => { dirBrowser.hidden = true; }), { className: 'secondary' })
      );
      const quickRoots = el('div', { className: 'inline-dir-roots' },
        ...['/', '~', '/opt', '/srv', '/var/www', '/home'].map(r => button(r, () => loadInlineDirs(r)))
      );
      const list = el('div', { className: 'inline-dir-list' });
      if (res.parent && res.parent !== browseCur) {
        list.append(button('↑ ' + res.parent, () => loadInlineDirs(res.parent)));
      }
      for (const d of (res.dirs || [])) {
        const next = (browseCur === '/' ? '' : browseCur.replace(/\/$/, '')) + '/' + d;
        list.append(button(d + '/', () => loadInlineDirs(next)));
      }
      if (!list.childNodes.length) {
        list.append(el('div', { className: 'sb-empty-hint', text: 'No subfolders' }));
      }
      dirBrowser.replaceChildren(topRow, quickRoots, list);
    } catch (err) {
      if (seq !== browseTicket) return;
      dirBrowser.replaceChildren(el('div', { className: 'form-error', text: err.message || 'Failed to read directory' }));
    }
  }

  const dirBrowseBtn = el('button', {
    type: 'button',
    className: 'secondary',
    text: 'Browse',
    onclick() {
      if (!dirBrowser.hidden) { dirBrowser.hidden = true; return; }
      loadInlineDirs(state.allowed_dirs[0] || '/');
    }
  });
  paintDirs();

  // Clone permissions from an existing worker (new worker only)
  let cloneSection = null;
  if (!isEdit && grants.length > 0) {
    const cloneSel = el('select', { 'aria-label': 'Clone permissions from worker' },
      el('option', { value: '', text: '— select worker template —' }),
      ...grants.map(g => el('option', { value: g.id, text: (g.label ? g.label + ' (@' + g.id + ')' : '@' + g.id) }))
    );
    cloneSel.onchange = () => {
      const src = grants.find(x => x.id === cloneSel.value);
      if (!src) return;
      state.full_access = !!src.full_access;
      state.read_only = !!src.read_only;
      state.allow_desktop = src.allow_desktop !== false;
      state.allow_web = src.allow_web !== false;
      state.allow_shell = !!src.allow_shell;
      state.all_agents = src.allowed_agents == null;
      state.selected_agents = new Set(Array.isArray(src.allowed_agents) ? src.allowed_agents : agents.map(a => a.id));
      state.isolated_agents = new Set(Array.isArray(src.isolated_agents) ? src.isolated_agents : []);
      state.allowed_dirs = Array.isArray(src.allowed_dirs) ? [...src.allowed_dirs] : [];
      state.max_sessions = src.max_sessions || 0;
      state.memory_mb = src.memory_mb || 0;
      state.cpu_percent = src.cpu_percent || 0;
      activePreset = '';
      syncControlsFromState();
      paintDirs();
      notice('Cloned permissions from "' + (src.label || src.id) + '"');
    };
    cloneSection = el('div', { className: 'form-section' },
      el('label', { className: 'form-label', text: 'Clone permissions from existing worker' }),
      cloneSel
    );
  }

  // Multi-server grant checkboxes (panel mode, new worker only)
  const extraHosts = new Set();
  let multiServerSection = null;
  if (!isEdit && typeof panelMode !== 'undefined' && panelMode && Array.isArray(panelServers)) {
    const otherNodes = panelServers.filter(s => s.is_node && s.host !== activeServer);
    if (otherNodes.length > 0) {
      const pills = el('div', { className: 'pill-picker' });
      for (const srv of otherNodes) {
        const pill = el('button', {
          type: 'button',
          className: 'toggle-pill',
          text: srv.host,
          'aria-pressed': 'false',
          onclick() {
            if (extraHosts.has(srv.host)) extraHosts.delete(srv.host);
            else extraHosts.add(srv.host);
            pill.setAttribute('aria-pressed', String(extraHosts.has(srv.host)));
          }
        });
        pills.append(pill);
      }
      multiServerSection = el('div', { className: 'form-section' },
        el('span', { className: 'form-label', text: 'Also grant access on other servers' }),
        pills,
        el('span', { className: 'form-hint', text: 'Creates the same worker on all selected HTTPS nodes.' })
      );
    }
  }

  // Limits
  const limitsRow = el('div', { className: 'form-grid-3' },
    el('div', { className: 'form-section' },
      el('label', { className: 'form-label', text: 'RAM (MB)' }),
      memInput
    ),
    el('div', { className: 'form-section' },
      el('label', { className: 'form-label', text: 'CPU (%)' }),
      cpuInput
    ),
    el('div', { className: 'form-section' },
      el('label', { className: 'form-label', text: 'Max sessions' }),
      maxSessInput
    )
  );

  // Expiry selector
  const expirySelect = el('select', { 'aria-label': 'Access expiration' });
  const expiryOpts = [
    ...(isEdit && existing.expires_at ? [['keep', 'Keep until ' + formatExpiry(existing.expires_at)]] : []),
    ['never', 'Never'],
    ['24h', '24 hours'],
    ['7d', '7 days'],
    ['30d', '30 days']
  ];
  for (const [val, txt] of expiryOpts) {
    const opt = el('option', { value: val, text: txt });
    expirySelect.append(opt);
  }
  expirySelect.value = state.expiry_mode;
  expirySelect.onchange = () => { state.expiry_mode = expirySelect.value; };

  syncControlsFromState();

  const submitBtn = el('button', { type: 'submit', className: 'primary', text: isEdit ? 'Save Permissions' : 'Create Access' });
  const cancelBtn = el('button', { type: 'button', className: 'secondary', text: 'Cancel', onclick: () => dialog.close() });

  form.onsubmit = async e => {
    e.preventDefault();
    showError('');
    const slug = state.id.trim();
    if (!isEdit && !WORKER_ID_RE.test(slug)) {
      showError('ID must start with a lowercase letter and be 2-21 chars of a-z, 0-9, - or _');
      idInput.focus();
      return;
    }
    if (!state.allow_web && !state.allow_desktop) {
      showError('Enable at least one sign-in channel: Web or Desktop');
      return;
    }
    const nowSec = Math.floor(Date.now() / 1000);
    let expiresAt = existing?.expires_at || 0;
    if (state.expiry_mode === 'never') expiresAt = 0;
    else if (state.expiry_mode === '24h') expiresAt = nowSec + 86400;
    else if (state.expiry_mode === '7d') expiresAt = nowSec + 7 * 86400;
    else if (state.expiry_mode === '30d') expiresAt = nowSec + 30 * 86400;

    const payload = {
      label: state.label.trim(),
      full_access: state.full_access,
      read_only: state.full_access ? false : state.read_only,
      allow_desktop: state.allow_desktop,
      allow_web: state.allow_web,
      allow_shell: state.full_access ? true : state.allow_shell,
      allowed_agents: state.full_access || state.all_agents ? null : Array.from(state.selected_agents),
      isolated_agents: state.full_access ? [] : Array.from(state.isolated_agents),
      allowed_dirs: state.full_access ? [] : state.allowed_dirs,
      max_sessions: state.full_access ? 0 : state.max_sessions,
      memory_mb: state.full_access ? 0 : state.memory_mb,
      cpu_percent: state.full_access ? 0 : state.cpu_percent,
      expires_at: expiresAt
    };

    submitBtn.disabled = true;
    try {
      let result;
      if (isEdit) {
        result = await apiReq('PATCH', 'admin/grants/' + encodeURIComponent(existing.id), payload);
        upsertLocalGrant(result);
        dialog.close();
        notice(`Permissions updated for "${result.label || result.id}"`);
      } else {
        payload.id = slug;
        result = await apiReq('POST', 'admin/grants', payload);
        upsertLocalGrant(result);
        const extraOk = [];
        const extraErr = [];
        for (const h of extraHosts) {
          try {
            await serverApiReq(h, 'POST', 'admin/grants', payload);
            extraOk.push(h);
          } catch (ex) {
            extraErr.push(h + ': ' + (ex.message || 'error'));
          }
        }
        let msg = `Access "${result.label || result.id}" created`;
        if (extraOk.length) msg += ' (+ ' + extraOk.join(', ') + ')';
        if (extraErr.length) msg += ' · Errors: ' + extraErr.join('; ');
        notice(msg);
        openInviteModal(result);
      }
    } catch (err) {
      showError(err.message || 'Save failed');
    } finally {
      submitBtn.disabled = false;
    }
  };

  const agentsSec = el('div', { className: 'form-section' },
    el('span', { className: 'form-label', text: 'Allowed Agents' }),
    agentPicker
  );
  const isolatedSec = el('div', { className: 'form-section' },
    el('span', { className: 'form-label', text: 'Isolated Tools (separate from owner)' }),
    isolatedPicker,
    el('span', { className: 'form-hint', text: 'By default all agents reuse owner configs and tokens. Select only tools that need an isolated environment.' })
  );
  const dirsSec = el('div', { className: 'form-section' },
    el('span', { className: 'form-label', text: 'Extra Allowed Folders' }),
    dirChips,
    el('div', { className: 'dir-add-row' }, dirInput, dirBrowseBtn, dirAddBtn),
    dirBrowser
  );
  const limitsSec = el('div', { className: 'form-section' },
    el('span', { className: 'form-label', text: 'Quotas & Limits (0 = unlimited)' }),
    limitsRow
  );
  sandboxSections.push(agentsSec, isolatedSec, dirsSec, limitsSec);
  syncControlsFromState();

  const advDetails = el('details', { className: 'access-advanced' },
    el('summary', { text: 'Advanced (Channels, Agents, Isolation & Quotas)' }),
    el('div', { style: 'display:grid;gap:12px;' },
      switches,
      agentsSec,
      isolatedSec,
      limitsSec,
      el('div', { className: 'form-section' },
        el('label', { className: 'form-label', text: 'Expiration' }),
        expirySelect
      )
    )
  );

  form.append(
    errorBox,
    el('div', { className: 'form-section' },
      el('span', { className: 'form-label', text: 'Access Role' }),
      presetRow
    ),
    idRow,
    cloneSection,
    dirsSec,
    advDetails,
    multiServerSection,
    el('div', { className: 'modal-actions' }, cancelBtn, submitBtn)
  );

  pane(isEdit ? 'Permissions · ' + (existing.label || existing.id) : 'New Access Grant', [form], 'access-form', 'modal');
  if (!isEdit) idInput.focus();
}

function shareableSessionsForWorker(workerId) {
  return sessions.filter(s => !s.exited && s.worker !== workerId);
}

async function toggleSessionShare(sessionId, grantId, enabled, readOnly) {
  try {
    const res = await apiReq('POST', 'admin/sessions/' + encodeURIComponent(sessionId) + '/shares', {
      grant_id: grantId,
      enabled: !!enabled,
      read_only: !!readOnly
    });
    const nextShares = Array.isArray(res?.shares) ? res.shares : [];
    const target = sessions.find(s => s.id === sessionId);
    if (target) {
      target.shared_with = nextShares;
      target.shared = nextShares.length > 0;
    }
    grantsSignature = '';
    if (appMode === 'access') renderAccess(true);
    const label = enabled ? (readOnly ? 'Shared (View Only)' : 'Shared (Full Control)') : 'Unshared';
    notice(`${label}: @${grantId}`);
  } catch (e) {
    notice('Share update failed: ' + (e.message || e));
  }
}

function buildWorkerCard(g) {
  const st = grantStatusInfo(g);
  const liveList = workerLiveSessions(g.id);
  const liveCount = Math.max(liveList.length, g.sessions || 0);
  const titleText = g.label || g.id;
  const initials = titleText.slice(0, 2);

  const card = el('article', { className: 'worker-card', dataset: { id: g.id, status: st.cls } });

  // Top row: avatar, name + status, live sessions jump button
  const sessionsBtn = el('button', {
    type: 'button',
    className: 'wc-sessions-btn' + (liveCount > 0 ? ' has-live' : ''),
    text: liveCount > 0 ? `● ${liveCount} ${pluralSessions(liveCount)}` : '0 sessions',
    title: liveCount > 0 ? 'Jump to active worker session' : 'No active sessions',
    onclick: () => jumpToWorkerSession(g.id)
  });

  const top = el('div', { className: 'wc-top' },
    el('div', { className: 'wc-ident' },
      el('div', { className: 'wc-avatar', text: initials }),
      el('div', { className: 'wc-names' },
        el('div', { className: 'wc-title-row' },
          el('span', { className: 'wc-title', text: titleText }),
          el('span', { className: 'status-badge ' + st.cls, text: st.label })
        ),
        el('span', { className: 'wc-slug', text: '@' + g.id + (g.stats?.uid ? ' · uid ' + g.stats.uid : '') })
      )
    ),
    sessionsBtn
  );
  card.append(top);

  // Resource metrics / quotas
  const hasStats = !!g.stats;
  const hasLimits = (g.memory_mb > 0) || (g.cpu_percent > 0) || (g.max_sessions > 0);
  if (hasStats || hasLimits) {
    const metrics = el('div', { className: 'wc-metrics' });
    if (hasStats || g.memory_mb > 0) {
      const usedBytes = g.stats?.memory_bytes || 0;
      const limitBytes = g.memory_mb > 0 ? g.memory_mb * 1024 * 1024 : 0;
      const pct = limitBytes > 0 ? Math.min(100, Math.round((usedBytes / limitBytes) * 100)) : 0;
      const ramVal = hasStats
        ? formatBytesMB(usedBytes) + (g.memory_mb > 0 ? ' / ' + formatLimitMB(g.memory_mb) : '')
        : 'Limit ' + formatLimitMB(g.memory_mb);
      metrics.append(el('div', { className: 'wc-metric-row' },
        el('span', { className: 'wc-metric-label', text: 'RAM' }),
        el('span', { className: 'wc-metric-val', text: ramVal })
      ));
      if (limitBytes > 0) {
        const fillCls = pct >= 90 ? 'hot' : pct >= 70 ? 'warn' : '';
        const fill = el('div', { className: 'meter-fill ' + fillCls });
        fill.style.width = (hasStats ? Math.max(pct, usedBytes > 0 ? 3 : 0) : 0) + '%';
        metrics.append(el('div', { className: 'meter' }, fill));
      }
    }
    const cpuParts = [];
    if (hasStats) cpuParts.push('CPU ' + formatCPUTime(g.stats.cpu_usec));
    if (g.cpu_percent > 0) cpuParts.push('quota ' + g.cpu_percent + '%');
    if (g.max_sessions > 0) cpuParts.push('up to ' + g.max_sessions + ' sess.');
    if (cpuParts.length) {
      metrics.append(el('div', { className: 'wc-metric-row' },
        el('span', { className: 'wc-metric-label', text: 'Resources' }),
        el('span', { className: 'wc-metric-val', text: cpuParts.join(' · ') })
      ));
    }
    card.append(metrics);
  }

  // Permission, Agent & Folder chips
  const chips = el('div', { className: 'wc-chips' });
  if (g.full_access) chips.append(el('span', { className: 'chip warn', text: 'Full Access (Root)' }));
  if (g.read_only) chips.append(el('span', { className: 'chip warn', text: 'Read-only' }));
  if (g.allow_web) chips.append(el('span', { className: 'chip', text: 'Web' }));
  if (g.allow_desktop) chips.append(el('span', { className: 'chip', text: 'Desktop' }));
  if (g.allow_shell) chips.append(el('span', { className: 'chip accent', text: 'Shell' }));

  if (g.full_access) {
    chips.append(el('span', { className: 'chip accent', text: 'All Agents' }));
    chips.append(el('span', { className: 'chip mono', text: '/ (root)' }));
    chips.append(el('span', { className: 'chip', text: 'Unlimited' }));
  } else {
    if (g.allowed_agents == null) {
      chips.append(el('span', { className: 'chip accent', text: 'All Agents' }));
    } else if (g.allowed_agents.length === 0) {
      chips.append(el('span', { className: 'chip', text: 'No Agents' }));
    } else {
      for (const a of g.allowed_agents) {
        chips.append(el('span', { className: 'chip accent', text: a }));
      }
    }
    if (Array.isArray(g.isolated_agents) && g.isolated_agents.length > 0) {
      chips.append(el('span', { className: 'chip warn', text: 'Isolated: ' + g.isolated_agents.join(', ') }));
    }

    chips.append(el('span', { className: 'chip mono', text: '~' }));
    if (Array.isArray(g.allowed_dirs)) {
      for (const dir of g.allowed_dirs) {
        chips.append(el('span', { className: 'chip mono', text: dir }));
      }
    }
  }
  if (g.expires_at > 0) {
    chips.append(el('span', { className: 'chip', text: 'Until ' + formatExpiry(g.expires_at) }));
  }
  card.append(chips);

  // Approved Super Root folder overrides (1-click revoke)
  if (Array.isArray(g.path_grants) && g.path_grants.length > 0) {
    const pgBox = el('div', { className: 'wc-devices' },
      el('div', { className: 'wc-devices-head', text: `Super Root Folder Overrides (${g.path_grants.length})` })
    );
    for (const pg of g.path_grants) {
      const revBtn = button('Revoke', async () => {
        revBtn.disabled = true;
        try {
          await revokeGrantPath(g, pg.path);
        } catch (err) {
          revBtn.disabled = false;
          notice(err.message || 'Failed to revoke folder access');
        }
      });
      revBtn.className = 'wc-btn danger';
      pgBox.append(el('div', { className: 'wc-device-row' },
        el('div', { className: 'wc-device-meta' },
          el('span', { className: 'wc-device-name mono', text: pg.path }),
          el('span', { className: 'chip ' + (pg.mode === 'full' ? 'warn' : 'accent'), text: pg.mode === 'full' ? 'Full' : 'View Only' })
        ),
        revBtn
      ));
    }
    card.append(pgBox);
  }

  // Connected devices (with 1-click per-device revoke)
  if (Array.isArray(g.devices) && g.devices.length > 0) {
    const devBox = el('div', { className: 'wc-devices' },
      el('div', { className: 'wc-devices-head', text: `Devices (${g.devices.length})` })
    );
    for (const dev of g.devices) {
      const revBtn = button('Revoke', async () => {
        revBtn.disabled = true;
        try {
          await revokeDevice(g, dev);
        } catch (err) {
          revBtn.disabled = false;
          notice(err.message || 'Failed to revoke device');
        }
      });
      revBtn.className = 'wc-btn danger';
      devBox.append(el('div', { className: 'wc-device-row' },
        el('div', { className: 'wc-device-meta' },
          el('span', { className: 'wc-device-name', text: dev.name || dev.id }),
          el('span', { className: 'wc-device-sub', text: `${dev.channel} · ${formatRelativeAge(dev.last_seen || dev.created_at)}` })
        ),
        revBtn
      ));
    }
    card.append(devBox);
  }

  // Live named sessions of this worker (1-click open, rename, close)
  if (liveList.length > 0) {
    const liveBox = el('div', { className: 'wc-live-sessions' });
    for (const s of liveList) {
      const openRow = button('', () => { setMode('terminal'); select(s.id); });
      openRow.className = 'wc-live-open';
      openRow.append(
        el('i', { className: dotClass(status(s)) }),
        el('span', { className: 'wc-live-name', text: title(s) }),
        el('small', { text: s.dir.split('/').filter(Boolean).pop() || s.dir })
      );
      const renBtn = button('', () => renameSessionModal(s));
      renBtn.className = 'wc-btn';
      renBtn.title = 'Rename chat';
      renBtn.setAttribute('aria-label', 'Rename ' + title(s));
      renBtn.append(ico('edit'));
      const killBtn = button('', () => confirmAction('close', s));
      killBtn.className = 'wc-btn danger';
      killBtn.title = 'Close chat';
      killBtn.setAttribute('aria-label', 'Close ' + title(s));
      killBtn.append(ico('close'));
      liveBox.append(el('div', { className: 'wc-live-row' }, openRow, renBtn, killBtn));
    }
    card.append(liveBox);
  }

  // Per-session visibility sharing controls (let owner share any session with this worker in 1 click)
  const shareable = shareableSessionsForWorker(g.id);
  if (shareable.length) {
    const shareBox = el('div', { className: 'wc-live' },
      el('div', { className: 'wc-live-hd', text: 'Session Visibility · Share with @' + g.id })
    );
    for (const s of shareable) {
      const entry = Array.isArray(s.shared_with) ? s.shared_with.find(x => x.grant_id === g.id) : null;
      const isShared = !!entry;
      const isRo = !!entry?.read_only;
      const info = el('span', {
        className: 'wc-live-open',
        text: `${title(s)} · ${s.agent || 'shell'}`
      });
      if (isShared) {
        const modeBtn = button(isRo ? 'View Only' : 'Full Control', () => toggleSessionShare(s.id, g.id, true, !isRo));
        modeBtn.className = 'wc-btn ' + (isRo ? 'warn' : 'ok');
        modeBtn.title = 'Click to toggle Full Control / View Only';
        const revBtn = button('Unshare', () => toggleSessionShare(s.id, g.id, false, false));
        revBtn.className = 'wc-btn danger';
        shareBox.append(el('div', { className: 'wc-live-row' }, info, modeBtn, revBtn));
      } else {
        const fullBtn = button('Share', () => toggleSessionShare(s.id, g.id, true, false));
        fullBtn.className = 'wc-btn accent';
        fullBtn.title = 'Share interactively (worker sees it as their own)';
        const roBtn = button('RO', () => toggleSessionShare(s.id, g.id, true, true));
        roBtn.className = 'wc-btn';
        roBtn.title = 'Share as View Only';
        shareBox.append(el('div', { className: 'wc-live-row' }, info, fullBtn, roBtn));
      }
    }
    card.append(shareBox);
  }

  // 1-click actions bar
  const isPaused = g.status !== 'active';
  const pauseBtn = button(isPaused ? 'Resume' : 'Pause', () => toggleGrantPause(g));
  pauseBtn.className = 'wc-btn ' + (isPaused ? 'ok' : 'warn');

  const kickBtn = button('Disconnect', () => confirmDisconnectGrant(g));
  kickBtn.className = 'wc-btn';
  kickBtn.title = 'Disconnect all active sessions for this worker';

  const editBtn = button('Edit', () => openGrantFormModal(g));
  editBtn.className = 'wc-btn';

  const qrBtn = button(g.invite_code ? 'Invite' : 'New Invite', () => openInviteModal(g));
  qrBtn.className = 'wc-btn accent';

  const rotBtn = button('Rotate', () => confirmRotateGrant(g));
  rotBtn.className = 'wc-btn';

  const delBtn = button('Delete', () => confirmDeleteGrant(g));
  delBtn.className = 'wc-btn danger';

  card.append(el('div', { className: 'wc-actions' }, pauseBtn, kickBtn, editBtn, qrBtn, rotBtn, delBtn));
  return card;
}

function pluralSessions(n) {
  return n === 1 ? 'session' : 'sessions';
}

function renderAccess(force = false) {
  const root = $('access-view');
  const inPanel = typeof panelMode !== 'undefined' && panelMode;
  if (!root || (!isOwner() && !inPanel)) return;

  const liveKey = grants.map(g => [g.id, workerLiveSessions(g.id).map(s => [s.id, s.name || '', status(s)])]);
  const shareKey = sessions.filter(s => !s.exited).map(s => [s.id, s.name || '', s.worker || '', s.shared_with || []]);
  const sig = JSON.stringify([inPanel ? activeServer : '', grantsLoaded, grants, accessRequests, protectedPaths, liveKey, shareKey, inPanel ? panelServers.map(s => [s.host, s.is_node, s.reachable]) : []]);
  if (!force && sig === grantsSignature) return;
  grantsSignature = sig;

  const keepScroll = root.scrollTop;
  const activeWorkers = grants.filter(g => g.status === 'active').length;
  const totalLive = sessions.filter(s => !s.exited && !!s.worker).length;

  const wrap = el('div', { className: 'access-wrap' });

  // Multi-server switcher bar in srv panel mode
  if (inPanel) {
    const bar = el('div', { className: 'access-server-bar' });
    for (const s of panelServers) {
      const btn = button(s.host + (s.is_node ? '' : ' · SSH'), () => switchServer(s.host));
      btn.className = 'toggle-pill';
      btn.setAttribute('aria-pressed', String(s.host === activeServer));
      bar.append(btn);
    }
    const addSrv = button('+ Add Server', () => openAddServerModal());
    addSrv.className = 'secondary';
    bar.append(addSrv);
    wrap.append(bar);
  }

  if (inPanel && !isOwner()) {
    const curSrv = panelServers.find(s => s.host === activeServer);
    const cta = button(
      curSrv && !curSrv.is_node ? 'Set up HTTPS node on ' + curSrv.host : '+ Add Server',
      () => openAddServerModal(curSrv ? curSrv.host : '', curSrv ? curSrv.host : '')
    );
    cta.className = 'primary';
    wrap.append(el('div', { className: 'access-empty' },
      el('div', { className: 'access-empty-icon' }, svgIcon(['M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z'])),
      el('h2', { text: activeServer === 'local-pc' ? 'Select a server to manage access' : 'This server is currently SSH-only' }),
      el('p', { text: 'Worker management, QR invites, and RAM/CPU quotas are available on SRV HTTPS nodes. Set up the node in 1 click with Smart Onboarding.' }),
      cta
    ));
    root.replaceChildren(wrap);
    root.scrollTop = keepScroll;
    return;
  }

  const newBtn = button('+ New Access', () => openGrantFormModal(null));
  newBtn.className = 'primary';
  const refreshBtn = button('↻ Refresh', () => { fetchGrants(true); fetchAccessRequests(); });
  refreshBtn.className = 'secondary';

  const header = el('div', { className: 'access-header' },
    el('div', { className: 'access-title-group' },
      el('h1', { text: 'Access Control' + (inPanel && activeServer ? ' · ' + activeServer : '') }),
      el('div', { className: 'access-stats' },
        el('span', { className: 'stat-pill ok' }, document.createTextNode('Active workers: '), el('strong', { text: `${activeWorkers} / ${grants.length}` })),
        el('span', { className: 'stat-pill' }, document.createTextNode('Team sessions: '), el('strong', { text: String(totalLive) }))
      )
    ),
    el('div', { className: 'access-header-actions' }, refreshBtn, newBtn)
  );
  wrap.append(header);

  // Pending Super Root folder requests banner
  const pendingReqs = accessRequests.filter(r => r.status === 'pending');
  if (pendingReqs.length > 0) {
    const reqBox = el('div', { className: 'sr-pending-box' },
      el('div', { className: 'sr-pending-head' },
        el('strong', { text: `Pending Super Root Requests (${pendingReqs.length})` }),
        el('small', { text: 'Approve View Only, Full Access, or Deny' })
      )
    );
    for (const req of pendingReqs) {
      const who = req.grant_label ? `${req.grant_label} (@${req.grant_id})` : `@${req.grant_id}`;
      const dBtn = button('Deny', () => decideAccessRequest(req, 'deny'));
      dBtn.className = 'wc-btn danger';
      const vBtn = button('View Only', () => decideAccessRequest(req, 'read_only'));
      vBtn.className = 'wc-btn';
      const fBtn = button('Allow Full', () => decideAccessRequest(req, 'full'));
      fBtn.className = 'wc-btn ok';
      reqBox.append(el('div', { className: 'sr-pending-row' },
        el('div', { className: 'sr-pending-info' },
          el('strong', { text: who }),
          el('code', { text: req.path || req.protected_root }),
          el('small', { text: describeAccessAction(req.action) + (req.detail ? ' · ' + req.detail : '') })
        ),
        el('div', { className: 'sr-pending-btns' }, dBtn, vBtn, fBtn)
      ));
    }
    wrap.append(reqBox);
  }

  // Protected Super Root folders bar
  if (protectedPaths.length > 0 || grantsLoaded) {
    const addPathInput = el('input', {
      type: 'text',
      placeholder: '/root/secret-project',
      autocomplete: 'off',
      spellcheck: 'false',
      'aria-label': 'Add protected Super Root folder'
    });
    const addPathAction = async () => {
      const p = addPathInput.value.trim();
      if (!p) return;
      const next = Array.from(new Set([...protectedPaths, p]));
      addPathInput.value = '';
      await saveProtectedPaths(next);
    };
    addPathInput.onkeydown = e => { if (e.key === 'Enter') { e.preventDefault(); addPathAction(); } };
    const addPathBtn = button('+ Protect', addPathAction);
    addPathBtn.className = 'secondary';
    const chipsWrap = el('div', { className: 'sr-path-chips' },
      ...protectedPaths.map(p => el('span', { className: 'sr-path-chip' },
        el('code', { text: p }),
        el('button', {
          type: 'button',
          title: 'Remove protection from ' + p,
          text: '×',
          onclick: () => saveProtectedPaths(protectedPaths.filter(x => x !== p))
        })
      ))
    );
    wrap.append(el('div', { className: 'sr-protected-box' },
      el('div', { className: 'sr-protected-head' },
        el('strong', { text: 'Super Root Protected Folders' }),
        el('small', { text: 'Even Full Server teammates must ask your approval to open or modify these folders.' })
      ),
      chipsWrap,
      el('div', { className: 'dir-add-row' }, addPathInput, addPathBtn)
    ));
  }

  if (!grantsLoaded && grantsLoading) {
    wrap.append(el('div', { className: 'access-empty' },
      el('h2', { text: 'Loading access grants…' })
    ));
  } else if (grants.length === 0) {
    const firstBtn = button('+ Create First Access', () => openGrantFormModal(null));
    firstBtn.className = 'primary';
    wrap.append(el('div', { className: 'access-empty' },
      el('div', { className: 'access-empty-icon' }, svgIcon(['M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z'])),
      el('h2', { text: 'No access grants yet' }),
      el('p', { text: 'Create an isolated worker for a teammate with directory restrictions, allowed agents, RAM/CPU limits, and instant QR or srv join onboarding.' }),
      firstBtn
    ));
  } else {
    const grid = el('div', { className: 'worker-grid' }, ...grants.map(buildWorkerCard));
    wrap.append(grid);
  }

  root.replaceChildren(wrap);
  root.scrollTop = keepScroll;
}
