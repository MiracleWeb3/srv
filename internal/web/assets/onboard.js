'use strict';

// Smart Server Onboarding wizard (only active in srv panel / SRV Desktop mode).
// Strictly uses DOM node creation + textContent for XSS safety.

function openAddServerModal(initialTarget = '', initialAlias = '') {
  if (!panelMode) {
    notice('Автоподключение серверов доступно в локальном пульте srv panel / SRV Desktop');
    return;
  }

  const state = {
    target: initialTarget || '',
    alias: initialAlias || '',
    password: '',
    domain: '',
    group: 'PROD',
    mode: 'auto',
    installPackages: true,
    probe: null,
    probing: false,
    installing: false,
    steps: []
  };

  const wrap = el('div', { className: 'onboard-wrap' });
  const errBox = el('div', { className: 'form-error', hidden: true });
  const showErr = msg => { errBox.textContent = msg || ''; errBox.hidden = !msg; };

  const targetInput = el('input', {
    type: 'text',
    placeholder: 'root@95.133.236.10 или user@host:2222 или srv2',
    autocomplete: 'off',
    spellcheck: 'false',
    'aria-label': 'SSH-адрес или алиас сервера'
  });
  targetInput.value = state.target;
  targetInput.oninput = () => { state.target = targetInput.value; showErr(''); };

  const aliasInput = el('input', {
    type: 'text',
    placeholder: 'авто из хоста (напр. srv2)',
    autocomplete: 'off',
    spellcheck: 'false',
    'aria-label': 'Алиас сервера'
  });
  aliasInput.value = state.alias;
  aliasInput.oninput = () => { state.alias = aliasInput.value; };

  const passInput = el('input', {
    type: 'password',
    placeholder: 'только если ключ ещё не залит (не сохраняется)',
    autocomplete: 'off',
    'aria-label': 'Разовый SSH-пароль'
  });
  passInput.oninput = () => { state.password = passInput.value; };

  const domainInput = el('input', {
    type: 'text',
    placeholder: 'авто: srv.<ip>.sslip.io',
    autocomplete: 'off',
    spellcheck: 'false',
    'aria-label': 'Домен HTTPS (опционально)'
  });
  domainInput.oninput = () => { state.domain = domainInput.value; };

  const modeSelect = el('select', { 'aria-label': 'Режим установки' },
    el('option', { value: 'auto', text: 'Авто (рекомендуемый по системе)' }),
    el('option', { value: 'full-node', text: 'Full Node · HTTPS + изоляция воркеров (root/sudo + systemd)' }),
    el('option', { value: 'user-node', text: 'User Node · личный режим без root' }),
    el('option', { value: 'ssh-only', text: 'SSH Only · только демон сессий по SSH' })
  );
  modeSelect.value = state.mode;
  modeSelect.onchange = () => { state.mode = modeSelect.value; };

  const pkgCheck = el('input', { type: 'checkbox' });
  pkgCheck.checked = state.installPackages;
  pkgCheck.onchange = () => { state.installPackages = pkgCheck.checked; };

  const probeBox = el('div', { className: 'onboard-probe', hidden: true });
  const logBox = el('div', { className: 'onboard-log', hidden: true });

  function renderProbe(p) {
    probeBox.hidden = !p;
    if (!p) return;
    const chips = el('div', { className: 'wc-chips' },
      el('span', { className: 'chip accent', text: p.os_pretty || p.os_id || 'Linux' }),
      el('span', { className: 'chip mono', text: p.arch || '?' }),
      el('span', { className: 'chip', text: `${p.cpus || 1} CPU · ${Math.round((p.mem_total_mb || 0) / 1024 * 10) / 10} ГБ RAM · ${p.disk_free_gb || 0} ГБ свободно` }),
      el('span', { className: 'chip ' + (p.has_sudo ? 'accent' : ''), text: p.uid === 0 ? 'root' : p.has_sudo ? 'sudo OK' : 'без root' }),
      el('span', { className: 'chip', text: p.has_systemd ? 'systemd' : p.has_user_systemd ? 'user-systemd' : 'без systemd' }),
      el('span', { className: 'chip', text: p.has_caddy ? 'Caddy ✓' : 'Caddy нет' })
    );
    if (Array.isArray(p.agents_found) && p.agents_found.length) {
      chips.append(el('span', { className: 'chip accent', text: 'Агенты: ' + p.agents_found.join(', ') }));
    }
    const items = [
      el('div', { className: 'onboard-rec', text: 'Рекомендуемый режим: ' + (p.recommended || 'ssh-only') + (p.public_ip ? ' · IP ' + p.public_ip : '') }),
      chips
    ];
    if (Array.isArray(p.warnings) && p.warnings.length) {
      for (const w of p.warnings) {
        items.push(el('div', { className: 'invite-warn', text: w }));
      }
    }
    if (Array.isArray(p.plan) && p.plan.length) {
      const list = el('div', { className: 'onboard-steps' });
      for (const st of p.plan) {
        list.append(el('div', { className: 'onboard-step' },
          el('strong', { text: '• ' + st.label }),
          el('small', { text: st.description })
        ));
      }
      items.push(list);
    }
    probeBox.replaceChildren(...items);
  }

  function renderSteps() {
    logBox.hidden = state.steps.length === 0;
    const rows = state.steps.map(ev => {
      const icon = ev.status === 'done' ? '✓' : ev.status === 'error' ? '✕' : ev.status === 'warn' ? '⚠' : '…';
      return el('div', { className: 'onboard-log-row is-' + (ev.status || 'running') },
        el('span', { className: 'onboard-icon', text: icon }),
        el('div', {},
          el('strong', { text: ev.label || ev.step }),
          ev.detail ? el('small', { text: ev.detail }) : null
        )
      );
    });
    logBox.replaceChildren(...rows);
  }

  const probeBtn = button('1. Проверить систему (Probe)', async () => {
    const t = state.target.trim();
    if (!t) { showErr('Укажите SSH-адрес или алиас сервера'); targetInput.focus(); return; }
    showErr('');
    probeBtn.disabled = true;
    installBtn.disabled = true;
    probeBtn.textContent = 'Проверяю…';
    try {
      const res = await panelApiReq('POST', 'servers/probe', { target: t, alias: state.alias.trim() });
      state.probe = res;
      if (!state.alias.trim() && res.alias) {
        state.alias = res.alias;
        aliasInput.value = res.alias;
      }
      renderProbe(res);
    } catch (e) {
      showErr(e.message || 'Не удалось подключиться по SSH');
    } finally {
      probeBtn.disabled = false;
      installBtn.disabled = false;
      probeBtn.textContent = '1. Проверить систему (Probe)';
    }
  });
  probeBtn.className = 'secondary';

  const installBtn = button('2. Установить и подключить', async () => {
    const t = state.target.trim();
    if (!t) { showErr('Укажите SSH-адрес или алиас сервера'); targetInput.focus(); return; }
    showErr('');
    state.steps = [];
    renderSteps();
    probeBtn.disabled = true;
    installBtn.disabled = true;
    installBtn.textContent = 'Установка…';
    try {
      const response = await fetch(new URL('api/panel/servers/onboard', base), {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          target: t,
          alias: state.alias.trim(),
          domain: state.domain.trim(),
          group: state.group,
          mode: state.mode,
          install_packages: state.installPackages,
          password: state.password
        })
      });
      if (!response.ok) {
        throw Error((await response.text()).trim() || 'Ошибка установки');
      }
      const reader = response.body.getReader();
      const dec = new TextDecoder();
      let buf = '';
      let finalServer = null;
      let failedMsg = '';
      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        buf += dec.decode(value, { stream: true });
        let idx;
        while ((idx = buf.indexOf('\n\n')) >= 0) {
          const chunk = buf.slice(0, idx).trim();
          buf = buf.slice(idx + 2);
          if (!chunk.startsWith('data:')) continue;
          try {
            const ev = JSON.parse(chunk.slice(5).trim());
            const pos = state.steps.findIndex(x => x.step === ev.step);
            if (pos >= 0) state.steps[pos] = ev;
            else state.steps.push(ev);
            renderSteps();
            if (ev.server) finalServer = ev.server;
            if (ev.step === 'done' && ev.status === 'error') failedMsg = ev.detail || 'Ошибка установки';
          } catch {}
        }
      }
      if (failedMsg) {
        showErr(failedMsg);
      } else if (finalServer) {
        notice('Сервер «' + finalServer.host + '» подключён!');
        await refreshPanelServers();
        dialog.close();
        switchServer(finalServer.host);
      }
    } catch (e) {
      showErr(e.message || 'Ошибка автоподключения');
    } finally {
      probeBtn.disabled = false;
      installBtn.disabled = false;
      installBtn.textContent = '2. Установить и подключить';
    }
  });
  installBtn.className = 'primary';

  const cancelBtn = button('Закрыть', () => dialog.close());
  cancelBtn.className = 'secondary';

  wrap.append(
    errBox,
    el('div', { className: 'form-grid-2' },
      el('div', { className: 'form-section' },
        el('label', { className: 'form-label', text: 'SSH-адрес или алиас' }),
        targetInput
      ),
      el('div', { className: 'form-section' },
        el('label', { className: 'form-label', text: 'Алиас в SRV' }),
        aliasInput
      )
    ),
    el('div', { className: 'form-grid-2' },
      el('div', { className: 'form-section' },
        el('label', { className: 'form-label', text: 'Режим установки' }),
        modeSelect
      ),
      el('div', { className: 'form-section' },
        el('label', { className: 'form-label', text: 'Домен HTTPS (опц.)' }),
        domainInput
      )
    ),
    el('details', { className: 'onboard-advanced' },
      el('summary', { text: 'Дополнительно: разовый пароль для ключа и автопакеты' }),
      el('div', { className: 'form-section' },
        el('label', { className: 'form-label', text: 'Разовый SSH-пароль (для заливки Ed25519 ключа)' }),
        passInput
      ),
      el('label', { className: 'switch-row' },
        el('span', {}, document.createTextNode('Устанавливать недостающие пакеты (Caddy / acl / nftables)'), el('small', { text: 'Через apt / dnf / pacman на чистом Linux-сервере' })),
        pkgCheck
      )
    ),
    probeBox,
    logBox,
    el('div', { className: 'modal-actions' }, cancelBtn, probeBtn, installBtn)
  );

  pane('Подключить сервер (Smart Onboarding)', [wrap], 'onboard', 'modal');
  requestAnimationFrame(() => targetInput.focus());
}
