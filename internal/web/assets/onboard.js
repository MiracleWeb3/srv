'use strict';

// Smart Server Onboarding wizard (only active in srv panel / SRV Desktop mode).
// Strictly uses DOM node creation + textContent for XSS safety.

function openAddServerModal(initialTarget = '', initialAlias = '') {
  if (!panelMode) {
    notice('Smart onboarding is available in local srv panel / SRV Desktop mode');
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
    placeholder: 'root@203.0.113.10 or user@host:2222 or srv2',
    autocomplete: 'off',
    spellcheck: 'false',
    'aria-label': 'SSH target or server alias'
  });
  targetInput.value = state.target;
  targetInput.oninput = () => { state.target = targetInput.value; showErr(''); };

  const aliasInput = el('input', {
    type: 'text',
    placeholder: 'auto from host (e.g. srv2)',
    autocomplete: 'off',
    spellcheck: 'false',
    'aria-label': 'Server alias'
  });
  aliasInput.value = state.alias;
  aliasInput.oninput = () => { state.alias = aliasInput.value; };

  const passInput = el('input', {
    type: 'password',
    placeholder: 'only if SSH key is not installed yet (never saved)',
    autocomplete: 'off',
    'aria-label': 'One-time SSH password'
  });
  passInput.oninput = () => { state.password = passInput.value; };

  const domainInput = el('input', {
    type: 'text',
    placeholder: 'auto: srv.<ip>.sslip.io',
    autocomplete: 'off',
    spellcheck: 'false',
    'aria-label': 'HTTPS domain (optional)'
  });
  domainInput.oninput = () => { state.domain = domainInput.value; };

  const modeSelect = el('select', { 'aria-label': 'Install mode' },
    el('option', { value: 'auto', text: 'Auto (recommended for target OS)' }),
    el('option', { value: 'full-node', text: 'Full Node · HTTPS + worker isolation (root/sudo + systemd)' }),
    el('option', { value: 'user-node', text: 'User Node · personal mode without root' }),
    el('option', { value: 'ssh-only', text: 'SSH Only · session daemon over SSH only' })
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
      el('span', { className: 'chip', text: `${p.cpus || 1} CPU · ${Math.round((p.mem_total_mb || 0) / 1024 * 10) / 10} GB RAM · ${p.disk_free_gb || 0} GB free` }),
      el('span', { className: 'chip ' + (p.has_sudo ? 'accent' : ''), text: p.uid === 0 ? 'root' : p.has_sudo ? 'sudo OK' : 'no root' }),
      el('span', { className: 'chip', text: p.has_systemd ? 'systemd' : p.has_user_systemd ? 'user-systemd' : 'no systemd' }),
      el('span', { className: 'chip', text: p.has_caddy ? 'Caddy ✓' : 'No Caddy' })
    );
    if (Array.isArray(p.agents_found) && p.agents_found.length) {
      chips.append(el('span', { className: 'chip accent', text: 'Agents: ' + p.agents_found.join(', ') }));
    }
    const items = [
      el('div', { className: 'onboard-rec', text: 'Recommended mode: ' + (p.recommended || 'ssh-only') + (p.public_ip ? ' · IP ' + p.public_ip : '') }),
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
      const icon = ev.status === 'done' ? '✓' : ev.status === 'error' ? '✕' : ev.status === 'warn' ? '!' : '…';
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

  const probeBtn = button('1. Probe System', async () => {
    const t = state.target.trim();
    if (!t) { showErr('Enter an SSH address or server alias'); targetInput.focus(); return; }
    showErr('');
    probeBtn.disabled = true;
    installBtn.disabled = true;
    probeBtn.textContent = 'Probing…';
    try {
      const res = await panelApiReq('POST', 'servers/probe', { target: t, alias: state.alias.trim() });
      state.probe = res;
      if (!state.alias.trim() && res.alias) {
        state.alias = res.alias;
        aliasInput.value = res.alias;
      }
      renderProbe(res);
    } catch (e) {
      showErr(e.message || 'SSH connection failed');
    } finally {
      probeBtn.disabled = false;
      installBtn.disabled = false;
      probeBtn.textContent = '1. Probe System';
    }
  });
  probeBtn.className = 'secondary';

  const installBtn = button('2. Install & Connect', async () => {
    const t = state.target.trim();
    if (!t) { showErr('Enter an SSH address or server alias'); targetInput.focus(); return; }
    showErr('');
    state.steps = [];
    renderSteps();
    probeBtn.disabled = true;
    installBtn.disabled = true;
    installBtn.textContent = 'Installing…';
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
        throw Error((await response.text()).trim() || 'Installation failed');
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
            if (ev.step === 'done' && ev.status === 'error') failedMsg = ev.detail || 'Installation failed';
          } catch {}
        }
      }
      if (failedMsg) {
        showErr(failedMsg);
      } else if (finalServer) {
        notice('Server "' + finalServer.host + '" connected');
        await refreshPanelServers();
        dialog.close();
        switchServer(finalServer.host);
      }
    } catch (e) {
      showErr(e.message || 'Onboarding failed');
    } finally {
      probeBtn.disabled = false;
      installBtn.disabled = false;
      installBtn.textContent = '2. Install & Connect';
    }
  });
  installBtn.className = 'primary';

  const cancelBtn = button('Close', () => dialog.close());
  cancelBtn.className = 'secondary';

  wrap.append(
    errBox,
    el('div', { className: 'form-grid-2' },
      el('div', { className: 'form-section' },
        el('label', { className: 'form-label', text: 'SSH Address or Alias' }),
        targetInput
      ),
      el('div', { className: 'form-section' },
        el('label', { className: 'form-label', text: 'SRV Alias' }),
        aliasInput
      )
    ),
    el('div', { className: 'form-grid-2' },
      el('div', { className: 'form-section' },
        el('label', { className: 'form-label', text: 'Install Mode' }),
        modeSelect
      ),
      el('div', { className: 'form-section' },
        el('label', { className: 'form-label', text: 'HTTPS Domain (optional)' }),
        domainInput
      )
    ),
    el('details', { className: 'onboard-advanced' },
      el('summary', { text: 'Advanced: one-time SSH password & package installation' }),
      el('div', { className: 'form-section' },
        el('label', { className: 'form-label', text: 'One-time SSH password (to push Ed25519 key)' }),
        passInput
      ),
      el('label', { className: 'switch-row' },
        el('span', {}, document.createTextNode('Install missing packages (Caddy / acl / nftables)'), el('small', { text: 'Via apt / dnf / pacman on a fresh Linux server' })),
        pkgCheck
      )
    ),
    probeBox,
    logBox,
    el('div', { className: 'modal-actions' }, cancelBtn, probeBtn, installBtn)
  );

  pane('Add Server (Smart Onboarding)', [wrap], 'onboard', 'modal');
  requestAnimationFrame(() => targetInput.focus());
}
