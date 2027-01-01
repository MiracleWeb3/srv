'use strict';

(() => {
  const mq = matchMedia('(prefers-color-scheme: light)');
  const syncMeta = () => {
    document.documentElement.dataset.theme = mq.matches ? 'apple-light' : 'apple-glass';
    const meta = document.querySelector('meta[name="theme-color"]');
    if (meta) meta.setAttribute('content', mq.matches ? '#F2F2F7' : '#000000');
  };
  syncMeta();
  mq.addEventListener?.('change', syncMeta);
})();

const $ = id => document.getElementById(id);

function detectDeviceName() {
  const ua = navigator.userAgent || '';
  let browser = 'Browser';
  if (/Edg\//.test(ua)) browser = 'Edge';
  else if (/Chrome\//.test(ua) && !/Chromium/.test(ua)) browser = 'Chrome';
  else if (/Firefox\//.test(ua)) browser = 'Firefox';
  else if (/Safari\//.test(ua) && !/Chrome\//.test(ua)) browser = 'Safari';

  let os = 'Web';
  if (/iPhone|iPad/.test(ua)) os = 'iOS';
  else if (/Android/.test(ua)) os = 'Android';
  else if (/Macintosh|Mac OS X/.test(ua)) os = 'macOS';
  else if (/Windows/.test(ua)) os = 'Windows';
  else if (/Linux/.test(ua)) os = 'Linux';
  return `${browser} · ${os}`;
}

function formatRole(role) {
  if (role === 'full') return { label: 'Full Server (Root)', cls: 'warn' };
  if (role === 'viewer') return { label: 'Viewer (Read-only)', cls: 'muted' };
  return { label: 'Developer', cls: 'accent' };
}

function formatExpiry(ts) {
  if (!ts) return 'One-time use';
  const diff = ts - Math.floor(Date.now() / 1000);
  if (diff <= 0) return 'Expired';
  if (diff < 3600) return `Expires in ${Math.max(1, Math.round(diff / 60))}m`;
  if (diff < 86400) return `Expires in ${Math.round(diff / 3600)}h`;
  return `Expires in ${Math.round(diff / 86400)}d`;
}

function showError(msg) {
  const el = $('join-error');
  if (!el) return;
  el.textContent = msg || '';
  el.hidden = !msg;
}

function showInfo(msg) {
  const el = $('join-info');
  if (!el) return;
  el.textContent = msg || '';
  el.hidden = !msg;
}

function hideFallback() {
  const fb = $('join-desktop-fallback');
  if (fb) fb.hidden = true;
}

function showDesktopFallback(link, msg) {
  const fb = $('join-desktop-fallback');
  if (!fb) return;
  $('join-fallback-msg').textContent = msg ||
    'SRV Desktop didn’t open automatically (the srv:// link handler may not be registered yet). Copy the link below and paste it into SRV Desktop → Add Server → Join with Invite Link:';
  $('join-fallback-url').textContent = link || '';
  fb.hidden = !link;
}

async function copyText(text, btn, idleLabel) {
  if (!text) return;
  let ok = false;
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      ok = true;
    }
  } catch {}
  if (!ok) {
    try {
      const ta = document.createElement('textarea');
      ta.value = text;
      ta.style.position = 'fixed';
      ta.style.opacity = '0';
      document.body.appendChild(ta);
      ta.select();
      ok = document.execCommand('copy');
      ta.remove();
    } catch {}
  }
  if (btn) {
    btn.textContent = ok ? 'Copied! Paste in SRV Desktop → Add Server' : 'Select & copy the link below';
    setTimeout(() => { btn.textContent = idleLabel; }, 2600);
  }
}

function currentJoinUrl() {
  if (activeInvite?.join_url) return activeInvite.join_url;
  if (activeInvite?.code) return location.origin + '/join/' + encodeURIComponent(activeInvite.code);
  return location.href;
}

function launchDesktopDeepLink(deepLink, fallbackLink) {
  if (!deepLink) return;
  showError('');
  showInfo('Opening SRV Desktop…');
  hideFallback();

  let switched = false;
  const markSwitched = () => {
    switched = true;
    cleanup();
    showInfo('Handed off to SRV Desktop. If nothing appeared, copy the link below and paste it into SRV Desktop → Add Server.');
  };
  const onVis = () => { if (document.hidden) markSwitched(); };
  const onBlur = () => { markSwitched(); };
  const cleanup = () => {
    window.removeEventListener('blur', onBlur);
    document.removeEventListener('visibilitychange', onVis);
  };
  window.addEventListener('blur', onBlur);
  document.addEventListener('visibilitychange', onVis);

  window.location.href = deepLink;

  setTimeout(() => {
    cleanup();
    if (!switched) {
      showInfo('');
      showDesktopFallback(
        fallbackLink || currentJoinUrl(),
        'SRV Desktop didn’t open automatically — your installed app may not have registered srv:// links yet (or needs an update). Copy this link and paste it in SRV Desktop → Add Server → Join with Invite Link:'
      );
    }
  }, 1400);
}

let activeInvite = null;

async function loadInvite(rawCode) {
  const code = (rawCode || '').trim();
  showError('');
  showInfo('');
  hideFallback();
  $('join-summary').hidden = true;
  $('join-device-wrap').hidden = true;
  $('join-actions').hidden = true;

  if (!code) {
    $('join-title').textContent = 'Enter Invite Code';
    $('join-subtitle').textContent = 'Paste the 8-character code shared by your server admin.';
    $('join-code-entry').hidden = false;
    $('code-input').focus();
    return;
  }

  $('join-subtitle').textContent = 'Checking invitation…';
  try {
    const res = await fetch('/api/invite/' + encodeURIComponent(code), { credentials: 'same-origin' });
    if (!res.ok) {
      const txt = (await res.text()).trim();
      $('join-title').textContent = 'Invitation Unavailable';
      $('join-subtitle').textContent = 'This invite link has already been used or expired.';
      $('join-code-entry').hidden = false;
      showError(txt || 'Invalid or expired invite code. Ask your admin to issue a fresh invite.');
      return;
    }
    const data = await res.json();
    activeInvite = data;
    $('join-code-entry').hidden = true;

    $('join-host').textContent = data.host || location.host;
    $('join-account').textContent = data.label ? `${data.label} (@${data.id})` : `@${data.id}`;
    const roleInfo = formatRole(data.role);
    const roleEl = $('join-role');
    roleEl.textContent = roleInfo.label;
    roleEl.className = 'join-role-pill ' + roleInfo.cls;

    const devInput = $('device-name');
    if (!devInput.value) devInput.value = detectDeviceName();

    $('join-summary').hidden = false;
    $('join-actions').hidden = false;

    const btnWeb = $('btn-web');
    const btnDesktop = $('btn-desktop');
    const btnCopy = $('btn-copy-link');
    const btnDownload = $('btn-download');

    btnWeb.className = 'primary login-submit';
    btnDesktop.className = 'secondary join-btn-link';
    btnWeb.textContent = 'Open Web Workspace';
    btnDesktop.textContent = 'Open in SRV Desktop';
    if (data.download_url) btnDownload.href = data.download_url;

    // Case 1: Original invite was already consumed, but this browser is ALREADY signed into Web Workspace.
    if (data.already_signed_in) {
      $('join-title').textContent = 'Already signed in on Web';
      $('join-subtitle').textContent = data.can_handoff_desktop
        ? 'Your browser is already connected. Open Web Workspace or connect SRV Desktop below.'
        : 'Your browser is already connected to this workspace.';
      $('join-expiry').textContent = 'Web active';
      $('join-device-wrap').hidden = true;

      btnWeb.hidden = !data.allow_web;
      btnWeb.disabled = false;
      btnWeb.textContent = 'Continue to Web Workspace';
      btnDesktop.hidden = !data.can_handoff_desktop;
      btnDesktop.href = '#';
      btnCopy.hidden = !data.can_handoff_desktop;
      btnDownload.hidden = !data.can_handoff_desktop;
      if (data.can_handoff_desktop) {
        btnWeb.className = 'secondary join-btn-link';
        btnDesktop.className = 'primary login-submit join-btn-link';
        btnDesktop.textContent = 'Connect SRV Desktop';
        btnCopy.textContent = 'Generate & Copy Desktop Link';
      }
      return;
    }

    // Case 2: Active invite (either fresh, or companion channel still open after Web/Desktop claim).
    const webUsed = !!data.used_web;
    const desktopUsed = !!data.used_desktop;
    $('join-title').textContent = 'You’re invited';
    if (webUsed && data.allow_desktop && !desktopUsed) {
      $('join-subtitle').textContent = 'Web Workspace is already connected. Finish connecting SRV Desktop below.';
      showInfo('Web sign-in is already active — this link remains valid for SRV Desktop.');
    } else if (desktopUsed && data.allow_web && !webUsed) {
      $('join-subtitle').textContent = 'SRV Desktop is already connected. You can also sign into Web Workspace below.';
      showInfo('SRV Desktop is already active — this link remains valid for Web Workspace.');
    } else {
      $('join-subtitle').textContent = 'Sign in on Web and/or SRV Desktop — each channel can be claimed once.';
    }
    $('join-expiry').textContent = formatExpiry(data.expires_at);
    $('join-device-wrap').hidden = webUsed || !data.allow_web;

    const showWeb = !!data.allow_web && !webUsed;
    const showDesktop = !!data.allow_desktop && !desktopUsed;

    btnWeb.hidden = !showWeb && !webUsed;
    if (webUsed && data.allow_web) {
      btnWeb.textContent = 'Continue to Web Workspace';
      btnWeb.className = 'secondary join-btn-link';
    }
    btnDesktop.hidden = !showDesktop;
    btnCopy.hidden = !showDesktop;
    btnDownload.hidden = !data.allow_desktop;
    if (showDesktop && !showWeb) {
      btnDesktop.className = 'primary login-submit join-btn-link';
    }
    if (data.deep_link) btnDesktop.href = data.deep_link;

    if (!data.valid) {
      btnWeb.disabled = true;
      showError('Access for this account is currently paused. Ask your admin to resume it.');
    } else {
      btnWeb.disabled = false;
    }
  } catch {
    $('join-title').textContent = 'Connection Error';
    $('join-subtitle').textContent = 'Could not reach the server.';
    showError('Network error while checking your invite.');
  }
}

async function ensureDesktopHandoff() {
  if (activeInvite?.deep_link && !activeInvite.used_desktop) {
    return { deep_link: activeInvite.deep_link, join_url: currentJoinUrl() };
  }
  const res = await fetch('/api/invite/desktop-handoff', {
    method: 'POST',
    credentials: 'same-origin'
  });
  if (!res.ok) {
    const txt = (await res.text()).trim();
    throw new Error(txt || 'Could not create a desktop sign-in link.');
  }
  const out = await res.json();
  activeInvite = Object.assign({}, activeInvite, {
    code: out.code,
    join_url: out.join_url,
    deep_link: out.deep_link,
    expires_at: out.expires_at,
    used_desktop: false
  });
  if (out.deep_link) $('btn-desktop').href = out.deep_link;
  if (out.expires_at) $('join-expiry').textContent = formatExpiry(out.expires_at);
  return out;
}

$('code-lookup-btn').onclick = () => {
  const val = $('code-input').value.trim();
  if (!val) return;
  history.replaceState(null, '', '/join/' + encodeURIComponent(val.toUpperCase()));
  loadInvite(val);
};

$('code-input').onkeydown = e => {
  if (e.key === 'Enter') {
    e.preventDefault();
    $('code-lookup-btn').click();
  }
};

$('btn-web').onclick = async () => {
  if (!activeInvite) return;
  if (activeInvite.already_signed_in || activeInvite.used_web) {
    location.assign('/team/');
    return;
  }
  if (!activeInvite.code) return;
  const btn = $('btn-web');
  btn.disabled = true;
  btn.textContent = 'Signing in…';
  showError('');
  try {
    const res = await fetch('/api/invite/claim', {
      method: 'POST',
      credentials: 'same-origin',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        code: activeInvite.code,
        channel: 'web',
        device_name: $('device-name').value.trim() || detectDeviceName()
      })
    });
    if (!res.ok) {
      const txt = (await res.text()).trim();
      showError(txt || 'Could not claim this invite. It may have already been used.');
      btn.disabled = false;
      btn.textContent = 'Open Web Workspace';
      return;
    }
    const out = await res.json();
    location.replace(out.redirect || '/team/');
  } catch {
    showError('Network error while signing in.');
    btn.disabled = false;
    btn.textContent = 'Open Web Workspace';
  }
};

