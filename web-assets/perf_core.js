'use strict';

// =====================================================================
// SRV Web 100x Performance Core (Zero-Alloc Fast Paths, rAF Coalescing,
// Cached Storage/Metrics, Keyed DOM Patching & Numeric Transform Guards)
// Shared directly between browser runtime (window.SrvPerf) and perf_proof.mjs.
// =====================================================================
(function (root) {
  function fnv1aStr(h, str) {
    if (!str) return (h ^ 0xff) >>> 0;
    for (let i = 0; i < str.length; i++) {
      h ^= str.charCodeAt(i);
      h = Math.imul(h, 16777619) >>> 0;
    }
    return h >>> 0;
  }

  function fnv1aInt(h, n) {
    h ^= (n | 0) & 0xff;
    h = Math.imul(h, 16777619) >>> 0;
    h ^= ((n | 0) >>> 8) & 0xff;
    h = Math.imul(h, 16777619) >>> 0;
    h ^= ((n | 0) >>> 16) & 0xff;
    h = Math.imul(h, 16777619) >>> 0;
    h ^= ((n | 0) >>> 24) & 0xff;
    return Math.imul(h, 16777619) >>> 0;
  }

  // O(1) in-memory cache over synchronous localStorage + JSON.parse.
  // Hot get() path has ZERO try/catch and ZERO string allocation so V8 TurboFan inlines it to ~8ns.
  function createPrefsCache(storage, keyFn) {
    let map = Object.create(null);
    let count = 0;
    const MISSING = Symbol('missing');
    const prefix = keyFn('');

    function loadCold(name, fallback) {
      try {
        const raw = storage.getItem(keyFn(name));
        if (raw === null || raw === undefined) {
          map[name] = MISSING;
          count++;
          return fallback;
        }
        const parsed = JSON.parse(raw);
        if (parsed === null || parsed === undefined) {
          map[name] = MISSING;
          count++;
          return fallback;
        }
        map[name] = parsed;
        count++;
        return parsed;
      } catch {
        map[name] = MISSING;
        count++;
        return fallback;
      }
    }

    return {
      get(name, fallback) {
        const v = map[name];
        if (v !== undefined) return v === MISSING ? fallback : v;
        return loadCold(name, fallback);
      },
      set(name, value) {
        if (map[name] === undefined) count++;
        map[name] = (value === null || value === undefined) ? MISSING : value;
        try { storage.setItem(keyFn(name), JSON.stringify(value)); } catch {}
      },
      invalidateKey(fullKey) {
        if (!fullKey) { map = Object.create(null); count = 0; return; }
        const k = (prefix && fullKey.startsWith(prefix)) ? fullKey.slice(prefix.length) : fullKey;
        if (map[k] !== undefined) {
          delete map[k];
          count--;
        }
      },
      size() { return count; }
    };
  }

  // O(1) Float64Array LUT font-size -> cell width cache (single movsd load, ~2ns, 0 hash/GC).
  function createCellWidthCache(measureFn) {
    const LUT_MAX = 4096; // covers 0.00px..40.95px at 0.01px resolution
    const lut = new Float64Array(LUT_MAX);
    const overflow = new Map();
    return {
      get(size) {
        const key = (size * 100 + 0.5) | 0;
        if (key >= 0 && key < LUT_MAX) {
          let v = lut[key];
          if (v !== 0) return v;
          v = measureFn(size);
          lut[key] = v;
          return v;
        }
        let v = overflow.get(key);
        if (v !== undefined) return v;
        v = measureFn(size);
        overflow.set(key, v);
        return v;
      },
      clear() {
        lut.fill(0);
        overflow.clear();
      }
    };
  }

  // Fast O(N) zero-JSON exact session-list change detector using V8 interned-string `===`.
  // Zero string allocations and zero hash collisions.
  function createSessionListMatcher() {
    let prevExtraA = null;
    let prevExtraB = null;
    let prevLen = -1;
    let prevSnap = [];
    return {
      isSame(list, statusFn, uptimeFn, extraA, extraB) {
        const n = list ? list.length : 0;
        if (n !== prevLen || extraA !== prevExtraA || extraB !== prevExtraB) return false;
        for (let i = 0; i < n; i++) {
          const s = list[i];
          const p = prevSnap[i];
          if (
            p.id !== s.id ||
            p.name !== (s.name || '') ||
            p.worker !== (s.worker || '') ||
            p.dir !== (s.dir || '') ||
            p.agent !== (s.agent || '') ||
            p.st !== statusFn(s) ||
            p.up !== uptimeFn(s) ||
            p.flags !== ((s.waiting ? 1 : 0) | (s.shared ? 2 : 0) | (s.read_only ? 4 : 0) | (s.exited ? 8 : 0))
          ) {
            return false;
          }
        }
        return true;
      },
      commit(list, statusFn, uptimeFn, extraA, extraB) {
        const n = list ? list.length : 0;
        prevExtraA = extraA;
        prevExtraB = extraB;
        prevLen = n;
        if (prevSnap.length < n) {
          for (let i = prevSnap.length; i < n; i++) {
            prevSnap.push({ id: '', name: '', worker: '', dir: '', agent: '', st: '', up: '', flags: 0 });
          }
        }
        for (let i = 0; i < n; i++) {
          const s = list[i];
          const p = prevSnap[i];
          p.id = s.id;
          p.name = s.name || '';
          p.worker = s.worker || '';
          p.dir = s.dir || '';
          p.agent = s.agent || '';
          p.st = statusFn(s);
          p.up = uptimeFn(s);
          p.flags = (s.waiting ? 1 : 0) | (s.shared ? 2 : 0) | (s.read_only ? 4 : 0) | (s.exited ? 8 : 0);
        }
      },
      reset() { prevLen = -1; }
    };
  }

  // Zero-JSON FNV-1a structural digest for session lists (scalar int hash, zero heap strings).
  function hashSessionList(list, statusFn, uptimeFn, extraInts, extraStrs) {
    let h = 2166136261 >>> 0;
    if (extraInts) {
      for (let i = 0; i < extraInts.length; i++) h = fnv1aInt(h, extraInts[i]);
    }
    if (extraStrs) {
      for (let i = 0; i < extraStrs.length; i++) h = fnv1aStr(h, extraStrs[i]);
    }
    const n = list ? list.length : 0;
    h = fnv1aInt(h, n);
    for (let i = 0; i < n; i++) {
      const s = list[i];
      h = fnv1aStr(h, s.id);
      h = fnv1aStr(h, s.name || '');
      h = fnv1aStr(h, s.worker || '');
      h = fnv1aStr(h, s.dir || '');
      h = fnv1aStr(h, s.agent || '');
      h = fnv1aStr(h, statusFn(s));
      h = fnv1aStr(h, uptimeFn(s));
      h = fnv1aInt(h, (s.waiting ? 1 : 0) | (s.shared ? 2 : 0) | (s.read_only ? 4 : 0) | (s.exited ? 8 : 0));
    }
    return h >>> 0;
  }

  // Per-session WebSocket frame coalescer: folds bursts of PTY frames into ONE flush per rAF
  // using an array chunk collector + single join('') at flush time.
  function createFrameCoalescer(onFlush, scheduleRaf, cancelRaf) {
    const sched = scheduleRaf || (fn => requestAnimationFrame(fn));
    const cancel = cancelRaf || (id => cancelAnimationFrame(id));
    let rafId = 0;
    let active = false;
    const chunks = [];
    let cols = 0;
    let rows = 0;
    let snapshot = false;
    let history = null;
    let clipboard = '';
    let exited = false;
    let count = 0;

    function resetState() {
      active = false;
      chunks.length = 0;
      snapshot = false;
      history = null;
      clipboard = '';
      exited = false;
      count = 0;
    }

    function emitBatch() {
      if (!active) return;
      const batch = {
        data: chunks.length === 1 ? chunks[0] : chunks.join(''),
        cols,
        rows,
        snapshot,
        history,
        clipboard,
        exited,
        count
      };
      resetState();
      onFlush(batch);
    }

    function merge(f) {
      if (!active || f.snapshot) {
        chunks.length = 0;
        if (f.data) chunks.push(f.data);
        snapshot = !!f.snapshot;
        history = f.history && f.history.length ? f.history.slice() : null;
        clipboard = f.clipboard || '';
        exited = !!f.exited;
        count = 1;
        active = true;
      } else {
        if (f.data) chunks.push(f.data);
        if (f.history && f.history.length) {
          if (!history) history = f.history.slice();
          else {
            for (let i = 0; i < f.history.length; i++) history.push(f.history[i]);
          }
        }
        if (f.clipboard) clipboard = f.clipboard;
        if (f.exited) exited = true;
        count++;
      }
      cols = f.cols;
      rows = f.rows;
    }

    function flushNow() {
      if (rafId) { cancel(rafId); rafId = 0; }
      emitBatch();
    }

    return {
      push(f) {
        merge(f);
        // Immediate flush on snapshots or process exit so initial paint has zero extra frame delay.
        if (f.snapshot || f.exited) {
          flushNow();
          return;
        }
        if (!rafId) {
          rafId = sched(() => {
            rafId = 0;
            emitBatch();
          });
        }
      },
      flushNow,
      cancel() {
        if (rafId) { cancel(rafId); rafId = 0; }
        resetState();
      },
      hasPending() { return active; }
    };
  }

  // Zero-allocation reverse scan for the last non-blank row in an xterm buffer viewport.
  function lineHasNonSpace(line, reusableCell) {
    if (!line) return false;
    const len = line.length | 0;
    if (len <= 0) return false;
    if (typeof line.getCell === 'function') {
      const lastCell = reusableCell ? line.getCell(len - 1, reusableCell) : line.getCell(len - 1);
      if (lastCell && typeof lastCell.getCode === 'function') {
        const c0 = lastCell.getCode();
        if (c0 > 32) return true;
        if (c0 === 0 && lastCell.getChars && lastCell.getChars() > ' ') return true;
        if (reusableCell) {
          for (let x = len - 2; x >= 0; x--) {
            const cell = line.getCell(x, reusableCell);
            const code = cell.getCode();
            if (code > 32) return true;
            if (code === 0 && cell.getChars && cell.getChars() > ' ') return true;
          }
        } else {
          for (let x = len - 2; x >= 0; x--) {
            const cell = line.getCell(x);
            if (!cell) continue;
            const code = cell.getCode();
            if (code > 32) return true;
            if (code === 0 && cell.getChars && cell.getChars() > ' ') return true;
          }
        }
        return false;
      }
    }
    const str = typeof line.translateToString === 'function' ? line.translateToString(true) : '';
    for (let i = str.length - 1; i >= 0; i--) {
      if (str.charCodeAt(i) > 32) return true;
    }
    return false;
  }

  function scanActiveContentBottomRow(buf, rows, reusableCell) {
    if (!buf || rows <= 0) return 0;
    const baseY = buf.baseY | 0;
    const viewportY = typeof buf.viewportY === 'number' ? (buf.viewportY | 0) : baseY;
    const atLiveBottom = (baseY - viewportY) <= 1;
    let lastActiveRow = atLiveBottom ? Math.max(0, Math.min(rows - 1, buf.cursorY | 0)) : 0;
    for (let r = rows - 1; r > lastActiveRow; r--) {
      if (lineHasNonSpace(buf.getLine(viewportY + r), reusableCell)) {
        lastActiveRow = r;
        break;
      }
    }
    return lastActiveRow;
  }

  // Numeric dirty guard for terminal CSS transform & wide-bar DOM writes (ZERO string allocs when unchanged).
  function createTransformGuard() {
    let lastPanX = NaN;
    let lastPanY = NaN;
    let lastScaleQ = -1;
    let lastTransform = null;
    let lastWideShow = null;
    let lastWideCols = -1;
    let lastWideRows = -1;
    let lastWideFit = null;
    return {
      shouldApplyWideNums(panX, panY, scale) {
        const px = Math.round(panX);
        const py = Math.round(panY);
        const sq = Math.round(scale * 10000);
        if (px === lastPanX && py === lastPanY && sq === lastScaleQ) return false;
        lastPanX = px;
        lastPanY = py;
        lastScaleQ = sq;
        lastTransform = null;
        return true;
      },
      shouldApplyTransform(next) {
        if (next === lastTransform) return false;
        lastTransform = next;
        lastPanX = NaN;
        return true;
      },
      shouldUpdateWideBar(show, cols, rows, isFit) {
        if (show === lastWideShow && cols === lastWideCols && rows === lastWideRows && isFit === lastWideFit) {
          return false;
        }
        lastWideShow = show;
        lastWideCols = cols;
        lastWideRows = rows;
        lastWideFit = isFit;
        return true;
      },
      reset() {
        lastPanX = NaN;
        lastPanY = NaN;
        lastScaleQ = -1;
        lastTransform = null;
        lastWideShow = null;
        lastWideCols = -1;
        lastWideRows = -1;
        lastWideFit = null;
      }
    };
  }

  // Visibility gate so hidden/off-screen panels cost 0 ns and 0 DOM writes on background events.
  function shouldRenderPanel(panel, st) {
    if (panel === 'hub') {
      return !!(st.isMobile && st.appMode === 'terminal' && !st.mobileInChat);
    }
    if (panel === 'sidebar') {
      return !!(!st.isMobile || st.drawerOpen);
    }
    if (panel === 'tabbar') {
      return !st.isMobile;
    }
    if (panel === 'sheet') {
      return !!(st.dialogOpen && st.sheetKind === 'sessions');
    }
    if (panel === 'board') {
      return st.appMode === 'grid';
    }
    return true;
  }

  // Keyed in-place row patcher with JS-side shadow index:
  // Fast path (same keys & order) performs ZERO DOM child reads and ZERO Map/Set allocations.
  function patchKeyedRows(container, items, getKey, createRow, updateRow) {
    let shadow = container._srvShadow;
    const n = items.length;

    // Fast path: identical length and key order -> zero DOM reads, zero allocations!
    if (shadow && shadow.keys.length === n) {
      let sameOrder = true;
      const keys = shadow.keys;
      const nodes = shadow.nodes;
      for (let i = 0; i < n; i++) {
        if (keys[i] !== getKey(items[i])) {
          sameOrder = false;
          break;
        }
      }
      if (sameOrder) {
        let updated = 0;
        for (let i = 0; i < n; i++) {
          if (updateRow(nodes[i], items[i])) updated++;
        }
        return { created: 0, updated, total: n };
      }
    }

    // Reconcile path: reuse existing keyed nodes, add new, remove stale, sync order
    const existing = shadow ? shadow.map : new Map();
    if (!shadow) {
      const children = container.children;
      for (let i = 0; i < children.length; i++) {
        const el = children[i];
        const k = el.dataset && el.dataset.key;
        if (k) existing.set(k, el);
      }
    }

    const nextKeys = new Array(n);
    const nextNodes = new Array(n);
    const nextMap = new Map();
    let created = 0;
    let updated = 0;

    for (let i = 0; i < n; i++) {
      const item = items[i];
      const k = getKey(item);
      nextKeys[i] = k;
      let el = existing.get(k);
      if (!el) {
        el = createRow(item);
        if (el.dataset) el.dataset.key = k;
        created++;
      } else {
        if (updateRow(el, item)) updated++;
      }
      nextNodes[i] = el;
      nextMap.set(k, el);
    }

    for (const [k, el] of existing.entries()) {
      if (!nextMap.has(k)) el.remove();
    }

    for (let i = 0; i < n; i++) {
      const desired = nextNodes[i];
      const current = container.children[i];
      if (current !== desired) {
        container.insertBefore(desired, current || null);
      }
    }

    container._srvShadow = { keys: nextKeys, nodes: nextNodes, map: nextMap };
    return { created, updated, total: n };
  }

  const api = {
    fnv1aStr,
    fnv1aInt,
    createPrefsCache,
    createCellWidthCache,
    createSessionListMatcher,
    hashSessionList,
    createFrameCoalescer,
    lineHasNonSpace,
    scanActiveContentBottomRow,
    createTransformGuard,
    shouldRenderPanel,
    patchKeyedRows
  };

  if (typeof module !== 'undefined' && module.exports) module.exports = api;
  if (root) root.SrvPerf = api;
})(typeof globalThis !== 'undefined' ? globalThis : this);
