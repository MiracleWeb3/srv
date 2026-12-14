'use strict';

// =====================================================================
// Apple Fluid Physics, Unified Gesture Coordinator & Design Primitives
// (WWDC 2018: Springs, Projection, Rubber-banding + Apple HIG Web UI)
// =====================================================================
const Fluid = (() => {
  const reduced = () => matchMedia('(prefers-reduced-motion: reduce)').matches;

  // Apple exponential momentum projection (decel ≈ 0.998 normal, 0.992 snappier).
  function project(velocityPxPerSec, decelerationRate = 0.992) {
    return (velocityPxPerSec / 1000) * decelerationRate / (1 - decelerationRate);
  }

  // Progressive boundary resistance (rubber-banding).
  function rubberband(overshoot, dimension, constant = 0.55) {
    const dim = Math.max(1, dimension);
    return (overshoot * dim * constant) / (dim + constant * Math.abs(overshoot));
  }

  // Interruptible damped harmonic spring parameterized by Apple's (response, damping).
  // Supports mid-flight retargeting while preserving live presentation position & velocity.
  function spring({ from, to, velocity = 0, response = 0.34, damping = 1.0, onUpdate, onDone }) {
    let target = to;
    let x = from;
    let v = velocity;
    let resp = Math.max(0.08, response);
    let damp = Math.max(0.2, damping);
    let raf = 0;
    let done = false;

    if (reduced() || (Math.abs(target - x) < 0.25 && Math.abs(v) < 1)) {
      onUpdate?.(target);
      onDone?.();
      return {
        cancel() { done = true; },
        retarget(nextTo) { target = nextTo; x = nextTo; onUpdate?.(nextTo); },
        value: () => target,
        velocity: () => 0
      };
    }

    let lastT = performance.now();

    function tick(now) {
      if (done) return;
      const dt = Math.min(0.05, Math.max(0.001, (now - lastT) / 1000));
      lastT = now;
      const omega = (2 * Math.PI) / resp;
      const stiffness = omega * omega;
      const dampCoeff = 2 * damp * omega;
      // Sub-step at <= 4ms for unconditional numerical stability on 60–120Hz displays.
      const steps = Math.max(1, Math.ceil(dt / 0.004));
      const h = dt / steps;
      for (let i = 0; i < steps; i++) {
        const a = -stiffness * (x - target) - dampCoeff * v;
        v += a * h;
        x += v * h;
      }
      if (Math.abs(target - x) < 0.35 && Math.abs(v) < 6) {
        done = true;
        raf = 0;
        x = target;
        v = 0;
        onUpdate?.(target);
        onDone?.();
        return;
      }
      onUpdate?.(x);
      raf = requestAnimationFrame(tick);
    }

    raf = requestAnimationFrame(tick);
    return {
      cancel() {
        done = true;
        if (raf) cancelAnimationFrame(raf);
        raf = 0;
      },
      retarget(nextTo, nextOpts = {}) {
        target = nextTo;
        if (typeof nextOpts.velocity === 'number') v = nextOpts.velocity;
        if (typeof nextOpts.response === 'number') resp = Math.max(0.08, nextOpts.response);
        if (typeof nextOpts.damping === 'number') damp = Math.max(0.2, nextOpts.damping);
        if (done) {
          done = false;
          lastT = performance.now();
          raf = requestAnimationFrame(tick);
        }
      },
      value: () => x,
      velocity: () => v
    };
  }

  // Rolling pointer velocity tracker (returns px/s over the most recent ~90ms).
  function velocityTracker() {
    const samples = [];
    return {
      push(pos, t = performance.now()) {
        samples.push([pos, t]);
        while (samples.length > 6 || (samples.length > 2 && t - samples[0][1] > 110)) {
          samples.shift();
        }
      },
      velocity() {
        if (samples.length < 2) return 0;
        const first = samples[0];
        const last = samples[samples.length - 1];
        const dt = (last[1] - first[1]) / 1000;
        if (dt < 0.004) return 0;
        return (last[0] - first[0]) / dt;
      }
    };
  }

  // Unified gesture coordinator so edge-swipe, swipe-row, sheet-drag, and scroll never collide.
  let activeGestureOwner = null;
  const gesture = {
    claim(owner) {
      if (activeGestureOwner && activeGestureOwner !== owner) return false;
      activeGestureOwner = owner;
      return true;
    },
    release(owner) {
      if (activeGestureOwner === owner) activeGestureOwner = null;
    },
    active() {
      return activeGestureOwner;
    },
    isOwnedBy(owner) {
      return activeGestureOwner === owner;
    }
  };

  // Real 1:1 Apple iOS swipe-left row actions (single-open + unified gesture coordination).
  let openSwipeClose = null;
  function attachSwipeRow(wrapEl, contentEl, revealW = 148) {
    let curX = 0;
    let activeSpring = null;
    let startX = 0, startY = 0, baseX = 0;
    let mode = 'idle'; // 'idle' | 'pending' | 'dragging'
    let tracker = null;
    let swiped = false;
    const owner = Symbol('swipe-row');

    function paint(x) {
      curX = x;
      wrapEl.classList.toggle('is-swiping', Math.abs(x) > 0.5);
      contentEl.style.transform = Math.abs(x) < 0.2 ? '' : `translate3d(${x.toFixed(1)}px, 0, 0)`;
    }

    function snapTo(target, velocity = 0) {
      if (activeSpring) activeSpring.cancel();
      if (target < 0) {
        if (openSwipeClose && openSwipeClose !== closeSelf) openSwipeClose();
        openSwipeClose = closeSelf;
      } else if (openSwipeClose === closeSelf) {
        openSwipeClose = null;
      }
      activeSpring = spring({
        from: curX,
        to: target,
        velocity,
        response: 0.28,
        damping: 0.92,
        onUpdate: paint,
        onDone() { activeSpring = null; }
      });
    }

    function closeSelf() {
      if (curX !== 0 || activeSpring) snapTo(0, 0);
    }

    contentEl.addEventListener('touchstart', e => {
      if (e.touches.length !== 1 || (gesture.active() && !gesture.isOwnedBy(owner))) return;
      const t = e.touches[0];
      if (activeSpring) { curX = activeSpring.value(); activeSpring.cancel(); activeSpring = null; }
      baseX = curX;
      startX = t.clientX;
      startY = t.clientY;
      mode = 'pending';
      swiped = false;
      tracker = velocityTracker();
      tracker.push(curX);
    }, { passive: true });

    contentEl.addEventListener('touchmove', e => {
      if (mode === 'idle' || e.touches.length !== 1) return;
      const t = e.touches[0];
      const dx = t.clientX - startX;
      const dy = t.clientY - startY;
      if (mode === 'pending') {
        if (Math.hypot(dx, dy) < 8) return;
        if (Math.abs(dy) > Math.abs(dx) * 1.1 || (baseX === 0 && dx > 0) || !gesture.claim(owner)) {
          mode = 'idle';
          return;
        }
        mode = 'dragging';
        swiped = true;
      }
      if (e.cancelable) e.preventDefault();
      const raw = baseX + dx;
      const next = raw > 0
        ? rubberband(raw, 60, 0.2)
        : (raw < -revealW ? -revealW - rubberband(-raw - revealW, 90, 0.3) : raw);
      paint(next);
      tracker.push(next);
    }, { passive: false });

    function finish() {
      if (mode !== 'dragging') { mode = 'idle'; gesture.release(owner); return; }
      mode = 'idle';
      gesture.release(owner);
      const vx = tracker ? tracker.velocity() : 0;
      const projected = curX + project(vx, 0.990);
      snapTo(projected < -revealW * 0.42 ? -revealW : 0, vx);
    }
    contentEl.addEventListener('touchend', finish, { passive: true });
    contentEl.addEventListener('touchcancel', finish, { passive: true });
    contentEl.addEventListener('click', e => {
      if (swiped) { e.preventDefault(); e.stopPropagation(); swiped = false; return; }
      if (curX < -4) { e.preventDefault(); e.stopPropagation(); snapTo(0, 0); }
    }, true);

    return { close: closeSelf };
  }

  // Interruptible spring bottom-sheet controller (spring open + medium/large detents + 1:1 drag + rubberband + projection).
  function attachSheet(dialogEl, sheetEl, headEl, scrimEl, grabberEl) {
    if (!dialogEl || !sheetEl || !headEl) return { present() {}, reset() {}, setDetent() {}, configureDetents() {} };
    let activeSpring = null;
    let dragStartY = null;
    let dragPointerId = null;
    let dragCommitted = false;
    let suppressGrabberClick = false;
    let baseY = 0;
    let curY = 0;
    let tracker = null;
    let resizable = false;
    let detent = 'large'; // 'medium' | 'large'
    const owner = Symbol('sheet');

    function syncGrabber() {
      if (!grabberEl) return;
      const isPhone = !matchMedia('(min-width: 900px)').matches;
      const isModal = dialogEl.dataset.mode === 'modal';
      const showGrabber = isPhone && !isModal;
      grabberEl.hidden = !showGrabber;
      grabberEl.disabled = false;
      grabberEl.classList.toggle('is-static', !resizable);
      if (resizable) {
        grabberEl.tabIndex = 0;
        grabberEl.removeAttribute('aria-hidden');
        grabberEl.setAttribute('aria-expanded', String(detent === 'large'));
        grabberEl.setAttribute('aria-label', detent === 'large'
          ? 'Collapse sheet to medium height'
          : 'Expand sheet to full height');
      } else {
        grabberEl.tabIndex = -1;
        grabberEl.setAttribute('aria-hidden', 'true');
        grabberEl.removeAttribute('aria-expanded');
        grabberEl.removeAttribute('aria-label');
      }
    }

    function setDetent(next) {
      detent = (resizable && next === 'medium') ? 'medium' : 'large';
      sheetEl.classList.toggle('is-medium', detent === 'medium');
      syncGrabber();
    }

    function configureDetents({ allowMedium = false, initial = 'large' } = {}) {
      const isPhone = !matchMedia('(min-width: 900px)').matches;
      resizable = !!allowMedium && isPhone && dialogEl.dataset.mode !== 'modal';
      setDetent(resizable && initial === 'medium' ? 'medium' : 'large');
    }

    function paint(y) {
      curY = y;
      sheetEl.style.transform = Math.abs(y) < 0.2 ? '' : `translate3d(0, ${y.toFixed(1)}px, 0)`;
      if (scrimEl) {
        const h = Math.max(240, sheetEl.offsetHeight || 420);
        const dim = Math.max(0, Math.min(1, 1 - Math.max(0, y) / h));
        scrimEl.style.opacity = dim.toFixed(3);
      }
    }

    function reset() {
      if (activeSpring) { activeSpring.cancel(); activeSpring = null; }
      dragStartY = null;
      dragPointerId = null;
      dragCommitted = false;
      suppressGrabberClick = false;
      gesture.release(owner);
      curY = 0;
      baseY = 0;
      resizable = false;
      detent = 'large';
      sheetEl.classList.remove('is-medium', 'is-fade-enter');
      sheetEl.style.transform = '';
      if (scrimEl) scrimEl.style.opacity = '';
      syncGrabber();
    }

    function present(opts = {}) {
      const isModal = typeof opts === 'boolean' ? opts : !!opts.isModal;
      const allowMedium = typeof opts === 'object' && !!opts.allowMedium;
      const initialDetent = (typeof opts === 'object' && opts.initialDetent) || 'large';
      reset();
      configureDetents({ allowMedium, initial: initialDetent });
      if (isModal || matchMedia('(min-width: 900px)').matches) return;
      if (reduced()) {
        sheetEl.classList.add('is-fade-enter');
        void sheetEl.offsetWidth;
        requestAnimationFrame(() => sheetEl.classList.remove('is-fade-enter'));
        return;
      }
      const startY = Math.min(260, Math.max(120, (sheetEl.offsetHeight || 360) * 0.45));
      paint(startY);
      activeSpring = spring({
        from: startY,
        to: 0,
        velocity: 0,
        response: 0.32,
        damping: 1.0,
        onUpdate: paint,
        onDone() {
          activeSpring = null;
          paint(0);
        }
      });
    }

    if (grabberEl) {
      grabberEl.onclick = e => {
        e.stopPropagation();
        if (suppressGrabberClick) {
          suppressGrabberClick = false;
          return;
        }
        if (!resizable) return;
        setDetent(detent === 'medium' ? 'large' : 'medium');
      };
    }

    headEl.onpointerdown = e => {
      if (matchMedia('(min-width: 900px)').matches) return;
      if (e.target.closest('button:not(#sheet-grabber)') || !e.isPrimary || dialogEl.dataset.mode === 'modal') return;
      if (gesture.active() && !gesture.isOwnedBy(owner)) return;
      if (activeSpring) {
        curY = activeSpring.value();
        activeSpring.cancel();
        activeSpring = null;
      } else {
        curY = 0;
      }
      baseY = curY;
      dragStartY = e.clientY;
      dragPointerId = e.pointerId;
      dragCommitted = false;
      tracker = velocityTracker();
      tracker.push(curY);
    };

    headEl.onpointermove = e => {
      if (dragStartY === null || e.pointerId !== dragPointerId) return;
      const dy = e.clientY - dragStartY;
      if (!dragCommitted) {
        if (Math.abs(dy) < 6) return;
        if (!gesture.claim(owner)) {
          dragStartY = null;
          dragPointerId = null;
          return;
        }
        dragCommitted = true;
        suppressGrabberClick = true;
        try { headEl.setPointerCapture(e.pointerId); } catch {}
      }
      const raw = baseY + dy;
      const y = raw < 0 ? rubberband(raw, 220, 0.42) : raw;
      paint(y);
      tracker.push(y);
    };

    function finishDrag() {
      if (dragStartY === null) return;
      const wasDragged = dragCommitted;
      dragStartY = null;
      dragPointerId = null;
      dragCommitted = false;
      gesture.release(owner);
      if (!wasDragged) {
        suppressGrabberClick = false;
        return;
      }
      setTimeout(() => { suppressGrabberClick = false; }, 0);
      const vy = tracker ? tracker.velocity() : 0;
      const h = Math.max(240, sheetEl.offsetHeight || 420);
      const projected = curY + project(vy, 0.992);

      // Dragging up in medium detent expands to large detent.
      if (resizable && detent === 'medium' && (projected < -36 || curY < -28)) {
        setDetent('large');
        activeSpring = spring({
          from: Math.min(curY + 48, 84),
          to: 0,
          velocity: Math.min(vy, -120),
          response: 0.32,
          damping: 1.0,
          onUpdate: paint,
          onDone() { activeSpring = null; paint(0); }
        });
        return;
      }

      // Moderate downward drag from large detent steps down to medium; fast flick or deep drag dismisses.
      const fastDismiss = projected > Math.min(260, h * 0.62) || curY > h * 0.48;
      const stepToMedium = resizable && detent === 'large' && !fastDismiss && (projected > 72 || curY > 64);
      if (stepToMedium) {
        setDetent('medium');
        activeSpring = spring({
          from: Math.max(-36, Math.min(curY - 40, 40)),
          to: 0,
          velocity: vy * 0.4,
          response: 0.32,
          damping: 1.0,
          onUpdate: paint,
          onDone() { activeSpring = null; paint(0); }
        });
        return;
      }

      const shouldClose = fastDismiss || projected > Math.min(140, h * 0.34) || curY > h * 0.36;
      if (shouldClose) {
        activeSpring = spring({
          from: curY,
          to: h + 24,
          velocity: Math.max(vy, 240),
          response: 0.26,
          damping: 1.0,
          onUpdate: paint,
          onDone() {
            reset();
            dialogEl.close();
          }
        });
      } else {
        activeSpring = spring({
          from: curY,
          to: 0,
          velocity: vy,
          response: 0.34,
          damping: 0.88,
          onUpdate: paint,
          onDone() {
            activeSpring = null;
            paint(0);
          }
        });
      }
    }

    headEl.onpointerup = finishDrag;
    headEl.onpointercancel = finishDrag;
    return { present, reset, setDetent, configureDetents };
  }

  // Interruptible Fluid spring mobile drawer (1:1 horizontal drag + velocity handoff + backdrop sync).
  function attachDrawer(sidebarEl, backdropEl, { onOpenChange } = {}) {
    if (!sidebarEl) return { setOpen() {}, isOpen: () => false };
    let open = false;
    let activeSpring = null;
    let curX = -320;
    let dragMode = 'idle'; // 'idle' | 'pending' | 'dragging'
    let startX = 0, startY = 0, baseX = 0;
    let tracker = null;
    const owner = Symbol('mobile-drawer');

    const drawerW = () => Math.max(240, sidebarEl.offsetWidth || Math.min(window.innerWidth * 0.86, 316));

    function paint(x, w = drawerW()) {
      curX = x;
      const progress = Math.max(0, Math.min(1, 1 + x / w));
      sidebarEl.style.transform = `translate3d(${x.toFixed(1)}px, 0, 0)`;
      if (backdropEl) {
        backdropEl.hidden = progress <= 0.004;
        backdropEl.style.opacity = progress.toFixed(3);
      }
    }

    function clearInline() {
      sidebarEl.classList.remove('is-dragging');
      sidebarEl.style.transform = '';
      if (backdropEl) {
        backdropEl.style.opacity = '';
        backdropEl.hidden = !open;
      }
    }

    function finishState(nextOpen) {
      open = nextOpen;
      document.body.classList.toggle('drawer-open', open);
      clearInline();
      onOpenChange?.(open);
    }

    function setOpen(nextOpen, velocity = 0) {
      const phone = !matchMedia('(min-width: 900px)').matches;
      const targetOpen = !!nextOpen && phone;
      const wasAnimating = !!activeSpring || sidebarEl.classList.contains('is-dragging');
      if (activeSpring) {
        curX = activeSpring.value();
        activeSpring.cancel();
        activeSpring = null;
      }
      if (!phone) {
        finishState(false);
        return;
      }
      // Avoid spurious off-screen springs or backdrop flashes when already settled in targetOpen.
      if (!wasAnimating && open === targetOpen) {
        clearInline();
        return;
      }
      const w = drawerW();
      if (reduced()) {
        finishState(targetOpen);
        return;
      }
      if (!sidebarEl.classList.contains('is-dragging')) {
        curX = open ? 0 : -w;
      }
      sidebarEl.classList.add('is-dragging');
      if (backdropEl) backdropEl.hidden = false;
      document.body.classList.toggle('drawer-open', targetOpen);
      const targetX = targetOpen ? 0 : -w - 8;
      paint(curX, w);
      activeSpring = spring({
        from: curX,
        to: targetX,
        velocity,
        response: 0.30,
        damping: 1.0,
        onUpdate: x => paint(x, w),
        onDone() {
          activeSpring = null;
          finishState(targetOpen);
        }
      });
    }

    sidebarEl.addEventListener('touchstart', e => {
      if (matchMedia('(min-width: 900px)').matches || (!open && !activeSpring) || e.touches.length !== 1) return;
      if (gesture.active() && !gesture.isOwnedBy(owner)) return;
      const t = e.touches[0];
      if (activeSpring) {
        curX = activeSpring.value();
        activeSpring.cancel();
        activeSpring = null;
      } else {
        curX = 0;
      }
      baseX = curX;
      startX = t.clientX;
      startY = t.clientY;
      dragMode = 'pending';
      tracker = velocityTracker();
      tracker.push(curX);
    }, { passive: true });

    sidebarEl.addEventListener('touchmove', e => {
      if (dragMode === 'idle' || e.touches.length !== 1) return;
      const t = e.touches[0];
      const dx = t.clientX - startX;
      const dy = t.clientY - startY;
      if (dragMode === 'pending') {
        if (Math.hypot(dx, dy) < 8) return;
        if (Math.abs(dy) > Math.abs(dx) * 1.1 || (baseX === 0 && dx > 12) || !gesture.claim(owner)) {
          dragMode = 'idle';
          return;
        }
        dragMode = 'dragging';
        sidebarEl.classList.add('is-dragging');
      }
      if (e.cancelable) e.preventDefault();
      const w = drawerW();
      const raw = baseX + dx;
      const next = raw > 0 ? rubberband(raw, 72, 0.25) : Math.max(-w - 16, raw);
      paint(next, w);
      tracker.push(next);
    }, { passive: false });

    function finishTouch() {
      if (dragMode !== 'dragging') {
        dragMode = 'idle';
        gesture.release(owner);
        return;
      }
      dragMode = 'idle';
      gesture.release(owner);
      const w = drawerW();
      const vx = tracker ? tracker.velocity() : 0;
      const projected = curX + project(vx, 0.990);
      const keepOpen = projected > -w * 0.45;
      setOpen(keepOpen, vx);
    }

    sidebarEl.addEventListener('touchend', finishTouch, { passive: true });
    sidebarEl.addEventListener('touchcancel', finishTouch, { passive: true });

    return { setOpen, isOpen: () => open };
  }

  // Shared-geometry gliding pill (matchedGeometryEffect) for tab bars & segmented controls.
  function syncSlidingPill(container, activeEl, className = 'fluid-glide') {
    if (!container) return;
    let glide = container.querySelector(':scope > .' + className);
    if (!activeEl || activeEl.hidden || !activeEl.offsetWidth) {
      if (glide) glide.style.opacity = '0';
      return;
    }
    if (!glide) {
      glide = document.createElement('span');
      glide.className = className;
      glide.setAttribute('aria-hidden', 'true');
      container.prepend(glide);
    }
    const x = activeEl.offsetLeft;
    const y = activeEl.offsetTop;
    const w = activeEl.offsetWidth;
    const h = activeEl.offsetHeight;
    const first = !glide.dataset.ready || reduced();
    if (first) glide.classList.add('is-snap');
    glide.style.width = `${w}px`;
    glide.style.height = `${h}px`;
    glide.style.transform = `translate3d(${x}px, ${y}px, 0)`;
    glide.style.opacity = '1';
    if (first) {
      glide.dataset.ready = '1';
      void glide.offsetWidth;
      glide.classList.remove('is-snap');
    }
  }

  // Real pointer-tracked Liquid Glass Fresnel specular highlight (--gx) on fine-pointer desktops.
  let glintInstalled = false;
  function installSpecularGlint() {
    if (glintInstalled || !matchMedia('(hover: hover) and (pointer: fine)').matches) return;
    glintInstalled = true;
    const SEL = '.session-card, .sheet, .empty-card, .hub-quick-tile';
    let pendingTarget = null;
    let pendingX = 0;
    let raf = 0;
    document.addEventListener('pointermove', e => {
      if (reduced() || e.pointerType === 'touch') return;
      const target = e.target?.closest?.(SEL);
      if (!target) return;
      pendingTarget = target;
      pendingX = e.clientX;
      if (!raf) {
        raf = requestAnimationFrame(() => {
          raf = 0;
          if (!pendingTarget || !pendingTarget.isConnected) return;
          const r = pendingTarget.getBoundingClientRect();
          if (r.width < 16) return;
          const pct = Math.max(6, Math.min(94, ((pendingX - r.left) / r.width) * 100));
          pendingTarget.style.setProperty('--gx', pct.toFixed(1) + '%');
        });
      }
    }, { passive: true });
  }

  // Z-depth background recession sync whenever the modal/sheet <dialog> opens or closes.
  function installDialogDepthSync(dialogEl) {
    if (!dialogEl || dialogEl.dataset.depthSynced) return;
    dialogEl.dataset.depthSynced = '1';
    const sync = () => {
      document.documentElement.classList.toggle('has-dialog-open', !!dialogEl.open);
    };
    const obs = new MutationObserver(sync);
    obs.observe(dialogEl, { attributes: true, attributeFilter: ['open'] });
    dialogEl.addEventListener('close', sync);
    sync();
  }

  if (typeof document !== 'undefined') {
    const boot = () => {
      installSpecularGlint();
      installDialogDepthSync(document.getElementById('dialog'));
    };
    if (document.readyState === 'loading') {
      document.addEventListener('DOMContentLoaded', boot, { once: true });
    } else {
      boot();
    }
  }

  return {
    reduced, project, rubberband, spring, velocityTracker, gesture,
    attachSwipeRow, attachSheet, attachDrawer, syncSlidingPill,
    installSpecularGlint, installDialogDepthSync
  };
})();

