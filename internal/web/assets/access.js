'use strict';

// Owner-only «Доступы» Access Control Center.
// Strictly uses DOM node creation + textContent for XSS safety.
let grants = [];
let grantsLoaded = false;
let grantsLoading = false;
let grantsSignature = '';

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
  if (g.status === 'revoked') return { cls: 'revoked', label: 'Отозван' };
  if (g.status === 'paused') return { cls: 'paused', label: 'Пауза' };
  if (expired) return { cls: 'revoked', label: 'Истёк' };
  return { cls: 'active', label: 'Активен' };
}

function formatBytesMB(bytes) {
  if (!bytes || bytes <= 0) return '0 МБ';
  const mb = bytes / (1024 * 1024);
  if (mb >= 1024) return (mb / 1024).toFixed(1) + ' ГБ';
  if (mb >= 10) return Math.round(mb) + ' МБ';
  return mb.toFixed(1) + ' МБ';
}

function formatLimitMB(mb) {
  if (!mb || mb <= 0) return '';
  if (mb >= 1024 && mb % 1024 === 0) return (mb / 1024) + ' ГБ';
  if (mb >= 1024) return (mb / 1024).toFixed(1) + ' ГБ';
  return mb + ' МБ';
}

function formatCPUTime(usec) {
  if (!usec || usec <= 0) return '0с';
  const sec = usec / 1e6;
  if (sec < 60) return sec.toFixed(sec < 10 ? 1 : 0) + 'с';
  const min = Math.floor(sec / 60);
  const rem = Math.round(sec % 60);
  if (min < 60) return min + 'м ' + rem + 'с';
  const hr = Math.floor(min / 60);
  return hr + 'ч ' + (min % 60) + 'м';
}

