'use strict';
let viewportRaf = 0;
let lastVvh = -1;
let lastVvt = -1;
let lastCompact = null;

function applyViewport() {
  viewportRaf = 0;
  const view = window.visualViewport;
  const root = document.documentElement;
  const height = Math.round(view?.height ?? window.innerHeight);
  const zoomed = !!(view && view.scale > 1.02);
  const top = zoomed ? 0 : Math.round(view?.offsetTop ?? 0);
  const compact = height < 460;
  if (height !== lastVvh) {
    lastVvh = height;
    root.style.setProperty('--vvh', height + 'px');
  }
  if (top !== lastVvt) {
    lastVvt = top;
    root.style.setProperty('--vvt', top + 'px');
  }
  if (compact !== lastCompact) {
    lastCompact = compact;
    root.toggleAttribute('data-compact', compact);
  }
}

function layoutViewport() {
  if (viewportRaf) return;
  viewportRaf = requestAnimationFrame(applyViewport);
}

window.visualViewport?.addEventListener('resize', layoutViewport);
window.visualViewport?.addEventListener('scroll', layoutViewport);
window.addEventListener('resize', layoutViewport);
applyViewport();
