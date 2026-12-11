'use strict';

// Sync system appearance theme-color on the sign-in screen (HIG dark-mode.md)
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

const form = document.querySelector('#login');
const keyInput = document.querySelector('#key');
const toggleBtn = document.querySelector('#toggle-key');
const pasteBtn = document.querySelector('#paste-key');
const message = document.querySelector('#message');
const submitBtn = form.querySelector('button[type="submit"]');

if (pasteBtn && keyInput && navigator.clipboard?.readText) {
  pasteBtn.hidden = false;
  pasteBtn.onclick = async () => {
    try {
      const txt = (await navigator.clipboard.readText()).trim();
      if (txt) {
        keyInput.value = txt;
        keyInput.focus();
      }
    } catch {
      keyInput.focus();
    }
  };
}

if (toggleBtn && keyInput) {
  toggleBtn.onclick = () => {
    const showing = keyInput.type === 'text';
    keyInput.type = showing ? 'password' : 'text';
    toggleBtn.textContent = showing ? 'Show' : 'Hide';
    toggleBtn.setAttribute('aria-pressed', String(!showing));
    toggleBtn.setAttribute('aria-label', showing ? 'Show access key' : 'Hide access key');
  };
}

function authErrorMessage(status, credentials, retryAfter) {
  if (credentials.pair && status === 401) {
    return 'This sign-in link has already been used or expired. Enter your access key instead.';
  }
  if (status === 401) {
    return 'Invalid access key. Check the key from srv pair or your administrator.';
  }
  if (status === 403) {
    return 'Access denied for this browser session. Reload and try again.';
  }
  if (status === 429) {
    const mins = retryAfter ? Math.max(1, Math.ceil(Number(retryAfter) / 60)) : 0;
    return mins
      ? `Too many failed attempts. Wait ${mins} min and try again.`
      : 'Too many failed attempts. Wait a few minutes and try again.';
  }
  if (status >= 500) {
    return 'Server error while signing in. Try again in a moment.';
  }
  return 'Unable to sign in right now. Check your key and try again.';
}

async function login(credentials) {
  submitBtn.disabled = true;
  message.textContent = '';
  try {
    const response = await fetch('login', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(credentials)
    });
    if (response.ok) {
      location.replace(response.headers.get('Location') || location.pathname);
      return;
    }
    message.textContent = authErrorMessage(response.status, credentials, response.headers.get('Retry-After'));
  } catch {
    message.textContent = 'Cannot reach server. Check your connection and try again.';
  } finally {
    submitBtn.disabled = false;
  }
}

form.onsubmit = e => {
  e.preventDefault();
  login({ key: keyInput.value });
};

const token = new URLSearchParams(location.hash.slice(1)).get('pair');
if (token) {
  history.replaceState(null, '', location.pathname);
  login({ pair: token });
}