function formatExpiry(ts) {
  if (!ts || ts <= 0) return '';
  const d = new Date(ts * 1000);
  const pad = n => String(n).padStart(2, '0');
  return `${pad(d.getDate())}.${pad(d.getMonth() + 1)}.${d.getFullYear()} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

function workerLiveSessions(workerId) {
  return sessions.filter(s => !s.exited && s.worker === workerId);
}

function updateAccessCountBadge() {
  const badge = $('nav-access-count');
  if (!badge) return;
  const activeCount = grants.filter(g => g.status === 'active').length;
  badge.textContent = String(activeCount);
  badge.hidden = !grantsLoaded && grants.length === 0;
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
    if (appMode === 'access') notice(e.message || 'Не удалось загрузить доступы');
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
    notice('У воркера «' + workerId + '» сейчас нет активных сессий');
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
  notice(nextStatus === 'paused' ? `Доступ «${g.label || g.id}» приостановлен` : `Доступ «${g.label || g.id}» включён`);
}

async function kickGrant(g) {
  await apiReq('POST', 'admin/grants/' + encodeURIComponent(g.id) + '/kick', {});
  notice(`Активные сессии «${g.label || g.id}» отключены`);
  if (!eventsConnected) {
    refresh().catch(() => {});
    fetchGrants(true);
  }
}

function confirmRotateGrant(g) {
  const desc = el('p', {
    className: 'form-hint',
    text: `Старая ссылка и токен воркера «${g.label || g.id}» перестанут работать мгновенно, активные подключения будут разорваны.`
  });
  const actions = el('div', { className: 'modal-actions' },
    button('Отмена', () => dialog.close()),
    Object.assign(button('Перевыпустить токен', async () => {
      const updated = await apiReq('POST', 'admin/grants/' + encodeURIComponent(g.id) + '/rotate', {});
      upsertLocalGrant(updated);
      notice('Токен перевыпущен');
      openInviteModal(updated);
    }), { className: 'primary' })
  );
  pane('Перевыпустить токен?', [desc, actions], 'access-rotate', 'modal');
}

function confirmDeleteGrant(g) {
  const purgeCheck = el('input', { type: 'checkbox' });
  const purgeRow = el('label', { className: 'switch-row' },
    el('span', {},
      document.createTextNode('Удалить Linux-пользователя и домашнюю папку'),
      el('small', { text: 'Параметр purge=1: удалит /home/srv-u-' + g.id + ' без возможности восстановления' })
    ),
    purgeCheck
  );
  const desc = el('p', {
    className: 'form-hint',
    text: `Воркер «${g.label || g.id}» (@${g.id}) будет удалён, а его текущие сессии закрыты.`
  });
  const delBtn = button('Удалить доступ', async () => {
    const q = purgeCheck.checked ? '?purge=1' : '';
    await apiReq('DELETE', 'admin/grants/' + encodeURIComponent(g.id) + q);
    removeLocalGrant(g.id);
    dialog.close();
    notice(`Доступ «${g.label || g.id}» удалён`);
  });
  delBtn.className = 'danger';
  const cancelBtn = button('Отмена', () => dialog.close());
  cancelBtn.className = 'secondary';
  const actions = el('div', { className: 'modal-actions' }, cancelBtn, delBtn);
  pane('Удалить воркера?', [desc, purgeRow, actions], 'access-delete', 'modal');
}

function openInviteModal(g) {
  const box = el('div', { className: 'invite-box' });
  if (g.status !== 'active') {
    box.append(el('div', {
      className: 'invite-warn',
      text: g.status === 'paused'
        ? 'Доступ сейчас на паузе — включите его, чтобы ссылка и команда заработали.'
        : 'Доступ отозван — перевыпустите токен или активируйте доступ.'
    }));
  }

  const qrVer = encodeURIComponent(String(g.token_version || g.updated_at || Date.now()));
  const qrPrefix = typeof apiPrefix === 'function' ? apiPrefix() : 'api/';
  const qrImg = el('img', {
    src: `${qrPrefix}admin/grants/${encodeURIComponent(g.id)}/qr.svg?v=${qrVer}`,
    alt: 'QR-код для входа ' + g.id,
    width: 196,
    height: 196
  });
  const qrFrame = el('div', { className: 'qr-frame' }, qrImg);
  box.append(el('div', { className: 'qr-stage' }, qrFrame));

  const webUrl = g.web_url || '';
  const joinCmd = g.join_cmd || (webUrl ? `srv join '${webUrl}'` : '');
  const installCmd = g.install_cmd || (webUrl ? `curl -fsSL https://get.95.133.236.222.sslip.io/install.sh | SRV_JOIN_URL='${webUrl}' sh` : '');
  const installWinCmd = g.install_win_cmd || (webUrl ? `$env:SRV_JOIN_URL='${webUrl}'; irm https://get.95.133.236.222.sslip.io/install.ps1 | iex` : '');

  if (installCmd) {
    const instInput = el('input', { type: 'text', readonly: true, 'aria-label': 'Установка и вход (Linux/macOS)' });
    instInput.value = installCmd;
    instInput.onclick = () => instInput.select();
    const copyInstBtn = button('Копировать', () => copyText(installCmd));
    copyInstBtn.className = 'primary';
    box.append(el('div', { className: 'copy-block' },
      el('label', { text: 'Установка + вход (Linux / macOS — 1 команда)' }),
      el('div', { className: 'copy-row' }, instInput, copyInstBtn)
    ));
  }
  if (installWinCmd) {
    const winInput = el('input', { type: 'text', readonly: true, 'aria-label': 'Установка и вход (Windows PowerShell)' });
    winInput.value = installWinCmd;
    winInput.onclick = () => winInput.select();
    const copyWinBtn = button('Копировать', () => copyText(installWinCmd));
    copyWinBtn.className = 'secondary';
    box.append(el('div', { className: 'copy-block' },
      el('label', { text: 'Установка + вход (Windows PowerShell)' }),
      el('div', { className: 'copy-row' }, winInput, copyWinBtn)
    ));
  }
  if (webUrl) {
    const urlInput = el('input', { type: 'text', readonly: true, 'aria-label': 'Ссылка для телефона' });
    urlInput.value = webUrl;
    urlInput.onclick = () => urlInput.select();
    const copyUrlBtn = button('Копировать', () => copyText(webUrl));
    copyUrlBtn.className = 'primary';
    box.append(el('div', { className: 'copy-block' },
      el('label', { text: 'Ссылка для телефона / браузера' }),
      el('div', { className: 'copy-row' }, urlInput, copyUrlBtn)
    ));
  }

  if (joinCmd) {
    const cmdInput = el('input', { type: 'text', readonly: true, 'aria-label': 'Команда для ПК' });
    cmdInput.value = joinCmd;
    cmdInput.onclick = () => cmdInput.select();
    const copyCmdBtn = button('Копировать', () => copyText(joinCmd));
    copyCmdBtn.className = 'secondary';
    box.append(el('div', { className: 'copy-block' },
      el('label', { text: 'Команда для ПК (srv join)' }),
      el('div', { className: 'copy-row' }, cmdInput, copyCmdBtn)
    ));
  }

  box.append(el('p', {
    className: 'form-hint',
    text: 'Сканируйте QR на телефоне или выполните команду на ПК. При перевыпуске старый ключ отключается мгновенно.'
  }));

  const rotateBtn = button('Перевыпустить', () => confirmRotateGrant(g));
  rotateBtn.className = 'secondary';
  const doneBtn = button('Готово', () => dialog.close());
  doneBtn.className = 'primary';
  box.append(el('div', { className: 'modal-actions' }, rotateBtn, doneBtn));

  pane('Подключение · ' + (g.label || g.id), [box], 'access-invite', 'modal');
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
    placeholder: 'vasya',
    autocomplete: 'off',
    autocapitalize: 'off',
    spellcheck: 'false',
    disabled: isEdit,
    'aria-label': 'ID воркера'
  });
  idInput.value = state.id;
  idInput.oninput = () => {
    idInput.value = idInput.value.toLowerCase().replace(/[^a-z0-9_-]/g, '');
    state.id = idInput.value;
    showError('');
  };

  const labelInput = el('input', {
    type: 'text',
    placeholder: 'Вася · фронтенд',
    autocomplete: 'off',
    'aria-label': 'Имя или заметка'
  });
  labelInput.value = state.label;
  labelInput.oninput = () => { state.label = labelInput.value; };

  const idRow = el('div', { className: 'form-grid-2' },
    el('div', { className: 'form-section' },
      el('label', { className: 'form-label', text: 'ID воркера (slug)' }),
      idInput,
      el('span', { className: 'form-hint', text: isEdit ? 'Linux: srv-u-' + state.id : 'Латиница a-z, цифры, - и _ (2–21 симв.)' })
    ),
    el('div', { className: 'form-section' },
      el('label', { className: 'form-label', text: 'Имя / метка' }),
      labelInput,
      el('span', { className: 'form-hint', text: 'Отображается в боковой панели' })
    )
  );

  // Role presets
  const presetBtns = [];
  let activePreset = '';
  const presets = [
    {
      key: 'agents',
      label: 'Агенты',
      apply() {
        state.read_only = false;
        state.allow_shell = false;
        state.allow_desktop = true;
        state.allow_web = true;
        state.all_agents = true;
        state.max_sessions = 0;
        state.memory_mb = 0;
        state.cpu_percent = 0;
      }
    },
    {
      key: 'full',
      label: 'Полный доступ',
      apply() {
        state.read_only = false;
        state.allow_shell = true;
        state.allow_desktop = true;
        state.allow_web = true;
        state.all_agents = true;
        state.max_sessions = 0;
        state.memory_mb = 0;
        state.cpu_percent = 0;
      }
    },
    {
      key: 'readonly',
      label: 'Только просмотр',
      apply() {
        state.read_only = true;
        state.allow_shell = false;
        state.allow_desktop = true;
        state.allow_web = true;
        state.all_agents = false;
        state.selected_agents = new Set();
        state.max_sessions = 0;
      }
    }
  ];

  // Controls refs to sync after presets
  const chkWeb = el('input', { type: 'checkbox' });
  const chkDesktop = el('input', { type: 'checkbox' });
  const chkShell = el('input', { type: 'checkbox' });
  const chkReadOnly = el('input', { type: 'checkbox' });
  const memInput = el('input', { type: 'number', min: 0, max: 131072, step: 256, placeholder: 'без лимита' });
  const cpuInput = el('input', { type: 'number', min: 0, max: 3200, step: 25, placeholder: 'без лимита' });
  const maxSessInput = el('input', { type: 'number', min: 0, max: 64, step: 1, placeholder: 'без лимита' });
  const agentPicker = el('div', { className: 'pill-picker' });
  const isolatedPicker = el('div', { className: 'pill-picker' });

  function paintPresets() {
    for (const { key, btn } of presetBtns) btn.setAttribute('aria-pressed', String(key === activePreset));
  }

  function paintIsolatedPills() {
    const pills = [
      el('button', {
        type: 'button',
        className: 'toggle-pill',
        text: 'Всё моё (по умолчанию)',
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
      text: 'Все агенты',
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
    chkWeb.checked = state.allow_web;
    chkDesktop.checked = state.allow_desktop;
    chkShell.checked = state.allow_shell;
    chkReadOnly.checked = state.read_only;
    memInput.value = state.memory_mb ? String(state.memory_mb) : '';
    cpuInput.value = state.cpu_percent ? String(state.cpu_percent) : '';
    maxSessInput.value = state.max_sessions ? String(state.max_sessions) : '';
    paintAgentPills();
    paintIsolatedPills();
    paintPresets();
  }

  const presetRow = el('div', { className: 'preset-row' });
  for (const p of presets) {
    const btn = el('button', {
      type: 'button',
      className: 'preset-btn',
      text: p.label,
      'aria-pressed': 'false',
      onclick() {
        p.apply();
        activePreset = p.key;
        syncControlsFromState();
      }
    });
    presetBtns.push({ key: p.key, btn });
    presetRow.append(btn);
  }

  chkWeb.onchange = () => { state.allow_web = chkWeb.checked; activePreset = ''; paintPresets(); };
  chkDesktop.onchange = () => { state.allow_desktop = chkDesktop.checked; activePreset = ''; paintPresets(); };
  chkShell.onchange = () => { state.allow_shell = chkShell.checked; activePreset = ''; paintPresets(); };
  chkReadOnly.onchange = () => { state.read_only = chkReadOnly.checked; activePreset = ''; paintPresets(); };
  memInput.oninput = () => { state.memory_mb = Math.max(0, parseInt(memInput.value, 10) || 0); };
  cpuInput.oninput = () => { state.cpu_percent = Math.max(0, parseInt(cpuInput.value, 10) || 0); };
  maxSessInput.oninput = () => { state.max_sessions = Math.max(0, parseInt(maxSessInput.value, 10) || 0); };

  const switches = el('div', { className: 'switch-grid' },
    el('label', { className: 'switch-row' },
      el('span', {}, document.createTextNode('Веб-панель и телефон'), el('small', { text: 'Вход в браузере по ссылке / QR' })),
      chkWeb
    ),
    el('label', { className: 'switch-row' },
      el('span', {}, document.createTextNode('ПК-клиент (srv join)'), el('small', { text: 'Подключение с десктопа по Bearer-токену' })),
      chkDesktop
    ),
    el('label', { className: 'switch-row' },
      el('span', {}, document.createTextNode('Доступ к шеллу (bash)'), el('small', { text: 'Разрешает запуск интерактивного шелла' })),
      chkShell
    ),
    el('label', { className: 'switch-row' },
      el('span', {}, document.createTextNode('Только просмотр (read-only)'), el('small', { text: 'Запрещает ввод, создание и закрытие сессий' })),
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
    'aria-label': 'Добавить разрешённую папку'
  });

  function paintDirs() {
    const nodes = [el('span', { className: 'chip mono', text: '~ (домашняя)' })];
    state.allowed_dirs.forEach((dir, idx) => {
      const rm = el('button', {
        type: 'button',
        text: '×',
        'aria-label': 'Убрать папку ' + dir,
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
      showError('Укажите абсолютный путь (например, /srv/projects/app)');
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
  const dirAddBtn = el('button', { type: 'button', text: 'Добавить', onclick: addDir });

  // Inline visual directory picker (preserves all typed form fields)
  const dirBrowser = el('div', { className: 'inline-dir-browser', hidden: true });
  let browseTicket = 0;
  let browseCur = '/';

  async function loadInlineDirs(p) {
    const seq = ++browseTicket;
    dirBrowser.hidden = false;
    dirBrowser.replaceChildren(el('div', { className: 'sb-empty-hint', text: 'Загрузка ' + p + '…' }));
    try {
      const res = await apiReq('GET', 'dirs?' + new URLSearchParams({ host: 'local', path: p }));
      if (seq !== browseTicket) return;
      browseCur = res.path || p;
      const topRow = el('div', { className: 'inline-dir-head' },
        el('code', { text: browseCur }),
        Object.assign(button('✓ Добавить текущую', () => {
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
        list.append(el('div', { className: 'sb-empty-hint', text: 'Подпапок нет' }));
      }
      dirBrowser.replaceChildren(topRow, quickRoots, list);
    } catch (err) {
      if (seq !== browseTicket) return;
      dirBrowser.replaceChildren(el('div', { className: 'form-error', text: err.message || 'Не удалось прочитать каталог' }));
    }
  }

  const dirBrowseBtn = el('button', {
    type: 'button',
    className: 'secondary',
    text: 'Обзор',
    onclick() {
      if (!dirBrowser.hidden) { dirBrowser.hidden = true; return; }
      loadInlineDirs(state.allowed_dirs[0] || '/');
    }
  });
  paintDirs();

  // Clone permissions from an existing worker (new worker only)
  let cloneSection = null;
  if (!isEdit && grants.length > 0) {
    const cloneSel = el('select', { 'aria-label': 'Скопировать права с воркера' },
      el('option', { value: '', text: '— выбрать шаблон воркера —' }),
      ...grants.map(g => el('option', { value: g.id, text: (g.label ? g.label + ' (@' + g.id + ')' : '@' + g.id) }))
    );
    cloneSel.onchange = () => {
      const src = grants.find(x => x.id === cloneSel.value);
      if (!src) return;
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
      notice('Права скопированы с «' + (src.label || src.id) + '»');
    };
    cloneSection = el('div', { className: 'form-section' },
      el('label', { className: 'form-label', text: 'Скопировать права с существующего воркера' }),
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
        el('span', { className: 'form-label', text: 'Выдать доступ также на других серверах' }),
        pills,
        el('span', { className: 'form-hint', text: 'Создаст такого же воркера на отмеченных HTTPS-узлах.' })
      );
    }
  }

  // Limits
  const limitsRow = el('div', { className: 'form-grid-3' },
    el('div', { className: 'form-section' },
      el('label', { className: 'form-label', text: 'RAM (МБ)' }),
      memInput
    ),
    el('div', { className: 'form-section' },
      el('label', { className: 'form-label', text: 'CPU (%)' }),
      cpuInput
    ),
    el('div', { className: 'form-section' },
      el('label', { className: 'form-label', text: 'Макс. сессий' }),
      maxSessInput
    )
  );

  // Expiry selector
  const expirySelect = el('select', { 'aria-label': 'Срок действия доступа' });
  const expiryOpts = [
    ...(isEdit && existing.expires_at ? [['keep', 'Оставить до ' + formatExpiry(existing.expires_at)]] : []),
    ['never', 'Бессрочно'],
    ['24h', '24 часа'],
    ['7d', '7 дней'],
    ['30d', '30 дней']
  ];
  for (const [val, txt] of expiryOpts) {
    const opt = el('option', { value: val, text: txt });
    expirySelect.append(opt);
  }
  expirySelect.value = state.expiry_mode;
  expirySelect.onchange = () => { state.expiry_mode = expirySelect.value; };

  syncControlsFromState();

  const submitBtn = el('button', { type: 'submit', className: 'primary', text: isEdit ? 'Сохранить права' : 'Создать доступ' });
  const cancelBtn = el('button', { type: 'button', className: 'secondary', text: 'Отмена', onclick: () => dialog.close() });

  form.onsubmit = async e => {
    e.preventDefault();
    showError('');
    const slug = state.id.trim();
    if (!isEdit && !WORKER_ID_RE.test(slug)) {
      showError('ID должен начинаться с латинской буквы и содержать 2–21 символ: a-z, 0-9, - или _');
      idInput.focus();
      return;
    }
    if (!state.allow_web && !state.allow_desktop) {
      showError('Включите хотя бы один канал входа: Веб-панель или ПК-клиент');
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
      read_only: state.read_only,
      allow_desktop: state.allow_desktop,
      allow_web: state.allow_web,
      allow_shell: state.allow_shell,
      allowed_agents: state.all_agents ? null : Array.from(state.selected_agents),
      isolated_agents: Array.from(state.isolated_agents),
      allowed_dirs: state.allowed_dirs,
      max_sessions: state.max_sessions,
      memory_mb: state.memory_mb,
      cpu_percent: state.cpu_percent,
      expires_at: expiresAt
    };

    submitBtn.disabled = true;
    try {
      let result;
      if (isEdit) {
        result = await apiReq('PATCH', 'admin/grants/' + encodeURIComponent(existing.id), payload);
        upsertLocalGrant(result);
        dialog.close();
        notice(`Права «${result.label || result.id}» обновлены`);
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
            extraErr.push(h + ': ' + (ex.message || 'ошибка'));
          }
        }
        let msg = `Доступ «${result.label || result.id}» создан`;
        if (extraOk.length) msg += ' (+ ' + extraOk.join(', ') + ')';
        if (extraErr.length) msg += ' · Ошибки: ' + extraErr.join('; ');
        notice(msg);
        openInviteModal(result);
      }
    } catch (err) {
      showError(err.message || 'Ошибка сохранения');
    } finally {
      submitBtn.disabled = false;
    }
  };

  form.append(
    errorBox,
    idRow,
    cloneSection,
    el('div', { className: 'form-section' },
      el('span', { className: 'form-label', text: 'Быстрые пресеты роли' }),
      presetRow
    ),
    el('div', { className: 'form-section' },
      el('span', { className: 'form-label', text: 'Разрешённые агенты' }),
      agentPicker
    ),
    el('div', { className: 'form-section' },
      el('span', { className: 'form-label', text: 'Отдельные тулы (изолировать от твоих)' }),
      isolatedPicker,
      el('span', { className: 'form-hint', text: 'По умолчанию все агенты используют твои конфиги и токены. Отметь только те, кому нужна своя среда.' })
    ),
    el('div', { className: 'form-section' },
      el('span', { className: 'form-label', text: 'Каналы и права' }),
      switches
    ),
    el('div', { className: 'form-section' },
      el('span', { className: 'form-label', text: 'Дополнительные папки' }),
      dirChips,
      el('div', { className: 'dir-add-row' }, dirInput, dirBrowseBtn, dirAddBtn),
      dirBrowser
    ),
    el('div', { className: 'form-section' },
      el('span', { className: 'form-label', text: 'Квоты и лимиты (0 — без ограничения)' }),
      limitsRow
    ),
    el('div', { className: 'form-section' },
      el('label', { className: 'form-label', text: 'Срок действия' }),
      expirySelect
    ),
    multiServerSection,
    el('div', { className: 'modal-actions' }, cancelBtn, submitBtn)
  );

  pane(isEdit ? 'Права · ' + (existing.label || existing.id) : 'Новый доступ', [form], 'access-form', 'modal');
  if (!isEdit) idInput.focus();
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
    text: liveCount > 0 ? `● ${liveCount} ${pluralSessions(liveCount)}` : '0 сессий',
    title: liveCount > 0 ? 'Перейти к активной сессии воркера' : 'Нет активных сессий',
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
        : 'Лимит ' + formatLimitMB(g.memory_mb);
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
    if (g.cpu_percent > 0) cpuParts.push('квота ' + g.cpu_percent + '%');
    if (g.max_sessions > 0) cpuParts.push('до ' + g.max_sessions + ' сес.');
    if (cpuParts.length) {
      metrics.append(el('div', { className: 'wc-metric-row' },
        el('span', { className: 'wc-metric-label', text: 'Ресурсы' }),
        el('span', { className: 'wc-metric-val', text: cpuParts.join(' · ') })
      ));
    }
    card.append(metrics);
  }

  // Permission, Agent & Folder chips
  const chips = el('div', { className: 'wc-chips' });
  if (g.read_only) chips.append(el('span', { className: 'chip warn', text: 'Только просмотр' }));
  if (g.allow_web) chips.append(el('span', { className: 'chip', text: 'Веб' }));
  if (g.allow_desktop) chips.append(el('span', { className: 'chip', text: 'ПК' }));
  if (g.allow_shell) chips.append(el('span', { className: 'chip accent', text: 'Шелл' }));

  if (g.allowed_agents == null) {
    chips.append(el('span', { className: 'chip accent', text: 'Все агенты' }));
  } else if (g.allowed_agents.length === 0) {
    chips.append(el('span', { className: 'chip', text: 'Без агентов' }));
  } else {
    for (const a of g.allowed_agents) {
      chips.append(el('span', { className: 'chip accent', text: a }));
    }
  }
  if (Array.isArray(g.isolated_agents) && g.isolated_agents.length > 0) {
    chips.append(el('span', { className: 'chip warn', text: 'Отдельно: ' + g.isolated_agents.join(', ') }));
  }

  chips.append(el('span', { className: 'chip mono', text: '~' }));
  if (Array.isArray(g.allowed_dirs)) {
    for (const dir of g.allowed_dirs) {
      chips.append(el('span', { className: 'chip mono', text: dir }));
    }
  }
  if (g.expires_at > 0) {
    chips.append(el('span', { className: 'chip', text: 'До ' + formatExpiry(g.expires_at) }));
  }
  card.append(chips);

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
      const renBtn = button('✎', () => renameSessionModal(s));
      renBtn.className = 'wc-btn';
      renBtn.title = 'Переименовать сессию';
      const killBtn = button('✕', async () => {
        await api(target('close', s.id), {});
        disposePoolEntry(s.id);
        await refresh();
      });
      killBtn.className = 'wc-btn danger';
      killBtn.title = 'Закрыть сессию';
      liveBox.append(el('div', { className: 'wc-live-row' }, openRow, renBtn, killBtn));
    }
    card.append(liveBox);
  }

  // 1-click actions bar
  const isPaused = g.status !== 'active';
  const pauseBtn = button(isPaused ? 'Включить' : 'Пауза', () => toggleGrantPause(g));
  pauseBtn.className = 'wc-btn ' + (isPaused ? 'ok' : 'warn');

  const kickBtn = button('Кик', () => kickGrant(g));
  kickBtn.className = 'wc-btn';
  kickBtn.title = 'Закрыть все активные сессии воркера';

  const editBtn = button('Права', () => openGrantFormModal(g));
  editBtn.className = 'wc-btn';

  const qrBtn = button('QR / Подключить', () => openInviteModal(g));
  qrBtn.className = 'wc-btn accent';

  const rotBtn = button('Перевыпустить', () => confirmRotateGrant(g));
  rotBtn.className = 'wc-btn';

  const delBtn = button('Удалить', () => confirmDeleteGrant(g));
  delBtn.className = 'wc-btn danger';

  card.append(el('div', { className: 'wc-actions' }, pauseBtn, kickBtn, editBtn, qrBtn, rotBtn, delBtn));
  return card;
}

function pluralSessions(n) {
  const mod10 = n % 10, mod100 = n % 100;
  if (mod10 === 1 && mod100 !== 11) return 'сессия';
  if (mod10 >= 2 && mod10 <= 4 && (mod100 < 12 || mod100 > 14)) return 'сессии';
  return 'сессий';
}

function renderAccess(force = false) {
  const root = $('access-view');
  const inPanel = typeof panelMode !== 'undefined' && panelMode;
  if (!root || (!isOwner() && !inPanel)) return;

  const liveKey = grants.map(g => [g.id, workerLiveSessions(g.id).map(s => [s.id, s.name || '', status(s)])]);
  const sig = JSON.stringify([inPanel ? activeServer : '', grantsLoaded, grants, liveKey, inPanel ? panelServers.map(s => [s.host, s.is_node, s.reachable]) : []]);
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
    const addSrv = button('＋ Подключить сервер', () => openAddServerModal());
    addSrv.className = 'secondary';
    bar.append(addSrv);
    wrap.append(bar);
  }

  if (inPanel && !isOwner()) {
    const curSrv = panelServers.find(s => s.host === activeServer);
    const cta = button(
      curSrv && !curSrv.is_node ? 'Настроить HTTPS-узел на ' + curSrv.host : '+ Подключить сервер',
      () => openAddServerModal(curSrv ? curSrv.host : '', curSrv ? curSrv.host : '')
    );
    cta.className = 'primary';
    wrap.append(el('div', { className: 'access-empty' },
      el('div', { className: 'access-empty-icon' }, svgIcon(['M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z'])),
      el('h2', { text: activeServer === 'local-pc' ? 'Выберите сервер для управления доступами' : 'Этот сервер пока в режиме SSH-only' }),
      el('p', { text: 'Управление работниками, QR-инвайтами и лимитами RAM/CPU доступно на HTTPS-узлах SRV. Настройте узел в 1 клик через Smart Onboarding.' }),
      cta
    ));
    root.replaceChildren(wrap);
    root.scrollTop = keepScroll;
    return;
  }

  const newBtn = button('＋ Новый доступ', () => openGrantFormModal(null));
  newBtn.className = 'primary';
  const refreshBtn = button('↻ Обновить', () => fetchGrants(true));
  refreshBtn.className = 'secondary';

  const header = el('div', { className: 'access-header' },
    el('div', { className: 'access-title-group' },
      el('h1', { text: 'Управление доступами' + (inPanel && activeServer ? ' · ' + activeServer : '') }),
      el('div', { className: 'access-stats' },
        el('span', { className: 'stat-pill ok' }, document.createTextNode('Активных воркеров: '), el('strong', { text: `${activeWorkers} / ${grants.length}` })),
        el('span', { className: 'stat-pill' }, document.createTextNode('Сессий команды: '), el('strong', { text: String(totalLive) }))
      )
    ),
    el('div', { className: 'access-header-actions' }, refreshBtn, newBtn)
  );
  wrap.append(header);

  if (!grantsLoaded && grantsLoading) {
    wrap.append(el('div', { className: 'access-empty' },
      el('h2', { text: 'Загрузка доступов…' })
    ));
  } else if (grants.length === 0) {
    const firstBtn = button('＋ Создать первый доступ', () => openGrantFormModal(null));
    firstBtn.className = 'primary';
    wrap.append(el('div', { className: 'access-empty' },
      el('div', { className: 'access-empty-icon' }, svgIcon(['M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z'])),
      el('h2', { text: 'Доступы пока не выданы' }),
      el('p', { text: 'Создайте изолированного воркера для сотрудника — с ограничением папок, агентов, RAM/CPU и быстрым входом по QR или команде srv join.' }),
      firstBtn
    ));
  } else {
    const grid = el('div', { className: 'worker-grid' }, ...grants.map(buildWorkerCard));
    wrap.append(grid);
  }

  root.replaceChildren(wrap);
  root.scrollTop = keepScroll;
}
