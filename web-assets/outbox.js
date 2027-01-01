'use strict';

// One localStorage record per submission survives reloads and offline switches.
let draining = false;
let deliveryRetry = null;
let nextAttempt = 0;

const outboxPrefix = () => store('outbox:');

function queued() {
  const prefix = outboxPrefix();
  const rows = [];
  for (const key of Object.keys(localStorage)) {
    if (!key.startsWith(prefix)) continue;
    try {
      const item = JSON.parse(localStorage.getItem(key));
      if (item && item.id && item.session) rows.push(item);
    } catch {}
  }
  return rows.sort((a, b) => a.at - b.at || a.id.localeCompare(b.id));
}

function queueLabel() {
  const n = queued().length;
  const b = $('queue');
  b.hidden = !n;
  b.textContent = n ? 'Queued: ' + n : '';
}

function enqueue(session, text) {
  if (new TextEncoder().encode(text).length > 128 * 1024 || /[\x00\x1b]/.test(text)) {
    throw Error('Prompt is too long or contains a control character');
  }
  const id = crypto.randomUUID().replaceAll('-', '');
  const at = Math.max(Date.now(), nextAttempt + 1);
  nextAttempt = at;
  const dest = sessions.find(s => s.id === session);
  localStorage.setItem(outboxPrefix() + id, JSON.stringify({
    id,
    session,
    text,
    at,
    revision: dest?.revision || '',
    shell: !!dest?.shell
  }));
  queueLabel();
}

function showQueue() {
  const rows = queued().map(item => button(item.text, () => copyText(item.text)));
  pane('Queued Messages', rows, 'queue');
}

async function drainQueue() {
  if (draining || !navigator.onLine || !queued().length) return;
  draining = true;
  clearTimeout(deliveryRetry);
  const blocked = new Set();
  try {
    for (const item of queued()) {
      const dest = sessions.find(s => s.id === item.session);
      if (!dest || dest.exited || dest.read_only || blocked.has(item.session) || (item.session === active && !linkReady)) {
        continue;
      }
      if ((item.revision || '') !== (dest.revision || '') || !!item.shell !== !!dest.shell) {
        continue;
      }
      try {
        const hdrs = {
          'Idempotency-Key': item.id,
          'X-Srv-Revision': item.revision || '',
          'X-Srv-Shell': item.shell ? '1' : '0'
        };
        if (item.shell) {
          await api(
            target('input', item.session),
            { type: 'prompt', text: item.text },
            false,
            hdrs,
            AbortSignal.timeout(7000)
          );
        } else {
          // Claude Code / Ink / Bubbletea TUIs swallow `\r` when it arrives in the same PTY
          // read burst as pasted text. Send bracketed paste first, wait for TUI state commit,
          // then send a standalone Enter key so every mobile Send submits reliably.
          await api(
            target('input', item.session),
            { type: 'paste', text: item.text },
            false,
            hdrs,
            AbortSignal.timeout(7000)
          );
          const settleMs = (item.text.length > 200 || item.text.includes('\n')) ? 150 : 90;
          await new Promise(r => setTimeout(r, settleMs));
          await api(
            target('input', item.session),
            { type: 'key', text: 'Enter' },
            false,
            {
              'Idempotency-Key': item.id + ':enter',
              'X-Srv-Revision': item.revision || '',
              'X-Srv-Shell': '0'
            },
            AbortSignal.timeout(7000)
          );
        }
        localStorage.removeItem(outboxPrefix() + item.id);
      } catch (e) {
        blocked.add(item.session);
        if (e.status && e.status < 500) notice(e.message);
      }
    }
  } finally {
    draining = false;
    queueLabel();
    if (blocked.size) deliveryRetry = setTimeout(drainQueue, 2500);
  }
}

window.addEventListener('storage', e => {
  if (e.key?.startsWith(outboxPrefix())) {
    queueLabel();
    drainQueue();
  }
});