// =====================================================================
// Shared Apple HIG Web Design System Primitives (DOM API only)
// =====================================================================
const UI = (() => {
  function svgIcon(paths) {
    const ns = 'http://www.w3.org/2000/svg';
    const s = document.createElementNS(ns, 'svg');
    s.setAttribute('viewBox', '0 0 24 24');
    s.setAttribute('aria-hidden', 'true');
    for (const d of paths) {
      const p = document.createElementNS(ns, 'path');
      p.setAttribute('d', d);
      s.append(p);
    }
    return s;
  }

  function group(label, rows, footer = '') {
    const sec = document.createElement('div');
    sec.className = 'sheet-group-wrap';
    if (label) {
      const h = document.createElement('div');
      h.className = 'sheet-group-label';
      h.textContent = label;
      sec.append(h);
    }
    const card = document.createElement('div');
    card.className = 'sheet-group';
    card.append(...rows);
    sec.append(card);
    if (footer) {
      const note = document.createElement('div');
      note.className = 'sheet-group-footer';
      note.textContent = footer;
      sec.append(note);
    }
    return sec;
  }

  function row(iconEl, label, action, opts = {}) {
    const el = document.createElement('button');
    el.type = 'button';
    el.className = 'sheet-row' + (opts.danger ? ' is-danger' : '');
    el.onclick = async () => {
      try { await action(); }
      catch (e) { if (typeof notice === 'function') notice(e.message || 'Action failed'); }
    };
    if (iconEl) {
      const lead = document.createElement('span');
      lead.className = 'sheet-row-ico';
      lead.append(iconEl);
      el.append(lead);
    }
    const text = document.createElement('span');
    text.className = 'sheet-row-label';
    text.textContent = label;
    el.append(text);
    if (opts.hint) {
      const h = document.createElement('span');
      h.className = 'sheet-row-hint';
      h.textContent = opts.hint;
      el.append(h);
    }
    if (opts.chevron !== false) {
      const ch = document.createElement('span');
      ch.className = 'sheet-row-chev';
      ch.append(svgIcon(['M9 18l6-6-6-6']));
      el.append(ch);
    }
    return el;
  }

  function switchRow(iconEl, label, initial, onToggle, opts = {}) {
    let checked = !!initial;
    const el = document.createElement('button');
    el.type = 'button';
    el.className = 'sheet-row sheet-switch-row';
    el.setAttribute('role', 'switch');
    el.setAttribute('aria-checked', String(checked));

    if (iconEl) {
      const lead = document.createElement('span');
      lead.className = 'sheet-row-ico';
      lead.append(iconEl);
      el.append(lead);
    }
    const text = document.createElement('span');
    text.className = 'sheet-row-label';
    text.textContent = label;

    const track = document.createElement('span');
    track.className = 'ui-switch';
    track.setAttribute('aria-hidden', 'true');
    const thumb = document.createElement('span');
    thumb.className = 'ui-switch-thumb';
    track.append(thumb);

    const setChecked = next => {
      checked = !!next;
      el.setAttribute('aria-checked', String(checked));
    };

    el.onclick = async () => {
      setChecked(!checked);
      if (opts.haptics !== false && typeof prefs === 'function' && prefs('haptics', true)) {
        navigator.vibrate?.(8);
      }
      try { await onToggle(checked, setChecked); }
      catch (e) {
        setChecked(!checked);
        if (typeof notice === 'function') notice(e.message || 'Action failed');
      }
    };
    el.append(text, track);
    el.setChecked = setChecked;
    return el;
  }

  function segmentedRow(iconEl, label, options, initial, onChange, ariaLabel) {
    let current = initial;
    const el = document.createElement('div');
    el.className = 'sheet-row sheet-static-row';
    if (iconEl) {
      const lead = document.createElement('span');
      lead.className = 'sheet-row-ico';
      lead.append(iconEl);
      el.append(lead);
    }
    const text = document.createElement('span');
    text.className = 'sheet-row-label';
    text.textContent = label;

    const seg = document.createElement('div');
    seg.className = 'theme-seg';
    seg.setAttribute('role', 'group');
    seg.setAttribute('aria-label', ariaLabel || label);

    const btns = [];
    const sync = val => {
      current = val;
      for (const [id, b] of btns) b.setAttribute('aria-pressed', String(current === id));
    };
    for (const [id, titleTxt] of options) {
      const b = document.createElement('button');
      b.type = 'button';
      b.textContent = titleTxt;
      b.onclick = () => {
        sync(id);
        onChange(id, sync);
      };
      btns.push([id, b]);
      seg.append(b);
    }
    sync(initial);
    el.append(text, seg);
    el.syncValue = sync;
    return el;
  }

  function popupRow(iconEl, label, options, current, onChange) {
    const el = document.createElement('div');
    el.className = 'sheet-row sheet-static-row';
    if (iconEl) {
      const lead = document.createElement('span');
      lead.className = 'sheet-row-ico';
      lead.append(iconEl);
      el.append(lead);
    }
    const text = document.createElement('label');
    text.className = 'sheet-row-label';
    text.textContent = label;

    const wrap = document.createElement('div');
    wrap.className = 'ui-popup-wrap';
    const sel = document.createElement('select');
    sel.className = 'ui-popup-select';
    sel.setAttribute('aria-label', label);
    for (const [val, titleTxt] of options) {
      const opt = document.createElement('option');
      opt.value = val;
      opt.textContent = titleTxt;
      if (val === current) opt.selected = true;
      sel.append(opt);
    }
    sel.onchange = () => onChange(sel.value);
    const chev = document.createElement('span');
    chev.className = 'ui-popup-chev';
    chev.setAttribute('aria-hidden', 'true');
    chev.append(svgIcon(['M7 15l5 5 5-5', 'M7 9l5-5 5 5']));
    wrap.append(sel, chev);

    el.append(text, wrap);
    return el;
  }

  function emptyState({ iconEl, title, subtitle, actions = [] }) {
    const wrap = document.createElement('div');
    wrap.className = 'hub-empty-hero';
    if (iconEl) wrap.append(iconEl);
    const h2 = document.createElement('h2');
    h2.textContent = title;
    const p = document.createElement('p');
    p.textContent = subtitle;
    wrap.append(h2, p);
    if (actions.length) {
      const bar = document.createElement('div');
      bar.className = 'empty-actions';
      bar.append(...actions);
      wrap.append(bar);
    }
    return wrap;
  }

  return { group, row, switchRow, segmentedRow, popupRow, emptyState };
})();

window.Fluid = Fluid;
window.UI = UI;
