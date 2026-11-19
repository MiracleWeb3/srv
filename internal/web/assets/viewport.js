'use strict';
function layoutViewport() {
  const view = window.visualViewport;
  const root = document.documentElement;
  const height = view?.height ?? window.innerHeight;
  root.style.setProperty('--vvh', height + 'px');
  root.style.setProperty('--vvt', (view?.offsetTop ?? 0) + 'px');
  root.toggleAttribute('data-compact', height < 460);
}
window.visualViewport?.addEventListener('resize', layoutViewport);
window.visualViewport?.addEventListener('scroll', layoutViewport);
window.addEventListener('resize', layoutViewport);
layoutViewport();
