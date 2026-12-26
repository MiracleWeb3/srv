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

let activeInvite = null;

async function loadInvite(rawCode) {
  const code = (rawCode || '').trim();
  showError('');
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
      $('join-subtitle').textContent = 'This invite link may have already been used or expired.';
      $('join-code-entry').hidden = false;
      showError(txt || 'Invalid or expired invite code. Ask your admin to issue a fresh invite.');
      return;
    }
    const data = await res.json();
    activeInvite = data;
    $('join-code-entry').hidden = true;
    $('join-title').textContent = 'You’re invited';
    $('join-subtitle').textContent = 'One-time link — signs this device in securely and expires immediately after use.';

    $('join-host').textContent = data.host || location.host;
    $('join-account').textContent = data.label ? `${data.label} (@${data.id})` : `@${data.id}`;
    const roleInfo = formatRole(data.role);
    const roleEl = $('join-role');
    roleEl.textContent = roleInfo.label;
    roleEl.className = 'join-role-pill ' + roleInfo.cls;
    $('join-expiry').textContent = formatExpiry(data.expires_at);

    const devInput = $('device-name');
    if (!devInput.value) devInput.value = detectDeviceName();

    $('join-summary').hidden = false;
    $('join-device-wrap').hidden = false;
    $('join-actions').hidden = false;

    const btnWeb = $('btn-web');
    const btnDesktop = $('btn-desktop');
    const btnDownload = $('btn-download');

    btnWeb.hidden = !data.allow_web;
    btnDesktop.hidden = !data.allow_desktop;
    btnDownload.hidden = !data.allow_desktop;
    if (data.deep_link) btnDesktop.href = data.deep_link;
    if (data.download_url) btnDownload.href = data.download_url;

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
  if (!activeInvite || !activeInvite.code) return;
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

const pathParts = location.pathname.replace(/^\/+|\/+$/g, '').split('/');
const initialCode = pathParts[0] === 'join' && pathParts[1] ? decodeURIComponent(pathParts[1]) : '';
loadInvite(initialCode);
