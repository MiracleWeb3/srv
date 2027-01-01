'use strict';

(() => {
  let raf = 0;
  let lastH = -1;
  let lastT = -1;
  let lastKb = false;
  let lastCompact = false;
  let fullH = Math.round(window.innerHeight);
  let lastOrientW = Math.round(window.innerWidth);

  function apply() {
    raf = 0;
    const vv = window.visualViewport;
    const root = document.documentElement;
    const w = Math.round(window.innerWidth);
    const h = Math.round(vv?.height ?? window.innerHeight);
    const zoomed = !!(vv && vv.scale > 1.02);
    const top = zoomed ? 0 : Math.round(vv?.offsetTop ?? 0);

    // Reset full-height baseline on orientation / window width change.
    if (Math.abs(w - lastOrientW) > 40) {
      lastOrientW = w;
      fullH = Math.max(h, Math.round(window.innerHeight));
    } else if (!zoomed && h > fullH) {
      fullH = h;
    }

    const kbOpen = !zoomed && (fullH - h) > 130;
    const compact = h < 460;

    if (h !== lastH) {
      lastH = h;
      root.style.setProperty('--vvh', h + 'px');
      if (kbOpen) {
        requestAnimationFrame(() => window.srvSyncKeyboardView?.());
      }
    }
    if (top !== lastT) {
      lastT = top;
      root.style.setProperty('--vvt', top + 'px');
    }
    if (kbOpen !== lastKb) {
      lastKb = kbOpen;
      root.dataset.kb = kbOpen ? '1' : '0';
      requestAnimationFrame(() => window.srvSyncKeyboardView?.());
      if (kbOpen) {
        setTimeout(() => window.srvSyncKeyboardView?.(), 120);
      }
      window.dispatchEvent(new CustomEvent('srv:keyboard', { detail: { open: kbOpen } }));
    }
    if (compact !== lastCompact) {
      lastCompact = compact;
      root.toggleAttribute('data-compact', compact);
    }
  }

  function schedule() {
    if (!raf) raf = requestAnimationFrame(apply);
  }

  window.srvViewport = {
    isKeyboardOpen: () => lastKb,
    fullHeight: () => fullH,
    height: () => (lastH > 0 ? lastH : Math.round(window.innerHeight))
  };

  window.visualViewport?.addEventListener('resize', schedule);
  window.visualViewport?.addEventListener('scroll', schedule);
  window.addEventListener('resize', schedule);
  apply();
})();