$('btn-desktop').onclick = async e => {
  e.preventDefault();
  if (!activeInvite) return;
  if (!activeInvite.valid) {
    showError('Access for this account is currently paused. Ask your admin to resume it.');
    return;
  }
  try {
    const handoff = await ensureDesktopHandoff();
    launchDesktopDeepLink(handoff.deep_link, handoff.join_url);
  } catch (err) {
    showError(err?.message || 'Could not launch SRV Desktop.');
  }
};

$('btn-copy-link').onclick = async () => {
  if (!activeInvite) return;
  const btn = $('btn-copy-link');
  const idle = btn.textContent;
  showError('');
  try {
    const handoff = await ensureDesktopHandoff();
    await copyText(handoff.join_url, btn, idle);
    showDesktopFallback(
      handoff.join_url,
      'Paste this link into SRV Desktop → Add Server → Join with Invite Link:'
    );
  } catch (err) {
    showError(err?.message || 'Could not copy invite link.');
  }
};

$('btn-fallback-copy').onclick = () => {
  const txt = $('join-fallback-url').textContent.trim();
  copyText(txt, $('btn-fallback-copy'), 'Copy');
};

const pathParts = location.pathname.replace(/^\/+|\/+$/g, '').split('/');
const initialCode = pathParts[0] === 'join' && pathParts[1] ? decodeURIComponent(pathParts[1]) : '';
loadInvite(initialCode);
