'use strict';

const $ = id => document.getElementById(id);
const base = new URL('./', location.href);
const store = name => 'srv:' + base.pathname + ':' + name;
const prefsCache = window.SrvPerf ? window.SrvPerf.createPrefsCache(localStorage, store) : null;
const prefs = (name, fallback) => {
  if (prefsCache) return prefsCache.get(name, fallback);
  try { return JSON.parse(localStorage.getItem(store(name))) ?? fallback; }
  catch { return fallback; }
};
const save = (name, value) => {
  if (prefsCache) { prefsCache.set(name, value); return; }
  localStorage.setItem(store(name), JSON.stringify(value));
};
if (prefsCache && typeof window !== 'undefined') {
  window.addEventListener('storage', e => prefsCache.invalidateKey(e.key || ''));
}

const dialog = $('dialog');
const content = $('content');

const TERM_POOL_MAX_DESKTOP = 4;
const TERM_POOL_MAX_MOBILE = 2;
const TERM_SCROLLBACK_DESKTOP = 2500;
const TERM_SCROLLBACK_MOBILE = 1200;
function termPoolLimit() { return isMobileViewport() ? TERM_POOL_MAX_MOBILE : TERM_POOL_MAX_DESKTOP; }
function termScrollbackLimit() { return isMobileViewport() ? TERM_SCROLLBACK_MOBILE : TERM_SCROLLBACK_DESKTOP; }
const termPool = new Map();

let sessions = [];
let catalog = null;
let active = '';
let socket = null;
let term = null;
let toastTimer = null;
let wakeLock = null;
let refreshSeq = 0;
let awaitingSession = true;
let appMode = 'terminal'; // 'terminal' | 'grid' | 'files' | 'access'
let board = false;
let boardSignature = '';
let sidebarSignature = '';
let view = 'terminal';
let linkReady = false;
let historyLines = [];
const sessionAlertState = new Map();
let sessionAlertsInitialized = false;
let webLastSoundAt = 0;
let liveEnded = false;
let sheetKind = '';
let rowSignature = '';
let authReloading = false;
let drawerOpen = false;
let mobileInChat = false;
let navTransition = null; // null | 'push' | 'pop' | 'swipe'
let navCleanup = null;
let hubSignature = '';
let hubGroupMode = prefs('hubGrouped', true);
const hubGroupToggles = new Map();
const mobilePendingCloseIds = new Set();
let mobilePendingCloseTimer = null;
let mobilePendingCloseBatch = [];
let lastAssetCheckAt = 0;
const CLIENT_ASSET_VER = document.querySelector('meta[name="srv-assets"]')?.content || '';
let backArmed = false;
let inPopState = false;
let pendingSessionId = '';
let pendingSessionUntil = 0;
let gridPreviewTimer = null;

// Real-time /api/events WebSocket state
let eventsSocket = null;
let eventsConnected = false;
let eventsRetry = null;
let eventsWatchdog = null;
let eventsLastRxAt = 0;
let eventsBackoff = 500;

const target = (op, id = active) => 'sessions/' + id + '/' + op;
const current = () => sessions.find(s => s.id === active);
const ended = () => !!(liveEnded || current()?.exited);
const isOwner = () => !!(catalog && (catalog.isAdmin || catalog.canInvite));

const ICONS = {
  plus: ['M12 5v14', 'M5 12h14'],
  close: ['M18 6 6 18', 'M6 6l12 12'],
  edit: ['M12 20h9', 'M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4Z'],
  folder: ['M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z'],
  file: ['M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z', 'M14 2v6h6'],
  code: ['M16 18l6-6-6-6', 'M8 6l-6 6 6 6'],
  config: ['M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6z', 'M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9c.26.6.85 1 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z'],
  doc: ['M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z', 'M14 2v6h6', 'M8 13h8', 'M8 17h5'],
  image: ['M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z', 'M8.5 10a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3z', 'M21 15l-5-5L5 21'],
  filePlus: ['M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z', 'M14 2v6h6', 'M12 18v-6', 'M9 15h6'],
  folderPlus: ['M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z', 'M12 11v6', 'M9 14h6'],
  upload: ['M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4', 'M17 8l-5-5-5 5', 'M12 3v12'],
  up: ['M12 19V5', 'M5 12l7-7 7 7'],
  refresh: ['M21 12a9 9 0 1 1-2.64-6.36', 'M21 3v6h-6'],
  download: ['M12 3v12', 'M7 10l5 5 5-5', 'M5 21h14'],
  trash: ['M3 6h18', 'M8 6V4h8v2', 'M19 6l-1 14H6L5 6'],
  eye: ['M1 12s4-7 11-7 11 7 11 7-4 7-11 7-11-7-11-7z', 'M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6z'],
  terminal: ['M4 17l6-6-6-6', 'M12 19h8'],
  grid: ['M3 3h7v7H3z', 'M14 3h7v7h-7z', 'M3 14h7v7H3z', 'M14 14h7v7h-7z'],
  shield: ['M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z'],
  search: ['M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14z', 'M20 20l-3.5-3.5'],
  bolt: ['M13 2L3 14h9l-1 8 10-12h-9l1-8z'],
  sun: ['M12 16a4 4 0 1 0 0-8 4 4 0 0 0 0 8z', 'M12 2v2', 'M12 20v2', 'M4.93 4.93l1.41 1.41', 'M17.66 17.66l1.41 1.41', 'M2 12h2', 'M20 12h2', 'M6.34 17.66l-1.41 1.41', 'M19.07 4.93l-1.41 1.41'],
  bell: ['M18 8a6 6 0 0 0-12 0c0 7-3 9-3 9h18s-3-2-3-9', 'M13.73 21a2 2 0 0 1-3.46 0'],
  copy: ['M9 9h11v11H9z', 'M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1'],
  server: ['M3 4h18v6H3z', 'M3 14h18v6H3z', 'M7 7h.01', 'M7 17h.01'],
  palette: ['M12 2L2 7l10 5 10-5-10-5z', 'M2 17l10 5 10-5', 'M2 12l10 5 10-5'],
  contrast: ['M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20z', 'M12 2v20'],
  textSize: ['M4 7V5h16v2', 'M12 5v14', 'M9 19h6'],
  chevron: ['M9 18l6-6-6-6'],
  check: ['M20 6L9 17l-5-5'],
  agentPi: ['M5 7h14', 'M9 7v11', 'M15 7v8a3 3 0 0 0 3 3'],
  agentGeneric: ['M12 3l8 4.5v9L12 21l-8-4.5v-9z', 'M9 12h6']
};

// Official filled brand marks (viewBox="0 0 24 24", fill="currentColor").
const AGENT_BRAND_PATHS = {
  claude: 'm4.7144 15.9555 4.7174-2.6471.079-.2307-.079-.1275h-.2307l-.7893-.0486-2.6956-.0729-2.3375-.0971-2.2646-.1214-.5707-.1215-.5343-.7042.0546-.3522.4797-.3218.686.0608 1.5179.1032 2.2767.1578 1.6514.0972 2.4468.255h.3886l.0546-.1579-.1336-.0971-.1032-.0972L6.973 9.8356l-2.55-1.6879-1.3356-.9714-.7225-.4918-.3643-.4614-.1578-1.0078.6557-.7225.8803.0607.2246.0607.8925.686 1.9064 1.4754 2.4893 1.8336.3643.3035.1457-.1032.0182-.0728-.164-.2733-1.3539-2.4467-1.445-2.4893-.6435-1.032-.17-.6194c-.0607-.255-.1032-.4674-.1032-.7285L6.287.1335 6.6997 0l.9957.1336.419.3642.6192 1.4147 1.0018 2.2282 1.5543 3.0296.4553.8985.2429.8318.091.255h.1579v-.1457l.1275-1.706.2368-2.0947.2307-2.6957.0789-.7589.3764-.9107.7468-.4918.5828.2793.4797.686-.0668.4433-.2853 1.8517-.5586 2.9021-.3643 1.9429h.2125l.2429-.2429.9835-1.3053 1.6514-2.0643.7286-.8196.85-.9046.5464-.4311h1.0321l.759 1.1293-.34 1.1657-1.0625 1.3478-.8804 1.1414-1.2628 1.7-.7893 1.36.0729.1093.1882-.0183 2.8535-.607 1.5421-.2794 1.8396-.3157.8318.3886.091.3946-.3278.8075-1.967.4857-2.3072.4614-3.4364.8136-.0425.0304.0486.0607 1.5482.1457.6618.0364h1.621l3.0175.2247.7892.522.4736.6376-.079.4857-1.2142.6193-1.6393-.3886-3.825-.9107-1.3113-.3279h-.1822v.1093l1.0929 1.0686 2.0035 1.8092 2.5075 2.3314.1275.5768-.3218.4554-.34-.0486-2.2039-1.6575-.85-.7468-1.9246-1.621h-.1275v.17l.4432.6496 2.3436 3.5214.1214 1.0807-.17.3521-.6071.2125-.6679-.1214-1.3721-1.9246L14.38 17.959l-1.1414-1.9428-.1397.079-.674 7.2552-.3156.3703-.7286.2793-.6071-.4614-.3218-.7468.3218-1.4753.3886-1.9246.3157-1.53.2853-1.9004.17-.6314-.0121-.0425-.1397.0182-1.4328 1.9672-2.1796 2.9446-1.7243 1.8456-.4128.164-.7164-.3704.0667-.6618.4008-.5889Z',
  codex: 'M22.2819 9.8211a5.9847 5.9847 0 0 0-.5157-4.9108 6.0462 6.0462 0 0 0-6.5098-2.9A6.0651 6.0651 0 0 0 4.9807 4.1818a5.9847 5.9847 0 0 0-3.9977 2.9 6.0462 6.0462 0 0 0 .7427 7.0966 5.98 5.98 0 0 0 .511 4.9107 6.051 6.051 0 0 0 6.5146 2.9001A5.9847 5.9847 0 0 0 13.2599 24a6.0557 6.0557 0 0 0 5.7718-4.2058 5.9894 5.9894 0 0 0 3.9977-2.9001 6.0557 6.0557 0 0 0-.7475-7.0729zm-9.022 12.6081a4.4755 4.4755 0 0 1-2.8764-1.0408l.1419-.0804 4.7783-2.7582a.7948.7948 0 0 0 .3927-.6813v-6.7369l2.02 1.1686a.071.071 0 0 1 .038.052v5.5826a4.504 4.504 0 0 1-4.4945 4.4944zm-9.6607-4.1254a4.4708 4.4708 0 0 1-.5346-3.0137l.142.0852 4.783 2.7582a.7712.7712 0 0 0 .7806 0l5.8428-3.3685v2.3324a.0804.0804 0 0 1-.0332.0615L9.74 19.9502a4.4992 4.4992 0 0 1-6.1408-1.6464zM2.3408 7.8956a4.485 4.485 0 0 1 2.3655-1.9728V11.6a.7664.7664 0 0 0 .3879.6765l5.8144 3.3543-2.0201 1.1685a.0757.0757 0 0 1-.071 0l-4.8303-2.7865A4.504 4.504 0 0 1 2.3408 7.872zm16.5963 3.8558L13.1038 8.364 15.1192 7.2a.0757.0757 0 0 1 .071 0l4.8303 2.7913a4.4944 4.4944 0 0 1-.6765 8.1042v-5.6772a.79.79 0 0 0-.407-.667zm2.0107-3.0231l-.142-.0852-4.7735-2.7818a.7759.7759 0 0 0-.7854 0L9.409 9.2297V6.8974a.0662.0662 0 0 1 .0284-.0615l4.8303-2.7866a4.4992 4.4992 0 0 1 6.6802 4.66zM8.3065 12.863l-2.02-1.1638a.0804.0804 0 0 1-.038-.0567V6.0742a4.4992 4.4992 0 0 1 7.3757-3.4537l-.142.0805L8.704 5.459a.7948.7948 0 0 0-.3927.6813zm1.0976-2.3654l2.602-1.4998 2.6069 1.4998v2.9994l-2.5974 1.4997-2.6067-1.4997Z',
  agy: 'M12.006 3.02q1.736-.02 2.682 1.303q.945 1.323 1.648 2.985q.612 1.46 1.212 3.288q.6 1.829 1.256 3.683q.65 1.779 1.387 3.342q.736 1.564 1.703 2.643q.123.148.118.323t-.13.284q-.142.129-.31.135t-.31-.117q-1.745-1.627-2.933-3.434q-1.189-1.807-2.296-3.02q-.85-.95-1.823-1.51q-.972-.56-2.204-.54q-1.233-.02-2.205.54t-1.822 1.51q-1.108 1.213-2.296 3.02T2.75 20.889q-.14.123-.31.117t-.311-.135q-.123-.11-.129-.284t.117-.323q.967-1.06 1.704-2.633t1.387-3.352q.655-1.854 1.255-3.683t1.212-3.288q.704-1.662 1.649-2.985t2.682-1.304Z',
  gemini: 'M11.04 19.32Q12 21.51 12 24q0-2.49.93-4.68.96-2.19 2.58-3.81t3.81-2.55Q21.51 12 24 12q-2.49 0-4.68-.93a12.3 12.3 0 0 1-3.81-2.58 12.3 12.3 0 0 1-2.58-3.81Q12 2.49 12 0q0 2.49-.96 4.68-.93 2.19-2.55 3.81a12.3 12.3 0 0 1-3.81 2.58A12.3 12.3 0 0 1 0 12q2.49 0 4.68.93c2.19.96 3.81 2.58 3.81 3.81t2.55 3.58Z',
  opencode: 'M16 6H8v12h8V6zm4 16H4V2h16v20z'
};

function ico(name) {
  const ns = 'http://www.w3.org/2000/svg';
  const s = document.createElementNS(ns, 'svg');
  s.setAttribute('viewBox', '0 0 24 24');
  s.setAttribute('aria-hidden', 'true');
  for (const d of (ICONS[name] || [])) {
    const p = document.createElementNS(ns, 'path');
    p.setAttribute('d', d);
    s.append(p);
  }
  return s;
}

function agentBrandKey(id) {
  const k = String(id || '').trim().toLowerCase();
  if (k.includes('claude')) return 'claude';
  if (k.includes('codex') || k.includes('openai') || k.includes('gpt')) return 'codex';
  if (k.includes('agy') || k.includes('antigravity')) return 'agy';
  if (k.includes('gemini')) return 'gemini';
  if (k.includes('opencode')) return 'opencode';
  if (k.includes('jcode')) return 'jcode';
  if (k === 'pi' || k.startsWith('pi-') || k.endsWith('-pi')) return 'pi';
  if (!k || k.includes('shell') || k.includes('bash') || k.includes('zsh') || k === 'sh') return 'shell';
  return 'generic';
}

function agentIcon(id) {
  const key = agentBrandKey(id);
  if (AGENT_BRAND_PATHS[key]) {
    const ns = 'http://www.w3.org/2000/svg';
    const s = document.createElementNS(ns, 'svg');
    s.setAttribute('viewBox', '0 0 24 24');
    s.setAttribute('aria-hidden', 'true');
    s.setAttribute('class', 'agent-mark-fill');
    const p = document.createElementNS(ns, 'path');
    p.setAttribute('d', AGENT_BRAND_PATHS[key]);
    p.setAttribute('fill-rule', 'evenodd');
    s.append(p);
    return s;
  }
  if (key === 'pi') return ico('agentPi');
  if (key === 'shell') return ico('terminal');
  return ico('agentGeneric');
}

const TERM_THEMES = {
  'apple-glass': {
    meta: '#000000',
    term: {
      background: '#000000',
      foreground: '#F5F5F7',
      cursor: '#0A84FF',
      cursorAccent: '#000000',
      selectionBackground: 'rgba(10, 132, 255, 0.34)',
      black: '#1C1C1E',
      red: '#FF453A',
      green: '#30D158',
      yellow: '#FFD60A',
      blue: '#0A84FF',
      magenta: '#BF5AF2',
      cyan: '#64D2FF',
      white: '#E5E5EA',
      brightBlack: '#636366',
      brightRed: '#FF6961',
      brightGreen: '#4CD964',
      brightYellow: '#FFE620',
      brightBlue: '#409CFF',
      brightMagenta: '#DA8FFF',
      brightCyan: '#70D7FF',
      brightWhite: '#FFFFFF'
    }
  },
  'apple-light': {
    meta: '#F2F2F7',
    term: {
      background: '#FFFFFF',
      foreground: '#1C1C1E',
      cursor: '#007AFF',
      cursorAccent: '#FFFFFF',
      selectionBackground: 'rgba(0, 122, 255, 0.22)',
      black: '#1C1C1E',
      red: '#D70015',
      green: '#248A3D',
      yellow: '#B25000',
      blue: '#0062CE',
      magenta: '#8944AB',
      cyan: '#0071A4',
      white: '#8E8E93',
      brightBlack: '#636366',
      brightRed: '#FF3B30',
      brightGreen: '#34C759',
      brightYellow: '#FF9500',
      brightBlue: '#007AFF',
      brightMagenta: '#AF52DE',
      brightCyan: '#32ADE6',
      brightWhite: '#000000'
    }
  },
  'warm-obsidian': {
    meta: '#0C0B0A',
    term: {
      background: '#121110',
      foreground: '#D8D1C7',
      cursor: '#C49E72',
      cursorAccent: '#11100E',
      selectionBackground: 'rgba(196, 158, 114, 0.28)',
      black: '#181614',
      red: '#C9665C',
      green: '#7DAE7A',
      yellow: '#D4A968',
      blue: '#7D96A3',
      magenta: '#B38396',
      cyan: '#7EA89E',
      white: '#D8D1C7',
      brightBlack: '#5E574E',
      brightRed: '#DC8076',
      brightGreen: '#96C493',
      brightYellow: '#E3BD82',
      brightBlue: '#96AFBC',
      brightMagenta: '#C99BAD',
      brightCyan: '#98C2B8',
      brightWhite: '#F2ECE4'
    }
  }
};

const systemDarkQuery = matchMedia('(prefers-color-scheme: dark)');
let webThemePref = prefs('theme', 'auto');
if (webThemePref !== 'auto' && !TERM_THEMES[webThemePref]) webThemePref = 'auto';

function resolveWebTheme(pref = webThemePref) {
  if (pref === 'auto') return systemDarkQuery.matches ? 'apple-glass' : 'apple-light';
  return TERM_THEMES[pref] ? pref : 'apple-glass';
}

let webTheme = resolveWebTheme(webThemePref);

function currentTermTheme() {
  return (TERM_THEMES[webTheme] || TERM_THEMES['apple-glass']).term;
}

function applyWebTheme(pref, remember = true) {
  webThemePref = (pref === 'auto' || TERM_THEMES[pref]) ? pref : 'auto';
  webTheme = resolveWebTheme(webThemePref);
  if (remember) save('theme', webThemePref);
  document.documentElement.dataset.theme = webTheme;
  const meta = document.querySelector('meta[name="theme-color"]');
  if (meta) meta.setAttribute('content', TERM_THEMES[webTheme].meta);
  for (const entry of termPool.values()) {
    if (entry.term) entry.term.options.theme = currentTermTheme();
  }
}
applyWebTheme(webThemePref, false);
systemDarkQuery.addEventListener?.('change', () => {
  if (webThemePref === 'auto') applyWebTheme('auto', false);
});

function wsURL(path) {
  const resolved = (path.startsWith('api/') && !path.startsWith('api/panel/'))
    ? apiPrefix() + path.slice(4)
    : path;
  const url = new URL(resolved, base);
  url.protocol = location.protocol === 'https:' ? 'wss:' : 'ws:';
  return url.toString();
}

function notice(message) {
  $('notice').textContent = message;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { $('notice').textContent = ''; }, 3400);
}

// ── Apple × Aperture Liquid Sound Engine (GLaDOS Situational Core + WebAudio) & Trophy Banner ──
const WEB_SOUND_PACKS = [
  { id: 'tahoe-trophy', label: 'Tahoe Trophy',  sub: 'Apple Liquid Glass × PS5 bloom', cat: 'Apple Studio' },
  { id: 'glass',        label: 'Glass',         sub: 'macOS crystal shimmer',          cat: 'Apple Studio' },
  { id: 'marimba',      label: 'Marimba',       sub: 'Warm wooden mallet',             cat: 'Apple Studio' },
  { id: 'tri-tone',     label: 'Tri-Tone',      sub: 'Crisp three-note chime',         cat: 'Apple Studio' },
  { id: 'airy-tap',     label: 'Airy Tap',      sub: 'Soft focus tap',                 cat: 'Apple Studio' },
  { id: 'portal',       label: 'Portal',        sub: 'Aperture lab ping',              cat: 'Aperture & Lab' },
  { id: 'half-life',    label: 'Half-Life HEV', sub: 'HEV suit telemetry',             cat: 'Aperture & Lab' },
  { id: 'cyberpunk',    label: 'Cyberpunk',     sub: 'Neon synth arpeggio',            cat: 'Aperture & Lab' },
  { id: 'pip-boy',      label: 'Pip-Boy',       sub: 'CRT click & tube chime',         cat: 'Aperture & Lab' }
];

const FEATURED_VOICE_PACKS = [
  { name: 'glados',   display_name: 'GLaDOS · Aperture Science Core', description: '166+ Portal 1/2/Co-op & Aperture SRV lines across 20 situations', language: 'en' },
  { name: 'hl2',      display_name: 'Half-Life 2 · HEV Suit',         description: 'Black Mesa HEV Mark IV telemetry & hazard alerts', language: 'en' },
  { name: 'hal_2001', display_name: 'HAL 9000 · Discovery Core',      description: 'Calm, clinical mainframe AI alerts', language: 'en' },
  { name: 'muthur',   display_name: 'MU/TH/UR 6000 · Nostromo',       description: 'Industrial mainframe terminal chimes & telemetry', language: 'en' }
];

const VOICE_CUE_CATEGORIES = {
  boot:          ['srv.boot', 'session.start'],
  boot_night:    ['srv.boot.night', 'srv.boot', 'session.start'],
  idle_return:   ['srv.idle.return', 'srv.boot', 'session.start'],
  spawn:         ['srv.session.spawn', 'task.acknowledge', 'session.start'],
  fleet:         ['srv.fleet.launch', 'srv.session.spawn', 'session.start'],
  done_quick:    ['srv.done.quick', 'task.complete', 'task.acknowledge'],
  completed:     ['task.complete', 'srv.done.quick', 'task.acknowledge'],
  done_marathon: ['srv.done.marathon', 'task.complete'],
  done_streak:   ['srv.done.streak', 'srv.done.marathon', 'task.complete'],
  question:      ['input.required', 'srv.approval', 'session.start'],
  approval:      ['srv.approval', 'input.required'],
  waiting_nudge: ['srv.waiting.nudge', 'input.required'],
  quota:         ['resource.limit', 'task.error'],
  error:         ['task.error', 'resource.limit'],
  error_streak:  ['srv.error.streak', 'task.error', 'user.spam'],
  exited:        ['srv.session.exited', 'task.error'],
  rage:          ['user.spam', 'srv.error.streak', 'task.error'],
  update_ready:  ['srv.update.ready', 'task.complete', 'session.start']
};

const VOICE_CUE_POOLS = {
  boot:          ['srv.boot'],
  boot_night:    ['srv.boot.night', 'srv.boot'],
  idle_return:   ['srv.idle.return'],
  spawn:         ['srv.session.spawn'],
  fleet:         ['srv.fleet.launch', 'srv.session.spawn'],
  done_quick:    ['srv.done.quick', 'task.complete'],
  completed:     ['task.complete', 'srv.done.quick', 'srv.done.marathon', 'srv.done.streak'],
  done_marathon: ['srv.done.marathon', 'task.complete', 'srv.done.streak'],
  done_streak:   ['srv.done.streak', 'srv.done.marathon', 'task.complete'],
  question:      ['input.required', 'srv.approval', 'srv.waiting.nudge'],
  approval:      ['srv.approval', 'input.required'],
  waiting_nudge: ['srv.waiting.nudge'],
  quota:         ['resource.limit'],
  error:         ['task.error', 'srv.error.streak'],
  error_streak:  ['srv.error.streak', 'task.error'],
  exited:        ['srv.session.exited'],
  node_offline:  ['srv.node.offline'],
  node_online:   ['srv.node.online'],
  rage:          ['user.spam'],
  update_ready:  ['srv.update.ready']
};

const VOICE_GLOBAL_RECENT_LIMIT = 40;
const voiceGlobalRecent = new Map();

let webAudioCtx = null;
let notifBannerTimer = null;
let notifBannerHover = false;
let notifBannerTouchY = null;
let voiceCatalogCache = null;
const voiceManifestCache = new Map();
const voiceShuffleBags = new Map();
let webCompletionStreak = 0;
let webLastCompletionAt = 0;
let activeVoiceAudio = null;

function ensureWebAudio() {
  const Ctx = window.AudioContext || window.webkitAudioContext;
  if (!Ctx) return null;
  if (!webAudioCtx) webAudioCtx = new Ctx();
  if (webAudioCtx.state === 'suspended') webAudioCtx.resume().catch(() => {});
  return webAudioCtx;
}

function voicePackIdFromPreset(id) {
  return typeof id === 'string' && id.startsWith('pack:') ? id.slice(5) : null;
}

function webSoundLabel(id) {
  const packId = voicePackIdFromPreset(id);
  if (packId) {
    const m = voiceManifestCache.get(packId);
    if (m?.display_name) return m.display_name;
    const list = voiceCatalogCache || FEATURED_VOICE_PACKS;
    const hit = list.find(p => p.name === packId);
    return hit?.display_name || packId;
  }
  return WEB_SOUND_PACKS.find(p => p.id === id)?.label || 'Tahoe Trophy';
}

function notifyStyleLabel(style) {
  if (style === 'classic-apple') return 'Classic Apple';
  if (style === 'compact-feed') return 'Kill-Feed';
  return 'Liquid Trophy';
}

function formatCompactDuration(secs) {
  const s = Math.max(0, Math.floor(Number(secs) || 0));
  if (s < 60) return s + 's';
  if (s < 3600) {
    const m = Math.floor(s / 60);
    const r = s % 60;
    return r ? `${m}m ${String(r).padStart(2, '0')}s` : `${m}m`;
  }
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  return `${h}h ${String(m).padStart(2, '0')}m`;
}

async function fetchVoiceCatalog(refresh = false) {
  if (!refresh && Array.isArray(voiceCatalogCache) && voiceCatalogCache.length) return voiceCatalogCache;
  try {
    const res = await api('sound-packs/catalog' + (refresh ? '?refresh=1' : ''));
    if (Array.isArray(res?.packs) && res.packs.length) {
      voiceCatalogCache = res.packs;
      return voiceCatalogCache;
    }
  } catch {}
  return voiceCatalogCache || FEATURED_VOICE_PACKS;
}

async function loadVoiceManifest(packId) {
  if (voiceManifestCache.has(packId)) return voiceManifestCache.get(packId);
  const m = await api('sound-packs/pack/' + encodeURIComponent(packId));
  if (m && m.categories) {
    voiceManifestCache.set(packId, m);
    if (Array.isArray(voiceCatalogCache)) {
      const hit = voiceCatalogCache.find(p => p.name === packId);
      if (hit) hit.installed = true;
    }
    return m;
  }
  return null;
}

function pickVoiceClipFromManifest(packId, manifest, cueOrKind) {
  if (!manifest?.categories) return null;
  const poolCats = VOICE_CUE_POOLS[cueOrKind] || VOICE_CUE_POOLS.completed;
  const order = VOICE_CUE_CATEGORIES[cueOrKind] || VOICE_CUE_CATEGORIES.completed;
  const seenFiles = new Set();
  let sounds = [];
  let bagScope = poolCats.join('+');

  for (const cat of poolCats) {
    const list = manifest.categories[cat]?.sounds;
    if (Array.isArray(list) && list.length) {
      for (const s of list) {
        if (s?.file && !seenFiles.has(s.file)) {
          seenFiles.add(s.file);
          sounds.push(s);
        }
      }
    }
  }
  if (!sounds.length) {
    for (const cat of order) {
      const list = manifest.categories[cat]?.sounds;
      if (Array.isArray(list) && list.length) {
        bagScope = cat;
        sounds = list;
        break;
      }
    }
  }
  if (!sounds.length) {
    bagScope = 'any';
    for (const obj of Object.values(manifest.categories)) {
      if (Array.isArray(obj?.sounds)) {
        for (const s of obj.sounds) {
          if (s?.file && !seenFiles.has(s.file)) {
            seenFiles.add(s.file);
            sounds.push(s);
          }
        }
      }
    }
  }
  if (!sounds.length) return null;

  // Pooled Fisher-Yates shuffle-bag + global 40-clip anti-repeat ring across cues.
  const bagKey = packId + ':' + bagScope;
  let bag = voiceShuffleBags.get(bagKey);
  if (!bag) {
    bag = { deck: [], lastFile: null };
    voiceShuffleBags.set(bagKey, bag);
  }
  let recent = voiceGlobalRecent.get(packId);
  if (!recent) {
    recent = [];
    voiceGlobalRecent.set(packId, recent);
  }
  const recentSet = new Set(recent);
  const validFiles = new Set(sounds.map(s => s.file));
  bag.deck = bag.deck.filter(f => validFiles.has(f));
  if (!bag.deck.length) {
    const fresh = sounds.map(s => s.file);
    for (let i = fresh.length - 1; i > 0; i--) {
      const j = Math.floor(Math.random() * (i + 1));
      [fresh[i], fresh[j]] = [fresh[j], fresh[i]];
    }
    if (fresh.length > 1 && fresh[fresh.length - 1] === bag.lastFile) {
      [fresh[0], fresh[fresh.length - 1]] = [fresh[fresh.length - 1], fresh[0]];
    }
    bag.deck = fresh;
  }
  let pickIdx = -1;
  for (let i = bag.deck.length - 1; i >= 0; i--) {
    if (!recentSet.has(bag.deck[i])) {
      pickIdx = i;
      break;
    }
  }
  const chosenFile = pickIdx >= 0 ? bag.deck.splice(pickIdx, 1)[0] : bag.deck.pop();
  bag.lastFile = chosenFile;
  recent.push(chosenFile);
  if (recent.length > VOICE_GLOBAL_RECENT_LIMIT) recent.shift();
  return sounds.find(s => s.file === chosenFile) || sounds[0];
}

async function playVoicePackClip(packId, cueOrKind = 'completed') {
  const fallbackKind = (cueOrKind === 'question' || cueOrKind === 'approval' || cueOrKind === 'waiting_nudge')
    ? 'question'
    : (cueOrKind === 'error' || cueOrKind === 'error_streak' || cueOrKind === 'quota' || cueOrKind === 'exited' || cueOrKind === 'rage')
      ? 'error'
      : 'completed';
  try {
    const manifest = await loadVoiceManifest(packId);
    const clip = pickVoiceClipFromManifest(packId, manifest, cueOrKind);
    if (!clip?.file) return null;
    const rel = String(clip.file).split('/').map(encodeURIComponent).join('/');
    const audioUrl = new URL(apiPrefix() + 'sound-packs/audio/' + encodeURIComponent(packId) + '/' + rel, base).toString();
    if (activeVoiceAudio) {
      try { activeVoiceAudio.pause(); } catch {}
    }
    const audio = new Audio(audioUrl);
    audio.volume = 0.88;
    activeVoiceAudio = audio;
    audio.play().catch(() => playWebSound(fallbackKind, 'tahoe-trophy'));
    return clip.label || null;
  } catch {
    playWebSound(fallbackKind, 'tahoe-trophy');
    return null;
  }
}

// Each voice: [startSec, durSec, freqStart, freqEnd, gain, waveType]
function webSoundNotes(preset, kind) {
  const q = kind === 'question' || kind === 'approval' || kind === 'waiting_nudge';
  const e = kind === 'error' || kind === 'error_streak' || kind === 'quota' || kind === 'exited' || kind === 'rage';
  switch (preset) {
    case 'tahoe-trophy':
      return q ? [[0, .20, 440, 440, .14, 'triangle'], [0, .16, 784, 880, .22, 'sine'], [.085, .30, 1318.5, 1318.5, .24, 'sine'], [.11, .34, 1760, 1760, .14, 'sine']]
        : e ? [[0, .24, 220, 220, .16, 'triangle'], [0, .20, 659.3, 659.3, .22, 'sine'], [.11, .32, 493.9, 493.9, .24, 'triangle']]
        : [[0, .44, 261.6, 261.6, .14, 'triangle'], [0, .24, 1046.5, 1046.5, .22, 'sine'], [.035, .30, 1568, 1568, .22, 'sine'], [.06, .50, 523.3, 523.3, .14, 'sine'], [.075, .52, 659.3, 659.3, .14, 'sine'], [.09, .54, 784, 784, .16, 'sine'], [.105, .56, 1174.7, 1174.7, .18, 'sine']];
    case 'marimba':
      return q ? [[0, .16, 523.3, 523.3, .28, 'sine'], [.10, .22, 784, 784, .32, 'sine']]
        : e ? [[0, .16, 659.3, 659.3, .28, 'sine'], [.09, .16, 523.3, 523.3, .28, 'sine'], [.18, .22, 440, 440, .28, 'sine']]
        : [[0, .14, 523.3, 523.3, .24, 'sine'], [.07, .14, 659.3, 659.3, .26, 'sine'], [.14, .16, 784, 784, .28, 'sine'], [.21, .24, 1046.5, 1046.5, .30, 'sine']];
    case 'tri-tone':
      return q ? [[0, .13, 1174.7, 1174.7, .22, 'sine'], [.095, .13, 1568, 1568, .24, 'sine'], [.19, .24, 1760, 1760, .26, 'sine']]
        : e ? [[0, .13, 784, 784, .24, 'sine'], [.10, .13, 698.5, 698.5, .24, 'sine'], [.20, .22, 587.3, 587.3, .26, 'sine']]
        : [[0, .13, 1046.5, 1046.5, .22, 'sine'], [.10, .13, 1318.5, 1318.5, .24, 'sine'], [.20, .26, 1568, 1568, .26, 'sine']];
    case 'airy-tap':
      return q ? [[0, .09, 620, 760, .20, 'sine'], [.075, .13, 932.3, 932.3, .20, 'sine']]
        : e ? [[0, .10, 440, 340, .22, 'sine'], [.09, .12, 340, 270, .20, 'sine']]
        : [[0, .11, 520, 680, .22, 'sine']];
    case 'cyberpunk':
      return q ? [[0, .24, 146.8, 146.8, .18, 'triangle'], [0, .14, 293.7, 440, .20, 'sawtooth'], [.09, .18, 587.3, 587.3, .18, 'sawtooth'], [.16, .24, 740, 740, .22, 'sine']]
        : e ? [[0, .24, 98, 98, .22, 'triangle'], [0, .15, 659.3, 493.9, .18, 'sawtooth'], [.13, .24, 440, 220, .20, 'sawtooth']]
        : [[0, .38, 110, 110, .20, 'triangle'], [0, .20, 440, 440, .16, 'sawtooth'], [.065, .22, 554.4, 554.4, .16, 'sawtooth'], [.13, .26, 659.3, 659.3, .18, 'sawtooth'], [.19, .34, 987.8, 987.8, .22, 'sine']];
    case 'half-life':
      return q ? [[0, .07, 1396.9, 1396.9, .24, 'sine'], [.095, .09, 1760, 1760, .26, 'sine']]
        : e ? [[0, .08, 987.8, 987.8, .24, 'sine'], [.095, .08, 659.3, 659.3, .24, 'sine'], [.19, .08, 987.8, 987.8, .24, 'sine'], [.285, .13, 659.3, 659.3, .26, 'sine']]
        : [[0, .06, 1174.7, 1174.7, .22, 'sine'], [.075, .06, 1568, 1568, .24, 'sine'], [.15, .13, 2093, 2093, .26, 'sine']];
    case 'portal':
      return q ? [[0, .15, 659.3, 659.3, .22, 'sine'], [.07, .22, 987.8, 1318.5, .24, 'sine']]
        : e ? [[0, .20, 880, 440, .24, 'sine'], [.16, .24, 659.3, 329.6, .24, 'sine']]
        : [[0, .18, 880, 880, .20, 'sine'], [.065, .22, 1108.7, 1108.7, .22, 'sine'], [.13, .28, 1318.5, 1318.5, .24, 'sine'], [.19, .30, 1760, 1760, .16, 'sine']];
    case 'ps-trophy':
      return q ? [[0, .28, 740, 740, .22, 'sine'], [.08, .34, 1108.7, 1108.7, .24, 'sine']]
        : e ? [[0, .22, 587.3, 587.3, .22, 'triangle'], [.07, .24, 493.9, 493.9, .22, 'triangle'], [.14, .30, 440, 440, .24, 'sine']]
        : [[0, .22, 987.8, 987.8, .20, 'sine'], [.025, .26, 1480, 1480, .20, 'sine'], [.04, .48, 493.9, 493.9, .14, 'sine'], [.05, .48, 622.3, 622.3, .13, 'sine'], [.06, .50, 740, 740, .14, 'sine'], [.075, .52, 932.3, 932.3, .13, 'sine'], [.09, .52, 987.8, 987.8, .16, 'sine']];
    case 'minecraft-xp':
      return q ? [[0, .16, 1046.5, 1072, .24, 'sine'], [.085, .21, 1396.9, 1430, .26, 'sine']]
        : e ? [[0, .14, 440, 320, .24, 'triangle'], [.10, .20, 320, 196, .26, 'triangle']]
        : [[0, .15, 987.8, 1008, .22, 'sine'], [.058, .16, 1174.7, 1198, .24, 'sine'], [.116, .18, 1480, 1510, .25, 'sine'], [.174, .26, 1975.5, 2015, .26, 'sine']];
    case 'zelda-rpg':
      return q ? [[0, .08, 880, 880, .16, 'square'], [.06, .08, 1174.7, 1174.7, .17, 'square'], [.12, .18, 1480, 1480, .22, 'sine']]
        : e ? [[0, .08, 659.3, 659.3, .16, 'square'], [.08, .08, 622.3, 622.3, .16, 'square'], [.16, .08, 587.3, 587.3, .16, 'square'], [.24, .22, 493.9, 493.9, .18, 'square']]
        : [[0, .08, 587.3, 587.3, .16, 'square'], [.075, .08, 740, 740, .16, 'square'], [.15, .08, 880, 880, .17, 'square'], [.225, .28, 1174.7, 1174.7, .18, 'square'], [.23, .30, 1480, 1480, .18, 'sine']];
    case 'pip-boy':
      return q ? [[0, .12, 587.3, 698.5, .26, 'triangle'], [.095, .18, 880, 880, .26, 'triangle']]
        : e ? [[0, .13, 466.2, 392, .26, 'triangle'], [.12, .22, 349.2, 246.9, .26, 'triangle']]
        : [[0, .12, 523.3, 523.3, .24, 'triangle'], [.09, .14, 784, 784, .26, 'triangle'], [.17, .22, 1046.5, 1046.5, .28, 'triangle']];
    case 'retro':
      return q ? [[0, .07, 587.3, 587.3, .16, 'square'], [.075, .07, 880, 880, .17, 'square'], [.15, .14, 1174.7, 1174.7, .18, 'square']]
        : e ? [[0, .09, 392, 392, .18, 'square'], [.09, .16, 261.6, 261.6, .18, 'square']]
        : [[0, .065, 523.3, 523.3, .15, 'square'], [.068, .065, 659.3, 659.3, .16, 'square'], [.136, .065, 784, 784, .17, 'square'], [.204, .16, 1046.5, 1046.5, .18, 'square']];
    default: // Apple Glass
      return q ? [[0, .22, 659.3, 659.3, .16, 'sine'], [0, .22, 1318.5, 1318.5, .24, 'sine'], [.09, .30, 1975.5, 1975.5, .24, 'sine']]
        : e ? [[0, .18, 880, 880, .22, 'sine'], [.09, .20, 698.5, 698.5, .22, 'sine'], [.18, .28, 587.3, 587.3, .24, 'sine']]
        : [[0, .28, 784, 784, .22, 'sine'], [.045, .32, 1174.7, 1174.7, .24, 'sine'], [.095, .38, 1568, 1568, .26, 'sine']];
  }
}

function playWebSound(kind = 'completed', presetOverride = null, streakStep = 0) {
  const preset = presetOverride || prefs('soundPreset', 'tahoe-trophy');
  const packId = voicePackIdFromPreset(preset);
  if (packId) {
    return playVoicePackClip(packId, kind);
  }
  const ctx = ensureWebAudio();
  if (!ctx) return Promise.resolve(null);
  const voices = webSoundNotes(preset, kind);
  const pitchMult = kind === 'completed' ? [1, 1.0595, 1.1225, 1.1892, 1.2599][Math.min(4, Math.max(0, streakStep))] : 1;
  const now = ctx.currentTime + 0.01;
  const master = ctx.createGain();
  const filter = ctx.createBiquadFilter();
  filter.type = 'lowpass';
  filter.frequency.value = preset === 'cyberpunk' ? 2400 : (preset === 'zelda-rpg' || preset === 'retro') ? 3200 : 6400;
  master.gain.value = 0.85;
  filter.connect(master);
  master.connect(ctx.destination);

  for (const [start, dur, f0, f1, vol, type] of voices) {
    const osc = ctx.createOscillator();
    const g = ctx.createGain();
    osc.type = type;
    osc.frequency.setValueAtTime(f0 * pitchMult, now + start);
    if (f1 !== f0) osc.frequency.exponentialRampToValueAtTime(Math.max(40, f1 * pitchMult), now + start + dur);
    g.gain.setValueAtTime(0.0001, now + start);
    g.gain.linearRampToValueAtTime(vol, now + start + 0.006);
    g.gain.exponentialRampToValueAtTime(0.0001, now + start + dur);
    osc.connect(g);
    g.connect(filter);
    osc.start(now + start);
    osc.stop(now + start + dur + 0.02);
  }
  return Promise.resolve(null);
}

function dismissNotifBanner() {
  const host = $('notif-banner');
  if (!host) return;
  clearTimeout(notifBannerTimer);
  host.classList.remove('open', 'trophy', 'major', 'compact-feed');
  setTimeout(() => {
    if (!host.classList.contains('open')) {
      host.hidden = true;
      host.textContent = '';
    }
  }, 240);
}

function showNotifBanner({ session = null, kind = 'completed', titleText = '', detailText = '', agent = '', voiceQuote = '', elapsedSecs = 0, streak = 0 }) {
  const host = $('notif-banner');
  if (!host) return;
  clearTimeout(notifBannerTimer);
  host.textContent = '';
  const style = prefs('notifyStyle', 'liquid-trophy');
  const isTrophy = style === 'liquid-trophy';
  const isCompact = style === 'compact-feed';
  const isMajor = isTrophy && kind === 'completed' && (elapsedSecs >= 120 || streak >= 2);
  host.classList.remove('trophy', 'major', 'compact-feed', 'open');
  if (isTrophy) host.classList.add('trophy');
  if (isMajor) host.classList.add('major');
  if (isCompact) host.classList.add('compact-feed');

  const agentKey = agentBrandKey(agent || session?.agent || '');
  const pipIcon = kind === 'question' ? 'bell' : kind === 'error' ? 'close' : 'check';
  const metaText = kind === 'question' ? 'Question' : kind === 'error' ? 'Stopped' : 'Done';
  const avatar = el('div', { className: 'notif-avatar', dataset: { agent: agentKey } },
    agentIcon(agent || session?.agent || ''),
    el('span', { className: 'notif-pip ' + kind, ariaHidden: 'true' }, ico(pipIcon))
  );
  const resolvedTitle = titleText || (session ? title(session) : 'SRV Notification');
  const resolvedDetail = detailText || (session?.preview ? String(session.preview).trim().split('\n').filter(Boolean).pop() : '') || (kind === 'question' ? 'Waiting for your input' : 'Finished working');

  const headRight = [
    ...(isTrophy && kind === 'question' ? [el('span', { className: 'notif-codec', ariaHidden: 'true' }, el('i'), el('i'), el('i'))] : []),
    ...(isTrophy && streak >= 2 && kind === 'completed' ? [el('span', { className: 'notif-streak' }, '×' + streak)] : []),
    ...(elapsedSecs >= 10 ? [el('span', { className: 'notif-elapsed' + (isMajor ? ' major' : '') }, formatCompactDuration(elapsedSecs))] : []),
    el('span', { className: 'notif-meta ' + kind }, metaText)
  ];
  const bodyChildren = [
    el('div', { className: 'notif-head' },
      el('span', { className: 'notif-title' }, resolvedTitle),
      el('span', { className: 'notif-head-meta' }, ...headRight)
    )
  ];
  if (!isCompact && voiceQuote) {
    bodyChildren.push(el('div', { className: 'notif-quote ' + kind }, '“' + voiceQuote + '”'));
  }
  if (!isCompact) {
    bodyChildren.push(el('div', { className: 'notif-detail' }, resolvedDetail));
  }
  const body = el('div', { className: 'notif-body' }, ...bodyChildren);
  const closeBtn = el('button', {
    type: 'button',
    className: 'notif-close',
    ariaLabel: 'Dismiss notification',
    onclick: e => { e.stopPropagation(); dismissNotifBanner(); }
  }, ico('close'));
  if (isTrophy) {
    host.append(el('span', { className: 'notif-sheen', ariaHidden: 'true' }));
  }
  host.append(avatar, body, closeBtn);
  host.onclick = () => {
    dismissNotifBanner();
    if (session?.id) {
      if (appMode !== 'terminal') setAppMode('terminal');
      mobileInChat = true;
      select(session.id);
      syncMobileShell();
    }
  };
  host.onpointerenter = () => { notifBannerHover = true; clearTimeout(notifBannerTimer); };
  host.onpointerleave = () => {
    notifBannerHover = false;
    notifBannerTimer = setTimeout(dismissNotifBanner, 2800);
  };
  host.ontouchstart = e => { notifBannerTouchY = e.touches?.[0]?.clientY ?? null; };
  host.ontouchend = e => {
    const endY = e.changedTouches?.[0]?.clientY ?? null;
    if (notifBannerTouchY != null && endY != null && notifBannerTouchY - endY > 24) {
      dismissNotifBanner();
    }
    notifBannerTouchY = null;
  };
  host.hidden = false;
  requestAnimationFrame(() => host.classList.add('open'));
  const ttl = kind === 'question' ? 5800 : 4400;
  notifBannerTimer = setTimeout(() => { if (!notifBannerHover) dismissNotifBanner(); }, ttl);
}

function webNotifySoundEnabled() {
  return prefs('notifySound', !isMobileViewport());
}

function markSessionUserInput(id) {
  if (!id) return;
  const tr = sessionAlertState.get(id);
  if (tr) tr.lastUserInputAt = Date.now();
}

function classifyWebVoiceCue(session, kind, elapsedSecs, streak) {
  const preview = String(session?.preview || '').toLowerCase();
  if (kind === 'question') {
    if (/(approv|permission|allow|confirm|proceed\?|sudo|password|подтверд|разреш)/.test(preview)) {
      return 'approval';
    }
    return 'question';
  }
  if (kind === 'error') {
    if (/(rate limit|quota|429|overloaded|too many requests)/.test(preview)) return 'quota';
    return 'error';
  }
  if (streak >= 3) return 'done_streak';
  if (elapsedSecs >= 120) return 'done_marathon';
  if (elapsedSecs > 0 && elapsedSecs < 20) return 'done_quick';
  return 'completed';
}

function triggerSessionAlert(session, kind, elapsedSecs = 0) {
  if (!session || session.worker) return;
  if (session.shell || String(session.agent || '').toLowerCase() === 'shell') return;
  const viewingSame = appMode === 'terminal' && session.id === active && (!isMobileViewport() || mobileInChat) && !document.hidden;
  if (viewingSame) return;

  const now = Date.now();
  let streak = 0;
  if (kind === 'completed') {
    webCompletionStreak = (now - webLastCompletionAt <= 180000) ? Math.min(9, webCompletionStreak + 1) : 1;
    webLastCompletionAt = now;
    streak = webCompletionStreak;
  }
  const streakStep = Math.max(0, streak - 1);
  const canPlayAudio = webNotifySoundEnabled() && (now - webLastSoundAt >= 6000);
  if (canPlayAudio) {
    webLastSoundAt = now;
  }
  if (prefs('vibrate', false) && (now - webLastSoundAt < 100 || !webNotifySoundEnabled())) {
    navigator.vibrate?.(kind === 'question' ? [18, 35, 24] : kind === 'error' ? [45, 35, 45] : 38);
  }
  const voiceCue = classifyWebVoiceCue(session, kind, elapsedSecs, streak);
  const playPromise = canPlayAudio ? playWebSound(voiceCue, null, streakStep) : Promise.resolve(null);
  if (prefs('notifyBanner', true)) {
    Promise.resolve(playPromise).then(quote => {
      showNotifBanner({ session, kind, voiceQuote: quote || '', elapsedSecs, streak });
    });
  }
}

function trackWebSessionAlerts(rows) {
  const now = Date.now();
  const seen = new Set();
  for (const s of rows) {
    seen.add(s.id);
    const isForeign = !!s.worker;
    const isShell = !!(s.shell || String(s.agent || '').toLowerCase() === 'shell');
    const isWaiting = !s.exited && !isShell && !!s.waiting;
    const updatedMs = Number(s.updated) || 0;
    let tr = sessionAlertState.get(s.id);
    if (!tr) {
      sessionAlertState.set(s.id, {
        lastUpdated: updatedMs,
        waiting: isWaiting,
        activeStartedAt: 0,
        lastActivityAt: 0,
        busyChanges: 0,
        wasBusy: false,
        notifiedIdle: true,
        lastAlertAt: 0,
        lastUserInputAt: 0,
      });
      continue;
    }

    const wasWaiting = tr.waiting;
    tr.waiting = isWaiting;
    const updatedAdvanced = updatedMs > tr.lastUpdated;
    if (updatedAdvanced) tr.lastUpdated = updatedMs;

    if (!sessionAlertsInitialized || isForeign || isShell || s.exited) {
      tr.wasBusy = false;
      tr.notifiedIdle = true;
      tr.activeStartedAt = 0;
      tr.busyChanges = 0;
      continue;
    }

    if (isWaiting) {
      const elapsed = tr.activeStartedAt ? Math.round((now - tr.activeStartedAt) / 1000) : 0;
      tr.wasBusy = false;
      tr.notifiedIdle = true;
      tr.activeStartedAt = 0;
      tr.busyChanges = 0;
      if (!wasWaiting && (now - tr.lastAlertAt >= 25000) && (now - tr.lastUserInputAt >= 20000)) {
        tr.lastAlertAt = now;
        triggerSessionAlert(s, 'question', elapsed);
      }
      continue;
    }

    if (updatedAdvanced) {
      const fromUserEcho = (now - tr.lastUserInputAt) < 3500;
      if (!fromUserEcho) {
        if (!tr.activeStartedAt || (now - tr.lastActivityAt) > 15000) {
          tr.activeStartedAt = now;
          tr.busyChanges = 1;
        } else {
          tr.busyChanges += 1;
        }
        tr.lastActivityAt = now;
        // Require sustained multi-update agent activity (>= 3 updates over >= 6s) before arming Done alert.
        if (tr.busyChanges >= 3 && (now - tr.activeStartedAt) >= 6000) {
          tr.wasBusy = true;
          tr.notifiedIdle = false;
        }
      }
    }
  }
  for (const id of Array.from(sessionAlertState.keys())) {
    if (!seen.has(id)) sessionAlertState.delete(id);
  }
  sessionAlertsInitialized = true;
}

function pollWebSessionCompletions() {
  if (!sessionAlertsInitialized) return;
  const now = Date.now();
  for (const s of sessions) {
    if (s.exited || s.worker || s.shell || String(s.agent || '').toLowerCase() === 'shell') continue;
    const tr = sessionAlertState.get(s.id);
    if (!tr || tr.waiting || !tr.wasBusy || tr.notifiedIdle) continue;
    // Wait 12s of genuine quiet before declaring an agent turn done (avoids mid-turn LLM thinking pauses).
    if ((now - tr.lastActivityAt) < 12000) continue;
    const elapsed = tr.activeStartedAt ? Math.round((tr.lastActivityAt - tr.activeStartedAt) / 1000) : 0;
    tr.wasBusy = false;
    tr.notifiedIdle = true;
    tr.activeStartedAt = 0;
    tr.busyChanges = 0;
    if ((now - tr.lastAlertAt) < 25000) continue;
    tr.lastAlertAt = now;
    triggerSessionAlert(s, 'completed', elapsed);
  }
}
setInterval(pollWebSessionCompletions, 3000);

function button(text, action) {
  const el = document.createElement('button');
  el.type = 'button';
  el.textContent = text;
  el.onclick = async () => {
    try { await action(); }
    catch (e) { notice(e.message || 'Action failed'); }
  };
  return el;
}

function parseApiError(status, rawText, fallback) {
  const txt = (rawText || '').trim();
  if (status === 403 && txt.startsWith('{')) {
    try {
      const parsed = JSON.parse(txt);
      if (parsed && parsed.code === 'superroot_approval_required') {
        if (typeof openSuperrootWaitingModal === 'function') {
          openSuperrootWaitingModal(parsed);
        }
        return Object.assign(
          Error(parsed.message || 'Protected by Super Root — approval request sent'),
          { status, superrootApproval: parsed }
        );
      }
    } catch {}
  }
  return Object.assign(Error(txt || fallback), { status });
}

async function apiReq(method, route, body, headers = {}, signal) {
  const options = { method, headers: { ...headers }, signal };
  if (body !== undefined) {
    options.headers['Content-Type'] = 'application/json';
    options.body = JSON.stringify(body);
  }
  const response = await fetch(new URL(apiPrefix() + route, base), options);
  if (response.status === 401) {
    if (!authReloading) { authReloading = true; location.reload(); }
    throw Error('Sign in again');
  }
  if (!response.ok) {
    throw parseApiError(response.status, await response.text(), 'Request unavailable');
  }
  if (response.status !== 204) {
    const txt = await response.text();
    return txt ? JSON.parse(txt) : null;
  }
}

async function api(route, body, png = false, headers = {}, signal) {
  const options = body === undefined
    ? {}
    : {
        method: 'POST',
        headers: { 'Content-Type': png ? (body?.type || 'image/png') : 'application/json', ...headers },
        signal,
        body: png ? body : JSON.stringify(body)
      };
  const response = await fetch(new URL(apiPrefix() + route, base), options);
  if (response.status === 401) {
    if (!authReloading) { authReloading = true; location.reload(); }
    throw Error('Sign in again');
  }
  if (!response.ok) {
    throw parseApiError(response.status, await response.text(), 'Session unavailable');
  }
  if (response.status !== 204) return response.json();
}

function folderBase(p) {
  if (!p) return '~';
  return p.split('/').filter(Boolean).pop() || p;
}

function agentDisplayName(id) {
  return catalog?.agents?.find(a => a.id === id)?.name || id;
}

function defaultTitle(s) {
  return folderBase(s.dir) + ' · ' + agentDisplayName(s.agent);
}

function title(s) {
  return (s.name && s.name.trim()) ? s.name.trim() : defaultTitle(s);
}

function status(s) {
  return s.exited ? 'Exited' : s.waiting ? 'Waiting' : (Date.now() - s.updated < 4000) ? 'Running' : 'Ready';
}

function uptime(s) {
  const minutes = Math.max(0, Math.floor(((s.exited ? s.updated : Date.now()) - s.started) / 60000));
  const hours = Math.floor(minutes / 60);
  const days = Math.floor(hours / 24);
  return days ? days + 'd ' + (hours % 24) + 'h' : hours ? hours + 'h ' + (minutes % 60) + 'm' : minutes ? minutes + 'm' : '<1m';
}

function dotClass(label) {
  return 'dot ' + (label === 'Waiting' ? 'waiting' : label === 'Running' ? 'busy' : label === 'Ready' ? 'ready' : '');
}

function renameSessionModal(s) {
  if (!s || s.read_only) return;
  const form = document.createElement('form');
  form.className = 'modal-form';

  const input = document.createElement('input');
  input.type = 'text';
  input.maxLength = 80;
  input.placeholder = defaultTitle(s);
  input.value = s.name || '';
  input.autocomplete = 'off';
  input.setAttribute('aria-label', 'Chat name');

  const hint = document.createElement('span');
  hint.className = 'form-hint';
  hint.textContent = 'Synced across mobile, web, and desktop. Leave empty to reset.';

  const sec = document.createElement('div');
  sec.className = 'form-section';
  const lbl = document.createElement('label');
  lbl.className = 'form-label';
  lbl.textContent = 'Chat name';
  sec.append(lbl, input, hint);

  const cancelBtn = button('Cancel', () => popSheet());
  cancelBtn.className = 'secondary';
  const saveBtn = document.createElement('button');
  saveBtn.type = 'submit';
  saveBtn.className = 'primary';
  saveBtn.textContent = 'Save';

  const actions = document.createElement('div');
  actions.className = 'modal-actions';
  actions.append(cancelBtn, saveBtn);
  form.append(sec, actions);

  form.onsubmit = async e => {
    e.preventDefault();
    saveBtn.disabled = true;
    try {
      const updated = await api(target('name', s.id), { name: input.value.trim() });
      const idx = sessions.findIndex(x => x.id === s.id);
      if (idx >= 0 && updated) sessions[idx] = { ...sessions[idx], ...updated };
      dialog.close();
      renderSidebar();
      if (appMode === 'grid') renderBoard();
      if (appMode === 'access' && isOwner()) renderAccess(true);
      renderStatus();
      notice(updated?.name ? 'Renamed: ' + updated.name : 'Name reset');
    } catch (err) {
      saveBtn.disabled = false;
      notice(err.message || 'Rename failed');
    }
  };

  pane('Rename Chat', [form], 'rename', 'modal');
  requestAnimationFrame(() => { input.focus(); input.select(); });
}

let lastHeaderAgentKey = '';
function renderStatus() {
  const s = current();
  const label = s ? status(s) : '';
  $('signal').className = dotClass(label);
  const hdrAgent = $('header-agent-badge');
  if (hdrAgent) {
    if (s && appMode === 'terminal') {
      const aKey = agentBrandKey(s.agent);
      if (aKey !== lastHeaderAgentKey || hdrAgent.hidden) {
        lastHeaderAgentKey = aKey;
        hdrAgent.dataset.agent = aKey;
        hdrAgent.replaceChildren(agentIcon(s.agent));
        hdrAgent.hidden = false;
      }
    } else {
      hdrAgent.hidden = true;
      lastHeaderAgentKey = '';
    }
  }
  $('session-name').textContent = s
    ? title(s)
    : (appMode === 'access' ? 'Access' : appMode === 'files' ? 'Files' : appMode === 'grid' ? 'Grid' : 'Chats');

  const wb = $('header-worker-badge');
  if (wb) {
    if (s && s.worker && appMode !== 'access') {
      wb.textContent = s.worker;
      wb.hidden = false;
    } else {
      wb.hidden = true;
    }
  }

  const hvs = $('header-view-switch');
  if (hvs) hvs.hidden = appMode !== 'terminal' || !active;

  const badge = $('drawer-badge');
  if (badge) {
    badge.hidden = !sessions.some(x => x.id !== active && x.waiting);
  }

  const agentLbl = s ? agentDisplayName(s.agent) : '';
  $('sessions').title = s ? `${title(s)} · ${agentLbl} · ${label}` : 'Chats';
  $('sessions').setAttribute('aria-description', label);
  if (dialog.open && sheetKind === 'sessions') fillSessionSheet();
}

function updateSyncIndicator() {
  const el = $('sb-sync');
  if (el) {
    el.classList.toggle('live', eventsConnected);
    el.lastElementChild.textContent = eventsConnected ? 'Live' : (navigator.onLine ? 'Syncing' : 'Offline');
  }
  renderChatsHub();
}

function applySessions(rawRows) {
  const prevById = new Map(sessions.map(s => [s.id, s]));
  const rows = (Array.isArray(rawRows) ? rawRows : [])
    .filter(session => !session.exited)
    .map(s => {
      const prev = prevById.get(s.id);
      if (!prev) return s;
      const keepPreview = !s.preview && prev.preview;
      const keepWaiting = !Array.isArray(s.preview) && !s.waiting && prev.waiting && s.updated === prev.updated;
      if (!keepPreview && !keepWaiting) return s;
      return {
        ...s,
        ...(keepPreview ? { preview: prev.preview } : {}),
        ...(keepWaiting ? { waiting: true } : {}),
      };
    });

  if (pendingSessionId) {
    if (rows.some(s => s.id === pendingSessionId)) {
      pendingSessionId = '';
    } else if (Date.now() < pendingSessionUntil) {
      const pending = prevById.get(pendingSessionId);
      if (pending) rows.push(pending);
    } else {
      pendingSessionId = '';
    }
  }

  const previous = current();
  trackWebSessionAlerts(rows);
  sessions = rows;

  const liveIds = new Set(rows.map(s => s.id));
  for (const id of Array.from(termPool.keys())) {
    if (!liveIds.has(id) && id !== active) disposePoolEntry(id);
  }

  if (!awaitingSession && (!active || !liveIds.has(active))) {
    if (active && !liveIds.has(active)) disposePoolEntry(active);
    const nextId = rows.find(s => s.id === prefs('last', ''))?.id || rows[0]?.id || '';
    if (!nextId) mobileInChat = false;
    select(nextId);
  }

  const cur = current();
  if (previous?.id === active && cur && previous.revision !== cur.revision) select(active, true);
  if (previous?.shell !== cur?.shell) composeState();
  syncMobileShell();

  renderSidebar();
  renderChatsHub();
  if (typeof renderWorkspaceTabbar === 'function') renderWorkspaceTabbar();
  if (appMode === 'grid') renderBoard();
  if (appMode === 'access' && (isOwner() || panelMode)) renderAccess();
  renderStatus();
  drainQueue();
}

async function refresh() {
  const seq = ++refreshSeq;
  const rows = await api(board ? 'sessions?preview=1' : 'sessions');
  if (seq !== refreshSeq) return;
  applySessions(rows);
}

// =====================================================================
// Real-time /api/events WebSocket
// =====================================================================
function disconnectEvents() {
  clearTimeout(eventsRetry);
  eventsRetry = null;
  clearInterval(eventsWatchdog);
  eventsWatchdog = null;
  eventsConnected = false;
  if (eventsSocket) {
    eventsSocket.onopen = eventsSocket.onmessage = eventsSocket.onclose = eventsSocket.onerror = null;
    eventsSocket.close();
    eventsSocket = null;
  }
  updateSyncIndicator();
}

async function checkAssetVersion() {
  if (authReloading || !navigator.onLine) return;
  const now = Date.now();
  if (now - lastAssetCheckAt < 30000) return;
  lastAssetCheckAt = now;
  try {
    const res = await fetch('manifest.json', { cache: 'no-store' });
    const srvVer = res.headers.get('x-srv-assets') || '';
    if (!srvVer || srvVer === CLIENT_ASSET_VER) return;
    const guardKey = 'srv_asset_reloaded_' + srvVer;
    if (sessionStorage.getItem(guardKey)) return;
    const onHubIdle = isMobileViewport() && !mobileInChat && appMode === 'terminal' && !dialog.open;
    const typing = document.activeElement && /^(INPUT|TEXTAREA)$/.test(document.activeElement.tagName);
    if (onHubIdle && !typing) {
      sessionStorage.setItem(guardKey, '1');
      location.reload();
    }
  } catch {}
}

function connectEvents() {
  if (!navigator.onLine) { disconnectEvents(); return; }
  if (eventsSocket && (eventsSocket.readyState === WebSocket.OPEN || eventsSocket.readyState === WebSocket.CONNECTING)) return;
  clearTimeout(eventsRetry);
  let ws;
  try { ws = new WebSocket(wsURL('api/events?preview=0')); }
  catch { scheduleEventsRetry(); return; }
  eventsSocket = ws;
  eventsLastRxAt = Date.now();
  clearInterval(eventsWatchdog);
  eventsWatchdog = setInterval(() => {
    if (ws !== eventsSocket) { clearInterval(eventsWatchdog); return; }
    if (!document.hidden && navigator.onLine && Date.now() - eventsLastRxAt > 20000) {
      refresh().catch(() => {});
    }
  }, 20000);
  ws.onopen = () => {
    if (ws !== eventsSocket) return;
    eventsConnected = true;
    eventsLastRxAt = Date.now();
    eventsBackoff = 500;
    updateSyncIndicator();
    checkAssetVersion();
  };
  ws.onmessage = e => {
    if (ws !== eventsSocket) return;
    eventsLastRxAt = Date.now();
    let msg;
    try { msg = JSON.parse(e.data); } catch { return; }
    if (msg.type === 'sessions' && Array.isArray(msg.sessions)) applySessions(msg.sessions);
    else if (msg.type === 'child_event' && msg.session_id && msg.kind) {
      if (typeof onChildFeedbackEvent === 'function') onChildFeedbackEvent(msg);
    }
    else if (msg.type === 'grants' && Array.isArray(msg.grants) && isOwner()) onGrantsUpdate(msg.grants);
    else if (msg.type === 'access_requests' && isOwner() && typeof onAccessRequestsUpdate === 'function') {
      onAccessRequestsUpdate(msg.requests, msg.protected_paths);
    } else if (msg.type === 'my_access_requests' && typeof onMyAccessRequestsUpdate === 'function') {
      onMyAccessRequestsUpdate(msg.requests);
    }
  };
  ws.onclose = () => {
    if (ws !== eventsSocket) return;
    clearInterval(eventsWatchdog);
    eventsWatchdog = null;
    eventsSocket = null;
    eventsConnected = false;
    updateSyncIndicator();
    scheduleEventsRetry();
  };
  ws.onerror = () => ws.close();
}

if (typeof document !== 'undefined') {
  document.addEventListener('visibilitychange', () => {
    if (!document.hidden && navigator.onLine) {
      refresh().catch(() => {});
      if (!eventsSocket || eventsSocket.readyState !== WebSocket.OPEN) connectEvents();
      checkAssetVersion();
    }
  });
}

function scheduleEventsRetry() {
  clearTimeout(eventsRetry);
  if (!navigator.onLine) return;
  const jitter = Math.round(eventsBackoff * (0.85 + Math.random() * 0.3));
  eventsRetry = setTimeout(connectEvents, jitter);
  eventsBackoff = Math.min(10000, eventsBackoff * 2);
}

// =====================================================================
// Mobile iOS 26 Shell (Bottom Tab Bar, Chats Hub, NavigationStack & Edge Swipe)
// =====================================================================
const desktopWidthMQ = matchMedia('(min-width: 900px)');
let cachedDesktopWidth = desktopWidthMQ.matches;
desktopWidthMQ.addEventListener?.('change', e => { cachedDesktopWidth = e.matches; });

function isMobileViewport() {
  return !cachedDesktopWidth;
}

function hubRowCopy(s, stLabel) {
  const rawDir = (s.dir && String(s.dir).trim()) ? String(s.dir).trim() : '';
  const dirName = rawDir ? folderBase(rawDir) : '';
  const agentName = agentDisplayName(s.agent) || 'Chat';
  let primary = (s.name && s.name.trim()) ? s.name.trim() : agentName;
  if (dirName) {
    const prefix = dirName + ' · ';
    if (primary.startsWith(prefix) && primary.length > prefix.length) {
      primary = primary.slice(prefix.length).trim();
    }
  }
  const heading = (s.worker ? '[' + s.worker + '] ' : '') + primary;
  const cleanDir = (dirName && dirName !== '/' && dirName.toLowerCase() !== primary.toLowerCase()) ? dirName : '';
  const showAgent = agentName && agentName.toLowerCase() !== primary.toLowerCase();
  const subParts = [];
  if (showAgent) subParts.push(agentName);
  if (cleanDir) subParts.push(cleanDir);
  subParts.push(stLabel);
  if (s.shared) subParts.push('Team');
  return { heading, agentName: showAgent ? agentName : '', dir: cleanDir, state: stLabel, shared: !!s.shared, subtitle: subParts.join(' · ') };
}

function hubSessionPrefix(s) {
  const name = ((s.name && s.name.trim()) || '').trim();
  const m = /^([A-Za-z][A-Za-z0-9]{0,14}[_\-/:.])/.exec(name);
  return m ? m[1] : '';
}

function renderMobileUndoBar() {
  let bar = document.getElementById('hub-undo-bar');
  if (!mobilePendingCloseBatch.length) {
    if (bar) bar.remove();
    return;
  }
  if (!bar) {
    bar = document.createElement('div');
    bar.id = 'hub-undo-bar';
    bar.className = 'hub-undo-bar';
    bar.setAttribute('role', 'status');
    document.body.append(bar);
  }
  const n = mobilePendingCloseBatch.length;
  const label = n === 1
    ? `Closed “${title(mobilePendingCloseBatch[0])}”`
    : `Closed ${n} chats`;
  const txt = document.createElement('span');
  txt.textContent = label;
  const undoBtn = button('Undo', () => undoMobileClose());
  undoBtn.className = 'hub-undo-btn';
  bar.replaceChildren(txt, undoBtn);
}

function undoMobileClose() {
  clearTimeout(mobilePendingCloseTimer);
  mobilePendingCloseTimer = null;
  mobilePendingCloseIds.clear();
  mobilePendingCloseBatch = [];
  renderMobileUndoBar();
  hubSignature = '';
  renderChatsHub();
}

function queueMobileClose(list) {
  const items = (Array.isArray(list) ? list : [list]).filter(s => s && !s.read_only);
  if (!items.length) return;
  if (items.length === 1 && status(items[0]) === 'Running') {
    confirmAction('close', items[0]);
    return;
  }
  for (const s of items) {
    mobilePendingCloseIds.add(s.id);
    if (!mobilePendingCloseBatch.some(x => x.id === s.id)) mobilePendingCloseBatch.push(s);
  }
  clearTimeout(mobilePendingCloseTimer);
  mobilePendingCloseTimer = setTimeout(async () => {
    const batch = mobilePendingCloseBatch.slice();
    mobilePendingCloseBatch = [];
    mobilePendingCloseTimer = null;
    renderMobileUndoBar();
    for (const s of batch) {
      try {
        await api(target('close', s.id), {});
        disposePoolEntry(s.id);
      } catch {}
      mobilePendingCloseIds.delete(s.id);
    }
    hubSignature = '';
    refresh().catch(() => {});
  }, 5000);
  renderMobileUndoBar();
  hubSignature = '';
  renderChatsHub();
}

function clearNavLayerStyles() {
  const chatEl = $('chat-screen');
  const hubEl = $('chats-hub');
  const dimEl = $('hub-dim');
  const tabbar = $('mobile-tabbar');
  for (const el of [chatEl, hubEl, dimEl, tabbar]) {
    if (!el) continue;
    el.classList.remove('is-nav-top', 'is-nav-under', 'is-nav-animating', 'is-edge-swiping');
    el.style.transform = '';
    el.style.opacity = '';
  }
}

function cancelNavTransition() {
  if (navCleanup) {
    const fn = navCleanup;
    navCleanup = null;
    fn();
  }
  navTransition = null;
  clearNavLayerStyles();
}

let lastMobileShellSig = '';
function syncMobileShell() {
  const phone = isMobileViewport();
  const inChat = phone && appMode === 'terminal' && mobileInChat && !!active;
  const keepChatLayer = inChat || (phone && appMode === 'terminal' && !!navTransition && !!active);
  const showHub = phone && appMode === 'terminal' && !inChat;
  const keepHubLayer = showHub || (phone && appMode === 'terminal' && !!navTransition);
  const waitingCnt = sessions.reduce((acc, s) => acc + (s.waiting ? 1 : 0), 0);
  const ro = !!current()?.read_only;
  const shellSig = `${phone?1:0}|${inChat?1:0}|${keepChatLayer?1:0}|${showHub?1:0}|${keepHubLayer?1:0}|${appMode}|${view}|${active?1:0}|${ro?1:0}|${navTransition||''}|${waitingCnt}`;
  if (shellSig === lastMobileShellSig) return;
  lastMobileShellSig = shellSig;

  document.body.classList.toggle('is-mobile-hub', showHub && !navTransition);
  document.body.classList.toggle('is-mobile-top', phone && !keepChatLayer);
  document.body.classList.toggle('is-mobile-chat', keepChatLayer);
  document.body.classList.toggle('is-mobile-overlay', phone && (appMode === 'files' || appMode === 'access'));
  document.body.classList.toggle('is-nav-transitioning', phone && !!navTransition);

  const hubEl = $('chats-hub');
  if (hubEl) {
    hubEl.hidden = !keepHubLayer;
    const hubInteractive = showHub && !navTransition;
    hubEl.inert = !hubInteractive;
    if (hubInteractive) hubEl.removeAttribute('aria-hidden');
    else hubEl.setAttribute('aria-hidden', 'true');
  }

  const dimEl = $('hub-dim');
  if (dimEl) dimEl.hidden = !(phone && !!navTransition);

  const chatEl = $('chat-screen');
  if (chatEl) {
    // Keep #chat-screen interactive during pop so touch can catch the spring mid-flight.
    chatEl.inert = false;
  }

  const hideStage = appMode === 'access' || appMode === 'files' || (phone && appMode === 'terminal' && !keepChatLayer);
  $('stage').hidden = hideStage;
  $('files-view').hidden = appMode !== 'files';
  $('access-view').hidden = appMode !== 'access';
  $('session-grid').hidden = appMode !== 'grid';
  $('terminal-view').hidden = appMode !== 'terminal' || !active || view === 'reader' || hideStage;
  $('reader').hidden = appMode !== 'terminal' || !active || view !== 'reader' || hideStage;
  $('composer').hidden = appMode !== 'terminal' || !active || !!current()?.read_only || hideStage;
  $('empty').hidden = appMode !== 'terminal' || !!active || hideStage;

  const backBtn = $('mobile-back');
  if (backBtn) backBtn.hidden = !keepChatLayer;

  const tabbar = $('mobile-tabbar');
  if (tabbar) tabbar.hidden = !phone || (inChat && !navTransition);

  const syncNavTab = (id, isCurrent) => {
    const btn = $(id);
    if (!btn) return;
    if (isCurrent) btn.setAttribute('aria-current', 'page');
    else btn.removeAttribute('aria-current');
  };
  syncNavTab('tab-chats', appMode === 'terminal');
  syncNavTab('tab-files', appMode === 'files');
  syncNavTab('tab-grid', appMode === 'grid');
  syncNavTab('tab-access', appMode === 'access');

  const pillWrap = tabbar?.querySelector('.mobile-tab-pill');
  if (pillWrap && !tabbar.hidden && typeof Fluid !== 'undefined' && Fluid.syncSlidingPill) {
    const activeTab = pillWrap.querySelector('.m-tab[aria-current="page"]');
    pillWrap.classList.add('has-glide');
    requestAnimationFrame(() => Fluid.syncSlidingPill(pillWrap, activeTab, 'm-tab-glide'));
  }

  const chatBadge = $('tab-chats-badge');
  if (chatBadge) {
    const waitingCnt = sessions.filter(s => s.waiting).length;
    if (waitingCnt > 0) {
      chatBadge.textContent = String(waitingCnt);
      chatBadge.hidden = false;
    } else {
      chatBadge.hidden = true;
    }
  }
}

// Unified interruptible spring NavigationStack controller (push, pop, and 1:1 edge-swipe share one live state).
const mobileNav = (() => {
  const chatEl = $('chat-screen');
  const hubEl = $('chats-hub');
  const dimEl = $('hub-dim');
  const tabbar = $('mobile-tabbar');
  const owner = Symbol('mobile-nav');
  let activeSpring = null;
  let springTargetX = 0;
  let interruptedTargetX = 0;
  let dragMoved = false;
  let curX = 0;
  let baseX = 0;
  let mode = 'idle';
  let startX = 0, startY = 0, viewW = 390;
  let tracker = null;

  function paint(x) {
    curX = Math.max(0, Math.min(viewW, x));
    const progress = curX / Math.max(1, viewW);
    const hubPct = -28 * (1 - progress);
    const dimOpacity = 1 - progress;
    if (chatEl) chatEl.style.transform = `translate3d(${curX.toFixed(1)}px, 0, 0)`;
    if (hubEl) hubEl.style.transform = `translate3d(${hubPct.toFixed(3)}%, 0, 0)`;
    if (tabbar) tabbar.style.transform = `translate3d(${hubPct.toFixed(3)}%, 0, 0)`;
    if (dimEl) dimEl.style.opacity = dimOpacity.toFixed(3);
  }

  function prepLayers(edgeSwiping = false) {
    if (hubEl) {
      hubEl.classList.add('is-nav-under');
      hubEl.classList.remove('is-nav-animating');
    }
    if (tabbar) {
      tabbar.classList.add('is-nav-under');
      tabbar.classList.remove('is-nav-animating');
    }
    if (chatEl) {
      chatEl.classList.add('is-nav-top');
      chatEl.classList.toggle('is-edge-swiping', edgeSwiping);
      chatEl.classList.remove('is-nav-animating');
    }
    if (dimEl) dimEl.classList.remove('is-nav-animating');
  }

  function abort() {
    if (activeSpring) { activeSpring.cancel(); activeSpring = null; }
    mode = 'idle';
    dragMoved = false;
    window.Fluid?.gesture?.release(owner);
    curX = 0;
    baseX = 0;
    navCleanup = null;
    navTransition = null;
    clearNavLayerStyles();
  }

  function animateTo(targetX, { velocity = 0, finishInChat, response = 0.30, damping = 1.0 }) {
    if (activeSpring) { activeSpring.cancel(); activeSpring = null; }
    springTargetX = targetX;
    navCleanup = abort;
    activeSpring = window.Fluid.spring({
      from: curX,
      to: targetX,
      velocity,
      response,
      damping,
      onUpdate: paint,
      onDone() {
        activeSpring = null;
        navCleanup = null;
        navTransition = null;
        mobileInChat = finishInChat;
        if (!finishInChat) setPad(false);
        clearNavLayerStyles();
        syncMobileShell();
        if (finishInChat) {
          fitFont();
        } else {
          renderChatsHub();
        }
        if (typeof updateWideBar === 'function') updateWideBar();
        updateScrollFab();
      }
    });
  }

  function push(keepHubScroll) {
    if (!chatEl || !hubEl || !dimEl) return false;
    const midFlight = !!activeSpring;
    const startFrom = midFlight ? activeSpring.value() : Math.max(320, window.innerWidth || 390);
    const startVel = midFlight ? activeSpring.velocity() : 0;
    if (activeSpring) { activeSpring.cancel(); activeSpring = null; }
    viewW = Math.max(320, window.innerWidth || 390);
    navTransition = 'push';
    syncMobileShell();
    hubEl.scrollTop = keepHubScroll;
    prepLayers(false);
    paint(startFrom);
    animateTo(0, { velocity: startVel, finishInChat: true, response: 0.32, damping: 1.0 });
    return true;
  }

  function pop() {
    if (!chatEl || !hubEl || !dimEl) return false;
    const midFlight = !!activeSpring;
    const startFrom = midFlight ? activeSpring.value() : 0;
    const startVel = midFlight ? activeSpring.velocity() : 0;
    if (activeSpring) { activeSpring.cancel(); activeSpring = null; }
    viewW = Math.max(320, window.innerWidth || 390);
    navTransition = 'pop';
    syncMobileShell();
    prepLayers(false);
    paint(startFrom);
    animateTo(viewW, { velocity: Math.max(startVel, 180), finishInChat: false, response: 0.30, damping: 1.0 });
    return true;
  }

  document.addEventListener('touchstart', e => {
    if (!isMobileViewport() || dialog.open || drawerOpen || appMode !== 'terminal' || e.touches.length !== 1) return;
    if (!mobileInChat && !activeSpring) return;
    const t = e.touches[0];
    if (isWideExternalSession(termPool.get(active))) return;
    if (!activeSpring && t.clientX > 28) return;
    if (window.Fluid?.gesture?.active() && !window.Fluid.gesture.isOwnedBy(owner)) return;

    viewW = Math.max(320, window.innerWidth || 390);
    if (activeSpring) {
      // Allow tapping interactive header/back controls cleanly during push without hijacking as drag.
      if (springTargetX === 0 && e.target?.closest?.('button, a, input, textarea')) return;
      if (!window.Fluid.gesture.claim(owner)) return;
      interruptedTargetX = springTargetX;
      dragMoved = false;
      curX = activeSpring.value();
      activeSpring.cancel();
      activeSpring = null;
      navTransition = 'swipe';
      mobileInChat = true;
      syncMobileShell();
      prepLayers(true);
      baseX = curX;
      startX = t.clientX;
      startY = t.clientY;
      mode = 'dragging';
      navCleanup = abort;
      tracker = window.Fluid.velocityTracker();
      tracker.push(curX);
      return;
    }
    curX = 0;
    baseX = 0;
    dragMoved = false;
    startX = t.clientX;
    startY = t.clientY;
    mode = 'pending';
    tracker = window.Fluid.velocityTracker();
    tracker.push(0);
  }, { passive: true });

  document.addEventListener('touchmove', e => {
    if (mode === 'idle' || e.touches.length !== 1) return;
    const t = e.touches[0];
    const dx = t.clientX - startX;
    const dy = t.clientY - startY;
    if (mode === 'pending') {
      if (Math.hypot(dx, dy) < 8) return;
      if (dx <= 0 || Math.abs(dy) > Math.abs(dx) * 1.1 || !window.Fluid.gesture.claim(owner)) {
        mode = 'idle';
        return;
      }
      mode = 'dragging';
      dragMoved = true;
      navTransition = 'swipe';
      renderChatsHub();
      syncMobileShell();
      prepLayers(true);
      navCleanup = abort;
    } else if (Math.abs(dx) >= 6) {
      dragMoved = true;
    }
    if (e.cancelable) e.preventDefault();
    const next = Math.max(0, Math.min(viewW, baseX + dx));
    paint(next);
    tracker.push(next);
  }, { passive: false });

  function finish() {
    if (mode !== 'dragging') {
      mode = 'idle';
      window.Fluid?.gesture?.release(owner);
      return;
    }
    mode = 'idle';
    window.Fluid?.gesture?.release(owner);
    const vx = tracker ? tracker.velocity() : 0;
    let goBack;
    if (!dragMoved) {
      // Quick touch without horizontal drag continues toward the original spring target.
      goBack = interruptedTargetX > 0;
    } else {
      const projected = curX + window.Fluid.project(vx, 0.990);
      goBack = projected > viewW * 0.35 || curX > viewW * 0.48;
    }
    if (goBack) {
      animateTo(viewW, { velocity: Math.max(vx, 300), finishInChat: false, response: 0.28, damping: 1.0 });
    } else {
      animateTo(0, { velocity: vx, finishInChat: true, response: 0.28, damping: 0.95 });
    }
  }
  document.addEventListener('touchend', finish, { passive: true });
  document.addEventListener('touchcancel', finish, { passive: true });

  return { push, pop, isAnimating: () => !!activeSpring };
})();

function openMobileChat(id, opts = {}) {
  const fromHub = isMobileViewport() && appMode === 'terminal' && (!mobileInChat || mobileNav.isAnimating());
  const shouldAnimate = opts.animate !== false && fromHub && !window.Fluid?.reduced?.();

  if (!shouldAnimate) cancelNavTransition();

  if (appMode !== 'terminal') {
    appMode = 'terminal';
    board = false;
    clearInterval(gridPreviewTimer);
    gridPreviewTimer = null;
  }

  const hubEl = $('chats-hub');
  const keepHubScroll = hubEl ? hubEl.scrollTop : 0;

  mobileInChat = true;
  if (view === 'reader') view = 'terminal';
  select(id);
  armMobileBack();

  if (shouldAnimate && mobileNav.push(keepHubScroll)) {
    requestAnimationFrame(() => {
      fitFont();
      if (typeof updateWideBar === 'function') updateWideBar();
      updateScrollFab();
    });
    return;
  }

  syncMobileShell();
  requestAnimationFrame(() => {
    fitFont();
    if (typeof updateWideBar === 'function') updateWideBar();
    updateScrollFab();
  });
}

function exitMobileChat(opts = {}) {
  if (typeof closeCopyOverlay === 'function') closeCopyOverlay();
  if (!mobileInChat && !mobileNav.isAnimating()) return;
  const shouldAnimate = opts.animate !== false && isMobileViewport() && appMode === 'terminal' && !window.Fluid?.reduced?.();
  if (!shouldAnimate) cancelNavTransition();
  setPad(false);

  renderChatsHub();
  mobileInChat = false;
  if (view === 'reader') view = 'terminal';

  if (shouldAnimate && mobileNav.pop()) return;

  syncMobileShell();
  if (typeof updateWideBar === 'function') updateWideBar();
  updateScrollFab();
}

function renderChatsHub() {
  const hub = $('chats-hub');
  if (!hub) return;
  if (window.SrvPerf && !window.SrvPerf.shouldRenderPanel('hub', {
    isMobile: isMobileViewport(),
    appMode,
    mobileInChat
  })) return;

  const st = window.lastHostStats || null;
  const agents = (catalog?.agents || []).filter(a => a.installed !== false).slice(0, 6);
  const visibleSessions = sessions.filter(s => !mobilePendingCloseIds.has(s.id));
  let sig;
  if (window.SrvPerf) {
    let h = window.SrvPerf.hashSessionList(
      visibleSessions,
      status,
      uptime,
      [eventsConnected ? 1 : 0, hubGroupMode ? 1 : 0, agents.length, hubGroupToggles.size],
      [activeServer || '', active || '', st ? (st.cpuText + '|' + st.ramText + '|' + st.diskText) : '']
    );
    for (const [k, v] of hubGroupToggles.entries()) {
      h = window.SrvPerf.fnv1aStr(h, k);
      h = window.SrvPerf.fnv1aInt(h, v ? 1 : 0);
    }
    for (const s of visibleSessions) {
      if (s.parent_session) h = window.SrvPerf.fnv1aStr(h, s.parent_session);
      if (s.last_event_kind) h = window.SrvPerf.fnv1aStr(h, s.last_event_kind);
      if (s.last_event_ts) h = window.SrvPerf.fnv1aInt(h, s.last_event_ts & 0x7fffffff);
      if (s.unread_child_events) h = window.SrvPerf.fnv1aInt(h, s.unread_child_events);
    }
    sig = h;
  } else {
    sig = JSON.stringify([eventsConnected, activeServer || '', active, hubGroupMode, visibleSessions.length]);
  }
  if (sig === hubSignature) return;
  hubSignature = sig;

  const keepScroll = hub.scrollTop;
  const parts = [];

  // Native iOS 26 Large Title Header + calm inline status footnote (no bordered dashboard box)
  const head = document.createElement('div');
  head.className = 'hub-head';
  const titleWrap = document.createElement('div');
  titleWrap.className = 'hub-title-wrap';
  const h1 = document.createElement('h1');
  h1.textContent = 'Chats';
  const syncPill = document.createElement('span');
  syncPill.className = 'hub-sync-pill' + (eventsConnected ? ' is-live' : '');
  const sDot = document.createElement('i');
  sDot.className = 'sync-dot';
  const sTxt = document.createElement('span');
  const statusPieces = [];
  if (panelMode && activeServer) statusPieces.push(activeServer);
  statusPieces.push(eventsConnected ? 'Live' : 'Syncing');
  if (st) statusPieces.push(`CPU ${st.cpuText} · RAM ${st.ramText} · Disk ${st.diskText}`);
  sTxt.textContent = statusPieces.join(' · ');
  syncPill.append(sDot, sTxt);
  titleWrap.append(h1, syncPill);

  const actions = document.createElement('div');
  actions.className = 'hub-head-actions';
  if (typeof openCommandPalette === 'function') {
    const searchBtn = button('', () => openCommandPalette());
    searchBtn.className = 'hub-circle-btn';
    searchBtn.setAttribute('aria-label', 'Search & commands');
    searchBtn.append(ico('search'));
    actions.append(searchBtn);
  }
  const moreBtn = button('', () => settings({ context: 'hub' }));
  moreBtn.className = 'hub-circle-btn';
  moreBtn.setAttribute('aria-label', 'Settings');
  moreBtn.append(ico('config'));
  actions.append(moreBtn);
  head.append(titleWrap, actions);
  parts.push(head);

  // Helper to build a clean, non-crushable iOS chat row with honest live status & 5s Undo swipe-close
  const childEventPill = (s) => {
    const k = s.last_event_kind || '';
    if (k === 'question') return ['is-question', '❓ Question'];
    if (k === 'approval_needed') return ['is-approval', '⚠ Approval'];
    if (k === 'error') return ['is-error', '💥 Error'];
    if (k === 'stalled') return ['is-stalled', '⏳ Stalled'];
    if (k === 'turn_done' && status(s) !== 'Running') return ['is-done', '✅ Done'];
    return null;
  };

  const buildChatRow = (s, isChild = false) => {
    const stLabel = status(s);
    const wrapRow = document.createElement('div');
    wrapRow.className = 'swipe-row-wrap hub-swipe-wrap' + (isChild ? ' hub-child-wrap' : '');

    if (!s.read_only) {
      const tray = document.createElement('div');
      tray.className = 'swipe-tray';
      const swRen = button('Rename', () => renameSessionModal(s));
      swRen.className = 'swipe-act is-blue';
      const swCls = button('Close', () => queueMobileClose(s));
      swCls.className = 'swipe-act is-red';
      tray.append(swRen, swCls);
      wrapRow.append(tray);
    }

    const row = button('', () => openMobileChat(s.id));
    row.className = 'swipe-row-surface hub-chat-row' + (s.waiting ? ' is-waiting' : '') + (s.id === active ? ' is-current' : '');
    row.dataset.id = s.id;

    const badge = document.createElement('div');
    badge.className = 'hub-agent-badge';
    badge.dataset.agent = agentBrandKey(s.agent);
    badge.append(agentIcon(s.agent));
    const statusPip = document.createElement('i');
    const quietPip = stLabel === 'Ready' || stLabel === 'Exited';
    statusPip.className = 'hub-status-pip ' + dotClass(stLabel) + (quietPip ? ' is-quiet' : '');
    badge.append(statusPip);

    const copy = hubRowCopy(s, stLabel);
    const meta = document.createElement('div');
    meta.className = 'hub-chat-meta';
    const topLine = document.createElement('div');
    topLine.className = 'hub-chat-top';
    const nameEl = document.createElement('strong');
    nameEl.textContent = copy.heading;
    const timeEl = document.createElement('span');
    timeEl.className = 'hub-chat-time';
    timeEl.textContent = uptime(s);
    topLine.append(nameEl);
    if (s.unread_child_events > 0) {
      const unEl = document.createElement('span');
      unEl.className = 'hub-unread-pill';
      unEl.textContent = `+${s.unread_child_events}`;
      topLine.append(unEl);
    }
    const evPill = childEventPill(s);
    if (evPill) {
      const evEl = document.createElement('span');
      evEl.className = 'hub-ev-pill ' + evPill[0];
      evEl.textContent = evPill[1];
      if (s.last_event_summary) evEl.title = s.last_event_summary;
      topLine.append(evEl);
    }
    topLine.append(timeEl);

    const subLine = document.createElement('div');
    subLine.className = 'hub-chat-sub';
    if (copy.agentName) {
      const agSpan = document.createElement('span');
      agSpan.className = 'session-row-agent';
      agSpan.dataset.agent = agentBrandKey(s.agent);
      agSpan.textContent = copy.agentName;
      const sep0 = document.createElement('span');
      sep0.className = 'hub-sub-sep';
      sep0.textContent = '·';
      subLine.append(agSpan, sep0);
    }
    if (copy.dir) {
      const dirSpan = document.createElement('span');
      dirSpan.className = 'hub-sub-dir';
      dirSpan.textContent = copy.dir;
      const sep = document.createElement('span');
      sep.className = 'hub-sub-sep';
      sep.textContent = '·';
      subLine.append(dirSpan, sep);
    }
    const stateSpan = document.createElement('span');
    stateSpan.className = 'hub-sub-state'
      + (stLabel === 'Running' ? ' is-running' : stLabel === 'Waiting' ? ' is-waiting' : stLabel === 'Exited' ? ' is-exited' : '');
    stateSpan.textContent = copy.state;
    subLine.append(stateSpan);
    if (copy.shared) {
      const sep2 = document.createElement('span');
      sep2.className = 'hub-sub-sep';
      sep2.textContent = '·';
      const shSpan = document.createElement('span');
      shSpan.textContent = 'Team';
      subLine.append(sep2, shSpan);
    }
    meta.append(topLine, subLine);

    const chev = document.createElement('span');
    chev.className = 'hub-row-chev';
    chev.append(ico('chevron'));

    row.append(badge, meta, chev);
    wrapRow.append(row);
    if (!s.read_only && window.Fluid?.attachSwipeRow) {
      window.Fluid.attachSwipeRow(wrapRow, row, 148);
    }
    return wrapRow;
  };

  // Active Conversations — Block Grouped iOS Card with smart prefix folders (e.g. rr_* · 5)
  if (visibleSessions.length) {
    const prefixCounts = new Map();
    for (const s of visibleSessions) {
      const p = hubSessionPrefix(s);
      if (p) prefixCounts.set(p, (prefixCounts.get(p) || 0) + 1);
    }
    const hasGroups = [...prefixCounts.values()].some(c => c >= 2);
    const runningCnt = visibleSessions.filter(s => status(s) === 'Running').length;
    const waitingCnt = visibleSessions.filter(s => s.waiting).length;

    const secLabel = document.createElement('div');
    secLabel.className = 'hub-sec-label';
    const secName = document.createElement('span');
    secName.textContent = 'Active Chats';
    const secTools = document.createElement('div');
    secTools.className = 'hub-sec-tools';

    const statEl = document.createElement('span');
    statEl.className = 'hub-sec-stat' + (waitingCnt ? ' is-wait' : runningCnt ? ' is-live' : '');
    if (waitingCnt) statEl.textContent = `${visibleSessions.length} · ${waitingCnt} waiting`;
    else if (runningCnt) statEl.textContent = `${visibleSessions.length} · ${runningCnt} running`;
    else statEl.textContent = String(visibleSessions.length);
    secTools.append(statEl);

    if (hasGroups) {
      const grpBtn = button(hubGroupMode ? 'Grouped' : 'Flat', () => {
        hubGroupMode = !hubGroupMode;
        save('hubGrouped', hubGroupMode);
        hubSignature = '';
        renderChatsHub();
      });
      grpBtn.className = 'hub-sec-chip' + (hubGroupMode ? ' is-active' : '');
      secTools.append(grpBtn);
    }
    secLabel.append(secName, secTools);
    parts.push(secLabel);

    const listCard = document.createElement('div');
    listCard.className = 'hub-list-card';

    // Build live parent→children lineage map so child sessions nest directly under their parent
    const visibleIdSet = new Set(visibleSessions.map(x => x.id));
    const childrenByParent = new Map();
    const childIdSet = new Set();
    for (const s of visibleSessions) {
      const pid = (s.parent_session || '').trim();
      if (pid && pid !== s.id && visibleIdSet.has(pid)) {
        if (!childrenByParent.has(pid)) childrenByParent.set(pid, []);
        childrenByParent.get(pid).push(s);
        childIdSet.add(s.id);
      }
    }
    const appendTreeChildren = (parentId, seen = new Set()) => {
      const kids = childrenByParent.get(parentId) || [];
      for (const k of kids) {
        if (seen.has(k.id)) continue;
        seen.add(k.id);
        listCard.append(buildChatRow(k, true));
        appendTreeChildren(k.id, seen);
      }
    };
    const rootSessions = visibleSessions.filter(s => !childIdSet.has(s.id));

    if (hubGroupMode && hasGroups) {
      const emittedPrefixes = new Set();
      for (const s of rootSessions) {
        if (childrenByParent.has(s.id)) {
          listCard.append(buildChatRow(s, false));
          appendTreeChildren(s.id, new Set([s.id]));
          continue;
        }
        const pref = hubSessionPrefix(s);
        const grpSize = pref ? (prefixCounts.get(pref) || 0) : 0;
        if (grpSize < 2) {
          listCard.append(buildChatRow(s, false));
          continue;
        }
        if (emittedPrefixes.has(pref)) continue;
        emittedPrefixes.add(pref);

        const members = rootSessions.filter(x => !childrenByParent.has(x.id) && hubSessionPrefix(x) === pref);
        const grpWait = members.filter(x => x.waiting).length;
        const grpRun = members.filter(x => status(x) === 'Running').length;
        const grpReady = members.length - grpWait - grpRun;
        const defaultExpanded = members.length < 3;
        const expanded = hubGroupToggles.has(pref) ? hubGroupToggles.get(pref) : defaultExpanded;
        const closable = members.filter(x => !x.read_only);

        const wrapGrp = document.createElement('div');
        wrapGrp.className = 'swipe-row-wrap hub-swipe-wrap';
        if (closable.length) {
          const tray = document.createElement('div');
          tray.className = 'swipe-tray';
          tray.style.gridTemplateColumns = '1fr';
          tray.style.width = '92px';
          const swClsAll = button('Close All', () => queueMobileClose(closable));
          swClsAll.className = 'swipe-act is-red';
          tray.append(swClsAll);
          wrapGrp.append(tray);
        }

        const gRow = button('', () => {
          hubGroupToggles.set(pref, !expanded);
          hubSignature = '';
          renderChatsHub();
        });
        gRow.className = 'swipe-row-surface hub-group-row' + (expanded ? ' is-open' : '') + (grpWait ? ' is-waiting' : '');

        const gBadge = document.createElement('div');
        gBadge.className = 'hub-group-badge' + (grpWait ? ' is-waiting' : grpRun ? ' is-running' : '');
        gBadge.append(ico('folder'));

        const gMeta = document.createElement('div');
        gMeta.className = 'hub-chat-meta';
        const gTop = document.createElement('div');
        gTop.className = 'hub-chat-top';
        const gTitleWrap = document.createElement('div');
        gTitleWrap.className = 'hub-group-title-wrap';
        const gName = document.createElement('strong');
        gName.textContent = pref + '*';
        const gCount = document.createElement('span');
        gCount.className = 'hub-group-count';
        gCount.textContent = String(members.length);
        gTitleWrap.append(gName, gCount);
        const gTime = document.createElement('span');
        gTime.className = 'hub-chat-time';
        gTime.textContent = uptime(members[members.length - 1]);
        gTop.append(gTitleWrap, gTime);

        const gSub = document.createElement('div');
        gSub.className = 'hub-chat-sub';
        const subChunks = [];
        if (grpWait) subChunks.push([`${grpWait} waiting`, 'is-waiting']);
        if (grpRun) subChunks.push([`${grpRun} running`, 'is-running']);
        if (grpReady > 0 || !subChunks.length) subChunks.push([`${Math.max(0, grpReady)} ready`, '']);
        subChunks.forEach(([txt, cls], i) => {
          if (i > 0) {
            const sep = document.createElement('span');
            sep.className = 'hub-sub-sep';
            sep.textContent = '·';
            gSub.append(sep);
          }
          const sp = document.createElement('span');
          sp.className = 'hub-sub-state' + (cls ? ' ' + cls : '');
          sp.textContent = txt;
          gSub.append(sp);
        });
        gMeta.append(gTop, gSub);

        const gChev = document.createElement('span');
        gChev.className = 'hub-group-chev';
        gChev.append(ico('chevron'));

        gRow.append(gBadge, gMeta, gChev);
        wrapGrp.append(gRow);
        if (closable.length && window.Fluid?.attachSwipeRow) {
          window.Fluid.attachSwipeRow(wrapGrp, gRow, 92);
        }
        listCard.append(wrapGrp);

        if (expanded) {
          for (const m of members) listCard.append(buildChatRow(m, true));
        }
      }
    } else {
      for (const s of rootSessions) {
        listCard.append(buildChatRow(s, false));
        if (childrenByParent.has(s.id)) appendTreeChildren(s.id, new Set([s.id]));
      }
    }
    parts.push(listCard);
  } else {
    const hero = document.createElement('div');
    hero.className = 'hub-empty-hero';
    const mark = document.createElement('div');
    mark.className = 'empty-mark';
    const img = document.createElement('img');
    img.src = 'icon.svg';
    img.width = 52;
    img.height = 52;
    img.alt = '';
    mark.append(img);
    const h2 = document.createElement('h2');
    h2.textContent = 'Ready to Launch';
    const p = document.createElement('p');
    p.textContent = 'Start an AI agent below in one tap, or tap + to pick a folder.';
    hero.append(mark, h2, p);
    parts.push(hero);
  }

  // Quick Launch Agent Deck (1-tap launch + tappable folder pill, never showing a bare "/")
  if (agents.length) {
    const hostList = Object.keys(catalog?.hosts || { local: ['~'] });
    const host = hostList[0] || 'local';
    const savedDirs = prefs('recent:' + launchKey(host, 'personal'), []);
    const recentSessionDir = visibleSessions.find(s => s.dir && s.dir !== '/')?.dir || '';
    const rawDefault = savedDirs.find(d => d && d !== '/')
      || recentSessionDir
      || (catalog?.hosts?.[host] || []).find(d => d && d !== '/')
      || '~';
    const defaultDir = rawDefault || '~';

    const qlLabel = document.createElement('div');
    qlLabel.className = 'hub-sec-label';
    const qlName = document.createElement('span');
    qlName.textContent = 'Quick Launch';
    const qlDir = button('', () => newSession(false, defaultDir));
    qlDir.className = 'hub-dir-btn';
    qlDir.setAttribute('aria-label', 'Choose launch folder');
    const qlDirText = document.createElement('span');
    qlDirText.textContent = folderBase(defaultDir) === '/' ? '~' : folderBase(defaultDir);
    qlDir.append(ico('folder'), qlDirText);
    qlLabel.append(qlName, qlDir);
    parts.push(qlLabel);

    const grid = document.createElement('div');
    grid.className = 'hub-quick-grid';
    for (const a of agents) {
      const tile = button('', () => startSession(host, defaultDir, a.id));
      tile.className = 'hub-quick-tile';
      const icoWrap = document.createElement('span');
      icoWrap.className = 'hub-quick-ico';
      icoWrap.dataset.agent = agentBrandKey(a.id);
      icoWrap.append(agentIcon(a.id));
      const lbl = document.createElement('span');
      lbl.className = 'hub-quick-name';
      lbl.textContent = a.name || agentDisplayName(a.id);
      tile.append(icoWrap, lbl);
      grid.append(tile);
    }
    parts.push(grid);
  }

  hub.replaceChildren(...parts);
  hub.scrollTop = keepScroll;
}

function armMobileBack() {
  if (inPopState || backArmed || matchMedia('(min-width: 900px)').matches) return;
  try {
    history.pushState({ srvBack: true }, '');
    backArmed = true;
  } catch {}
}

const drawerCtl = window.Fluid?.attachDrawer
  ? window.Fluid.attachDrawer($('sidebar'), $('drawer-backdrop'), {
      onOpenChange(isOpen) {
        drawerOpen = isOpen;
        $('drawer-toggle')?.setAttribute('aria-expanded', String(drawerOpen));
        if (drawerOpen) renderSidebar();
      }
    })
  : null;

function setDrawer(open) {
  const next = !!open && isMobileViewport();
  drawerOpen = next;
  if (drawerOpen) renderSidebar();
  if (drawerCtl) {
    drawerCtl.setOpen(next);
  } else {
    document.body.classList.toggle('drawer-open', next);
    const bd = $('drawer-backdrop');
    if (bd) bd.hidden = !next;
  }
  $('drawer-toggle')?.setAttribute('aria-expanded', String(drawerOpen));
  if (drawerOpen) armMobileBack();
}

window.addEventListener('popstate', () => {
  backArmed = false;
  inPopState = true;
  try {
    if (dialog.open) {
      if (sheetStack.length > 0) popSheet();
      else dialog.close();
    }
    else if (typeof isCopyOverlayOpen === 'function' && isCopyOverlayOpen()) closeCopyOverlay();
    else if (drawerOpen) setDrawer(false);
    else if (mobileInChat) exitMobileChat({ animate: false });
    else if (appMode !== 'terminal') setMode('terminal');
  } finally {
    inPopState = false;
  }
  if (dialog.open || drawerOpen || mobileInChat || appMode !== 'terminal' || (typeof isCopyOverlayOpen === 'function' && isCopyOverlayOpen())) armMobileBack();
});

matchMedia('(min-width: 900px)').addEventListener?.('change', e => {
  cancelNavTransition();
  if (e.matches && drawerOpen) setDrawer(false);
  syncMobileShell();
  if (e.matches && active) requestAnimationFrame(() => fitFont());
});

// =====================================================================
// View Modes ('terminal' | 'grid' | 'files' | 'access')
// =====================================================================
function setMode(nextMode) {
  cancelNavTransition();
  if (typeof closeCopyOverlay === 'function') closeCopyOverlay();
  if (nextMode === 'access' && !isOwner() && !panelMode) nextMode = 'terminal';
  setDrawer(false);
  appMode = nextMode;
  board = nextMode === 'grid';
  boardSignature = '';
  clearInterval(gridPreviewTimer);
  gridPreviewTimer = null;

  $('nav-terminal')?.setAttribute('aria-pressed', String(nextMode === 'terminal'));
  $('nav-grid')?.setAttribute('aria-pressed', String(nextMode === 'grid'));
  $('nav-files')?.setAttribute('aria-pressed', String(nextMode === 'files'));
  $('nav-access')?.setAttribute('aria-pressed', String(nextMode === 'access'));
  $('files-toggle')?.setAttribute('aria-pressed', String(nextMode === 'files'));
  $('grid-toggle')?.setAttribute('aria-pressed', String(nextMode === 'grid'));
  $('access-toggle')?.setAttribute('aria-pressed', String(nextMode === 'access'));

  if (nextMode !== 'terminal') {
    mobileInChat = false;
    setPad(false);
    if (dialog.open) dialog.close();
    armMobileBack();
  }
  syncMobileShell();
  if (nextMode === 'grid') {
    renderBoard();
    refresh().catch(e => notice(e.message));
    gridPreviewTimer = setInterval(() => {
      if (!document.hidden && appMode === 'grid') refresh().catch(() => {});
    }, 3000);
  } else if (nextMode === 'files') {
    if (typeof renderFilesView === 'function') renderFilesView();
  } else if (nextMode === 'access') {
    openAccessView();
  } else {
    renderChatsHub();
    setView(view, false);
  }
  updateScrollFab();
  if (typeof updateWideBar === 'function') updateWideBar();
  if (typeof renderWorkspaceTabbar === 'function') renderWorkspaceTabbar();
  renderStatus();
}

function setBoard(on) {
  setMode(on ? 'grid' : 'terminal');
}

function onChildFeedbackEvent(msg) {
  const kind = msg.kind || '';
  const name = msg.name || (msg.session_id || '').slice(0, 8);
  const summary = msg.summary || kind;
  if (kind === 'question' || kind === 'approval_needed') {
    if (typeof playNotificationSound === 'function') playNotificationSound('question');
    else if (typeof playSound === 'function') playSound('question');
    if (typeof toast === 'function') toast(`❓ ${name}: ${summary}`, 4500);
  } else if (kind === 'error' || kind === 'stalled') {
    if (typeof playNotificationSound === 'function') playNotificationSound('error');
    else if (typeof playSound === 'function') playSound('error');
    if (typeof toast === 'function') toast(`💥 ${name}: ${summary}`, 5000);
  } else if (kind === 'turn_done') {
    if (typeof playNotificationSound === 'function') playNotificationSound('done');
    else if (typeof playSound === 'function') playSound('done');
  }
}

function renderBoard() {
  const sig = JSON.stringify(sessions.map(s => [s.id, s.name || '', s.worker || '', s.updated, s.preview, s.waiting, s.shared, s.parent_session || '', s.last_event_kind || '', s.unread_child_events || 0, uptime(s)]));
  if (sig === boardSignature) return;
  boardSignature = sig;
  const grid = $('session-grid');
  const keep = grid.scrollTop;
  const nameById = new Map(sessions.map(x => [x.id, title(x)]));

  const cards = sessions.map((s, idx) => {
    const isAct = s.id === active;
    const st = status(s);
    const isLiveBusy = !s.waiting && !s.exited && (st === 'Active' || st === 'Running' || st === 'Live');
    const card = button('', () => openMobileChat(s.id));
    card.className = 'session-card' + (s.waiting ? ' is-waiting' : '') + (isAct ? ' is-active' : '');
    card.dataset.id = s.id;
    card.style.setProperty('--mc-i', String(Math.min(idx, 10)));
    card.onkeydown = e => {
      const all = Array.from(grid.querySelectorAll('.session-card'));
      const i = all.indexOf(card);
      if (i < 0) return;
      if (e.key === 'ArrowRight' || e.key === 'ArrowDown') {
        e.preventDefault();
        all[(i + 1) % all.length]?.focus();
      } else if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') {
        e.preventDefault();
        all[(i - 1 + all.length) % all.length]?.focus();
      }
    };

    const head = document.createElement('div');
    head.className = 'session-card-head';
    if (typeof agentIcon === 'function' && typeof agentBrandKey === 'function') {
      const badge = document.createElement('span');
      badge.className = 'mc-agent-badge';
      badge.dataset.agent = agentBrandKey(s.agent);
      badge.append(agentIcon(s.agent));
      head.append(badge);
    }
    const dot = document.createElement('i');
    dot.className = dotClass(st);
    const name = document.createElement('strong');
    name.textContent = title(s);
    head.append(dot, name);
    if (isLiveBusy) {
      const eq = document.createElement('span');
      eq.className = 'mc-eq';
      eq.setAttribute('aria-hidden', 'true');
      eq.append(document.createElement('i'), document.createElement('i'), document.createElement('i'));
      head.append(eq);
    }
    if (isAct) {
      const curChip = document.createElement('span');
      curChip.className = 'mc-active-chip';
      curChip.textContent = 'Active';
      head.append(curChip);
    }
    if (s.worker) {
      const chip = document.createElement('span');
      chip.className = 'worker-chip';
      chip.textContent = s.worker;
      head.append(chip);
    }
    if (s.last_event_kind) {
      const evMap = {
        question: ['is-question', '❓'],
        approval_needed: ['is-approval', '⚠'],
        error: ['is-error', '💥'],
        stalled: ['is-stalled', '⏳'],
        turn_done: ['is-done', '✅'],
      };
      const pair = evMap[s.last_event_kind];
      if (pair) {
        const ep = document.createElement('span');
        ep.className = 'hub-ev-pill ' + pair[0];
        ep.textContent = pair[1];
        if (s.last_event_summary) ep.title = s.last_event_summary;
        head.append(ep);
      }
    }
    if (s.unread_child_events > 0) {
      const uc = document.createElement('span');
      uc.className = 'hub-unread-pill';
      uc.textContent = `+${s.unread_child_events}`;
      head.append(uc);
    }

    const meta = document.createElement('small');
    const parentTag = s.parent_session && nameById.has(s.parent_session)
      ? ` · ↳ ${nameById.get(s.parent_session)}`
      : '';
    meta.textContent = st + ' · ' + uptime(s) + (s.shared ? ' · Team' : ' · Personal') + parentTag;

    const preview = document.createElement('pre');
    preview.textContent = (s.preview || []).slice(-8).join('\n') || 'Waiting for output…';

    card.append(head, meta, preview);
    return card;
  });

  if (!cards.length) {
    const add = button('New Chat', () => newSession(false));
    add.className = 'primary';
    cards.push(add);
  }
  const head = document.createElement('div');
  head.className = 'grid-mobile-head';
  const gh1 = document.createElement('h1');
  gh1.textContent = 'Grid';
  const gMore = button('', () => settings({ context: 'hub' }));
  gMore.className = 'hub-circle-btn';
  gMore.setAttribute('aria-label', 'Settings');
  gMore.append(ico('config'));
  head.append(gh1, gMore);
  grid.replaceChildren(head, ...cards);
  grid.scrollTop = keep;
}

$('mobile-back').onclick = () => exitMobileChat();
$('tab-chats').onclick = () => { mobileInChat = false; setMode('terminal'); };
$('tab-files').onclick = () => setMode('files');
$('tab-grid').onclick = () => setMode('grid');
$('tab-access').onclick = () => setMode('access');
$('tab-new').onclick = () => newSession(false);
$('drawer-toggle').onclick = () => setDrawer(!drawerOpen);
$('drawer-backdrop').onclick = () => setDrawer(false);
$('sb-close').onclick = () => setDrawer(false);
$('files-toggle').onclick = () => setMode(appMode === 'files' ? 'terminal' : 'files');
$('grid-toggle').onclick = () => setMode(appMode === 'grid' ? 'terminal' : 'grid');
$('access-toggle').onclick = () => setMode(appMode === 'access' ? 'terminal' : 'access');
$('nav-terminal').onclick = () => setMode('terminal');
$('nav-grid').onclick = () => setMode('grid');
$('nav-files').onclick = () => setMode('files');
$('nav-access').onclick = () => setMode('access');
$('sb-new-session').onclick = () => { setDrawer(false); newSession(false); };
$('sb-palette').onclick = () => { setDrawer(false); openCommandPalette(); };
$('sb-settings').onclick = () => { setDrawer(false); settings(); };

// =====================================================================
// Sidebar Session Tree
// =====================================================================
function makeSidebarItem(s) {
  const st = status(s);
  const item = document.createElement('div');
  item.className = 'sb-item';
  item.dataset.id = s.id;
  if (s.id === active) item.setAttribute('data-current', 'true');

  const mainBtn = button('', () => {
    setDrawer(false);
    openMobileChat(s.id);
  });
  mainBtn.className = 'sb-item-main';
  mainBtn.setAttribute('aria-current', String(s.id === active));

  const badge = document.createElement('span');
  badge.className = 'sb-agent-badge';
  badge.dataset.agent = agentBrandKey(s.agent);
  badge.append(agentIcon(s.agent));
  const dot = document.createElement('i');
  dot.className = 'sb-status-pip ' + dotClass(st);
  badge.append(dot);

  const body = document.createElement('div');
  body.className = 'sb-item-body';
  const dirBase = folderBase(s.dir);
  const aName = agentDisplayName(s.agent);
  const custom = s.name ? s.name.trim() : '';

  const nameEl = document.createElement('span');
  nameEl.className = 'sb-item-title';
  nameEl.textContent = custom || dirBase;
  const subEl = document.createElement('span');
  subEl.className = 'sb-item-sub';
  subEl.textContent = (custom ? dirBase + ' · ' : '') + aName + (s.shared ? ' · team' : '');
  body.append(nameEl, subEl);
  mainBtn.append(badge, body);

  const meta = document.createElement('div');
  meta.className = 'sb-item-meta';
  if (s.waiting) {
    const w = document.createElement('span');
    w.className = 'sb-wait-pill';
    w.textContent = 'Wait';
    meta.append(w);
  }
  const up = document.createElement('span');
  up.textContent = uptime(s);
  meta.append(up);

  if (!s.read_only) {
    const actRow = document.createElement('div');
    actRow.className = 'sb-item-actions';

    const ren = button('', () => { setDrawer(false); renameSessionModal(s); });
    ren.className = 'sb-item-act';
    ren.setAttribute('aria-label', 'Rename ' + title(s));
    ren.title = 'Rename';
    ren.append(ico('edit'));

    const cls = button('', () => { setDrawer(false); confirmAction('close', s); });
    cls.className = 'sb-item-act danger';
    cls.setAttribute('aria-label', 'Close ' + title(s));
    cls.title = 'Close';
    cls.append(ico('close'));

    actRow.append(ren, cls);
    meta.append(actRow);
  }

  item.append(mainBtn, meta);
  return item;
}

function renderSidebar() {
  const container = $('sidebar-sessions');
  if (!container) return;
  if (window.SrvPerf && !window.SrvPerf.shouldRenderPanel('sidebar', {
    isMobile: isMobileViewport(),
    drawerOpen
  })) return;

  const owner = isOwner();
  let sig;
  if (window.SrvPerf) {
    let h = window.SrvPerf.hashSessionList(
      sessions,
      status,
      uptime,
      [owner ? 1 : 0, owner ? grants.length : 0],
      [active || '']
    );
    if (owner) {
      for (let i = 0; i < grants.length; i++) {
        h = window.SrvPerf.fnv1aStr(h, grants[i].id);
        h = window.SrvPerf.fnv1aStr(h, grants[i].label || '');
        h = window.SrvPerf.fnv1aStr(h, grants[i].status || '');
      }
    }
    sig = h;
  } else {
    sig = JSON.stringify([owner, active, sessions.length]);
  }
  if (sig === sidebarSignature) return;
  sidebarSignature = sig;

  const keepScroll = container.scrollTop;
  const sections = [];

  const mine = owner ? sessions.filter(s => !s.worker) : sessions;
  const mySection = document.createElement('div');
  mySection.className = 'sb-section';
  const myHead = document.createElement('div');
  myHead.className = 'sb-section-head';
  const myTitle = document.createElement('span');
  myTitle.textContent = owner ? 'Personal' : 'My Chats';
  const myCount = document.createElement('span');
  myCount.className = 'sb-section-count';
  myCount.textContent = String(mine.length);
  const myAdd = button('', () => { setDrawer(false); newSession(false); });
  myAdd.className = 'sb-mini-add';
  myAdd.setAttribute('aria-label', 'New personal chat');
  myAdd.title = 'New personal chat';
  myAdd.append(ico('plus'));
  myHead.append(myTitle, myCount, myAdd);
  mySection.append(myHead);

  if (mine.length) {
    for (const s of mine) mySection.append(makeSidebarItem(s));
  } else {
    const hint = document.createElement('div');
    hint.className = 'sb-empty-hint';
    hint.textContent = 'No active chats';
    mySection.append(hint);
  }
  sections.push(mySection);

  if (owner) {
    const byWorker = new Map();
    for (const g of grants) byWorker.set(g.id, []);
    for (const s of sessions) {
      if (!s.worker) continue;
      if (!byWorker.has(s.worker)) byWorker.set(s.worker, []);
      byWorker.get(s.worker).push(s);
    }

    if (byWorker.size > 0 || catalog?.canInvite) {
      const teamSection = document.createElement('div');
      teamSection.className = 'sb-section';
      const teamCount = sessions.filter(s => !!s.worker).length;
      const teamHead = document.createElement('div');
      teamHead.className = 'sb-section-head';
      const tTitle = document.createElement('span');
      tTitle.textContent = 'Team';
      const tCount = document.createElement('span');
      tCount.className = 'sb-section-count';
      tCount.textContent = String(teamCount);
      const tAdd = button('', () => { setDrawer(false); newSession(true); });
      tAdd.className = 'sb-mini-add';
      tAdd.setAttribute('aria-label', 'New team chat');
      tAdd.title = 'New team chat';
      tAdd.append(ico('plus'));
      teamHead.append(tTitle, tCount, tAdd);
      teamSection.append(teamHead);

      if (byWorker.size === 0) {
        const hint = document.createElement('div');
        hint.className = 'sb-empty-hint';
        hint.textContent = 'Add a worker in Access';
        teamSection.append(hint);
      } else {
        for (const [workerId, list] of byWorker.entries()) {
          const g = grantForWorker(workerId);
          const group = document.createElement('div');
          group.className = 'sb-worker-group';
          const wHead = document.createElement('div');
          wHead.className = 'sb-worker-head';
          const stDot = document.createElement('i');
          stDot.className = 'sb-worker-status' + (g ? ' ' + g.status : '');
          const wName = document.createElement('span');
          wName.textContent = g?.label || workerId;
          wHead.append(stDot, wName);
          if (g?.label && g.label !== workerId) {
            const slug = document.createElement('span');
            slug.className = 'sb-worker-slug';
            slug.textContent = workerId;
            wHead.append(slug);
          }
          const wAdd = button('', () => { setDrawer(false); newSession(!g && workerId === 'team' ? true : workerId); });
          wAdd.className = 'sb-mini-add';
          wAdd.setAttribute('aria-label', 'New chat for ' + workerId);
          wAdd.title = 'New chat for ' + (g?.label || workerId);
          wAdd.append(ico('plus'));
          wHead.append(wAdd);
          group.append(wHead);

          if (list.length) {
            for (const s of list) group.append(makeSidebarItem(s));
          } else {
            const empty = document.createElement('div');
            empty.className = 'sb-empty-hint';
            empty.textContent = g?.status === 'paused' ? 'Paused' : 'No active chats';
            group.append(empty);
          }
          teamSection.append(group);
        }
      }
      sections.push(teamSection);
    }
  }

  container.replaceChildren(...sections);
  container.scrollTop = keepScroll;
}

// =====================================================================
// Pooled xterm.Terminal Cache (Instant Switch, 2500-Line Scrollback)
// =====================================================================
function net(text) {
  if (text || !linkReady || ended()) $('latency').hidden = true;
  const inHeader = !!active && !!text && !ended();
  $('network').hidden = !inHeader;
  $('network').textContent = text;
  $('connection').textContent = text;
  $('connection').hidden = !text || inHeader;
}

function disconnectEntry(entry) {
  if (!entry) return;
  entry.linkReady = false;
  entry.waitingNonce = '';
  entry.probe = null;
  clearTimeout(entry.heartbeat);
  clearTimeout(entry.retry);
  entry.heartbeat = null;
  entry.retry = null;
  if (entry.socket) {
    entry.socket.onopen = entry.socket.onmessage = entry.socket.onclose = entry.socket.onerror = null;
    entry.socket.close();
    entry.socket = null;
  }
  if (entry.id === active) {
    linkReady = false;
    socket = null;
    $('latency').hidden = true;
  }
}

function disposePoolEntry(id) {
  const entry = termPool.get(id);
  if (!entry) return;
  entry.coalescer?.cancel();
  disconnectEntry(entry);
  try { entry.term.dispose(); } catch {}
  entry.container.remove();
  termPool.delete(id);
  if (active === id) {
    term = null;
    socket = null;
    linkReady = false;
    historyLines = [];
  }
}

function evictOverflowPool() {
  const limit = termPoolLimit();
  while (termPool.size > limit) {
    const oldest = Array.from(termPool.keys()).find(k => k !== active && k !== splitSessionId);
    if (!oldest) break;
    disposePoolEntry(oldest);
  }
}

function saveActiveScroll(entry) {
  if (!entry || !entry.term) return;
  const buf = entry.term.buffer.active;
  entry.viewportY = buf.viewportY;
  entry.atBottom = (buf.baseY - buf.viewportY) <= 2;
  entry.viewScrollTop = $('terminal-view').scrollTop;
}

function restoreActiveScroll(entry) {
  if (!entry || !entry.term) return;
  requestAnimationFrame(() => {
    if (entry.id !== active) return;
    if (entry.atBottom) entry.term.scrollToBottom();
    else if (typeof entry.viewportY === 'number') entry.term.scrollToLine(entry.viewportY);
    $('terminal-view').scrollTop = (typeof isWideExternalSession === 'function' && isWideExternalSession(entry))
      ? 0
      : (entry.viewScrollTop || 0);
    updateScrollFab();
  });
}

function setView(value, remember = true) {
  if (typeof closeCopyOverlay === 'function') closeCopyOverlay();
  view = value;
  // Never persist temporary Reader view across reloads or chat switches.
  if (remember && value !== 'reader') save('view', value);
  const keepChatLayer = mobileInChat || navTransition === 'pop' || navTransition === 'swipe';
  const showHub = isMobileViewport() && appMode === 'terminal' && !keepChatLayer;
  $('terminal-view').hidden = appMode !== 'terminal' || !active || value === 'reader' || showHub;
  $('reader').hidden = appMode !== 'terminal' || !active || value !== 'reader' || showHub;
  $('mode-terminal').setAttribute('aria-pressed', String(value === 'terminal'));
  $('mode-reader').setAttribute('aria-pressed', String(value === 'reader'));
  $('hdr-mode-terminal')?.setAttribute('aria-pressed', String(value === 'terminal'));
  $('hdr-mode-reader')?.setAttribute('aria-pressed', String(value === 'reader'));
  $('sb-mode-terminal')?.setAttribute('aria-pressed', String(value === 'terminal'));
  $('sb-mode-reader')?.setAttribute('aria-pressed', String(value === 'reader'));
  if (appMode === 'terminal' && active) {
    if (value === 'reader') scheduleReader();
    else scheduleSize(remember);
  }
  updateScrollFab();
  if (typeof applyTerminalTransform === 'function') applyTerminalTransform();
}

$('mode-reader').onclick = () => { setView('reader'); dialog.close(); };
$('mode-terminal').onclick = () => { setView('terminal'); dialog.close(); };
$('hdr-mode-reader').onclick = () => setView('reader');
$('hdr-mode-terminal').onclick = () => setView('terminal');
$('sb-mode-reader').onclick = () => { setDrawer(false); if (appMode !== 'terminal') setMode('terminal'); setView('reader'); };
$('sb-mode-terminal').onclick = () => { setDrawer(false); if (appMode !== 'terminal') setMode('terminal'); setView('terminal'); };

function createPoolEntry(id) {
  const s = sessions.find(x => x.id === id);
  const container = document.createElement('div');
  container.className = 'term-slot';
  container.dataset.session = id;

  const t = new Terminal({
    cols: s?.cols || 80,
    rows: s?.rows || 24,
    fontFamily: '"JetBrains Mono", ui-monospace, "SF Mono", SFMono-Regular, Menlo, Monaco, Consolas, monospace',
    fontSize: font,
    lineHeight: 1.22,
    minimumContrastRatio: 4.5,
    scrollback: termScrollbackLimit(),
    macOptionClickForcesSelection: true,
    theme: currentTermTheme()
  });

  t.loadAddon(new WebLinksAddon.WebLinksAddon((_, uri) => {
    try {
      const u = new URL(uri);
      if (['http:', 'https:'].includes(u.protocol)) window.open(u.href, '_blank', 'noopener,noreferrer');
    } catch {}
  }));

  const entry = {
    id,
    revision: s?.revision || '',
    term: t,
    container,
    socket: null,
    linkReady: false,
    liveEnded: false,
    waitingNonce: '',
    probeAt: 0,
    heartbeat: null,
    retry: null,
    backoff: 250,
    latencyMs: 0,
    netText: '',
    historyLines: [],
    viewportY: 0,
    atBottom: true,
    viewScrollTop: 0,
    needsReconnect: false,
    sgrMouse: true,
    altScrollUp: 0,
    externalSize: !!(isMobileViewport() && s?.cols && s.cols > geometry().cols + 8),
    wideZoomMode: 'readable',
    customScale: 0,
    panX: 0,
    panY: 0,
    followBottom: true,
    takeoverUntil: 0
  };

  $('terminal').replaceChildren(container);
  t.open(container);
  noAutocorrect(t.textarea);
  if (matchMedia('(pointer: coarse)').matches) t.textarea.inputMode = 'none';

  t.onScroll(() => {
    if (entry.id === active) updateScrollFab();
  });

  t.onSelectionChange(() => {
    if (entry.id === active && typeof syncTermSelectionFab === 'function') syncTermSelectionFab();
  });

  t.attachCustomKeyEventHandler(ev => {
    if (ev.type === 'keydown' && ev.key === 'Enter' && !ev.altKey && !ev.metaKey) {
      if (ev.ctrlKey) {
        if (!current()?.read_only && entry.socket?.readyState === WebSocket.OPEN) {
          entry.socket.send(wsEncoder.encode(ev.shiftKey ? '\x1b[13;6u' : '\x1b[13;5u'));
        }
        return false;
      }
      if (ev.shiftKey) {
        if (!current()?.read_only && entry.socket?.readyState === WebSocket.OPEN) {
          entry.socket.send(wsEncoder.encode('\x1b\r'));
        }
        return false;
      }
    }
    return true;
  });

  t.onData(text => {
    if (entry.id !== active) return;
    if (!current()?.read_only && entry.socket?.readyState === WebSocket.OPEN) {
      markSessionUserInput(entry.id);
      entry.socket.send(wsEncoder.encode(text));
    }
  });

  termPool.set(id, entry);
  evictOverflowPool();
  return entry;
}

function select(id, force = false) {
  if (id === active && term && !force) return;
  if (typeof closeCopyOverlay === 'function') closeCopyOverlay();
  if (typeof syncTermSelectionFab === 'function') syncTermSelectionFab();
  awaitingSession = false;
  cancelPadTap();
  cancelTouchInertia();

  if (active && active !== id) {
    const prev = termPool.get(active);
    if (prev) {
      clearTimeout(prev.heartbeat);
      clearTimeout(prev.retry);
      prev.heartbeat = prev.retry = null;
      if (!prev.liveEnded && (!prev.socket || prev.socket.readyState !== WebSocket.OPEN)) {
        disconnectEntry(prev);
        prev.needsReconnect = true;
      }
      saveActiveScroll(prev);
      $('term-park').append(prev.container);
    }
  }
  if (force && id) disposePoolEntry(id);

  active = id;
  save('last', id);
  resetReader();
  syncMobileShell();

  if (!id) {
    term = null;
    socket = null;
    linkReady = false;
    liveEnded = false;
    historyLines = [];
    $('terminal').replaceChildren();
    loadComposer();
    renderStatus();
    renderSidebar();
    net('');
    setView(view, false);
    if (typeof updateWideBar === 'function') updateWideBar();
    return;
  }

  let entry = termPool.get(id);
  const reused = !!entry;
  if (reused) {
    termPool.delete(id);
    termPool.set(id, entry);
    $('terminal').replaceChildren(entry.container);
  } else {
    if (appMode === 'terminal' && (!isMobileViewport() || mobileInChat || navTransition)) {
      $('terminal-view').hidden = false;
    }
    entry = createPoolEntry(id);
  }

  term = entry.term;
  socket = entry.socket;
  linkReady = entry.linkReady;
  liveEnded = entry.liveEnded;
  historyLines = entry.historyLines;

  loadComposer();
  renderStatus();
  renderSidebar();
  if (typeof renderWorkspaceTabbar === 'function') renderWorkspaceTabbar();
  net(entry.netText);
  if (entry.linkReady && entry.latencyMs && !ended()) {
    $('latency').firstElementChild.textContent = entry.latencyMs + ' ms';
    $('latency').hidden = false;
  } else {
    $('latency').hidden = true;
  }

  setView(view, false);
  if (reused) {
    fitFont();
    restoreActiveScroll(entry);
    if (!entry.liveEnded && (!entry.socket || entry.socket.readyState === WebSocket.CLOSED || entry.socket.readyState === WebSocket.CLOSING || entry.needsReconnect)) {
      entry.needsReconnect = false;
      connectEntry(entry);
    } else if (entry.linkReady) {
      entry.probe?.();
      drainQueue();
    }
  } else {
    fitFont();
    connectEntry(entry);
  }
}

// Reorder legacy server frames that send ?1000h followed by ?1002l?1003l,
// which causes xterm to reset active mouse protocol to NONE.
const LEGACY_MOUSE_BLOCK = /\x1b\[\?1000([hl])\x1b\[\?1002([hl])\x1b\[\?1003([hl])\x1b\[\?1006([hl])/g;

function normalizeMouseModes(entry, data) {
  if (!data) return data;
  if (data.indexOf('\x1b[?100') === -1) return data;
  const fixed = data.replace(LEGACY_MOUSE_BLOCK, (_, m0, m2, m3, m6) => {
    const off = [];
    const on = [];
    for (const [code, flag] of [[1000, m0], [1002, m2], [1003, m3], [1006, m6]]) {
      if (flag === 'h') on.push('\x1b[?' + code + 'h');
      else off.push('\x1b[?' + code + 'l');
    }
    entry.mouseEnabled = (m0 === 'h' || m2 === 'h' || m3 === 'h');
    entry.sgrMouse = (m6 === 'h');
    return off.join('') + on.join('');
  });
  const on6 = fixed.lastIndexOf('\x1b[?1006h');
  const off6 = fixed.lastIndexOf('\x1b[?1006l');
  if (on6 > off6) entry.sgrMouse = true;
  else if (off6 > on6) entry.sgrMouse = false;
  return fixed;
}

function writeEntryFrame(entry, f) {
  const payload = normalizeMouseModes(entry, f.data);

  const buf = entry.term.buffer.active;
  const wasNormal = buf.type !== 'alternate' && buf !== entry.term.buffer.alternate;
  const wasAtBottom = (buf.baseY - buf.viewportY) <= 2;
  const keepLine = buf.viewportY;

  const resized = entry.term.cols !== f.cols || entry.term.rows !== f.rows;
  if (resized) {
    entry.term.resize(f.cols, f.rows);
    if (isMobileViewport()) {
      const phoneCols = geometry().cols;
      if (f.cols > phoneCols + 8 && Date.now() > (entry.takeoverUntil || 0)) {
        entry.externalSize = true;
      } else if (f.cols <= phoneCols + 8) {
        entry.externalSize = false;
        entry.customScale = 0;
        entry.panX = 0;
        entry.panY = 0;
      }
    }
    if (entry.id === active) fitFont();
  }
  if (f.snapshot) {
    entry.historyLines = [];
    entry.altScrollUp = 0;
  }
  if (f.history && f.history.length) {
    const limit = termScrollbackLimit();
    if (f.history.length >= limit) {
      entry.historyLines = f.history.slice(-limit);
    } else {
      for (let i = 0; i < f.history.length; i++) entry.historyLines.push(f.history[i]);
      if (entry.historyLines.length > limit + 512) {
        entry.historyLines.splice(0, entry.historyLines.length - limit);
      }
    }
  }
  if (entry.id === active) historyLines = entry.historyLines;

  const cleanPayload = (typeof payload === 'string' && payload.includes('\t') && payload.includes('\x1b[?2026h\x1b[?25l\x1b[?7l'))
    ? payload.replace(/\t/g, ' ')
    : payload;
  entry.term.write(cleanPayload, () => {
    if (wasNormal && !wasAtBottom && !f.snapshot) {
      entry.term.scrollToLine(keepLine);
    }
    if (entry.id === active) {
      if (resized || widthMode || isWideExternalSession(entry)) fitFont();
      if (view === 'reader') scheduleReader();
      updateScrollFab();
    }
  });
  if (f.clipboard && entry.id === active) {
    copyText(f.clipboard).catch(() => {});
  }
}

function enqueueEntryFrame(entry, f) {
  if (!window.SrvPerf) {
    writeEntryFrame(entry, f);
    return;
  }
  if (!entry.coalescer) {
    entry.coalescer = window.SrvPerf.createFrameCoalescer(batch => {
      if (termPool.get(entry.id) === entry) writeEntryFrame(entry, batch);
    });
  }
  entry.coalescer.push(f);
}

function connectEntry(entry) {
  if (!entry || !termPool.has(entry.id)) return;
  disconnectEntry(entry);
  entry.netText = 'Reconnecting…';
  if (entry.id === active) net(entry.netText);

  const url = new URL(apiPrefix() + target('stream', entry.id), base);
  url.searchParams.set('v', '2');
  if (matchMedia('(pointer: fine)').matches) {
    url.searchParams.set('fps', '60');
    url.searchParams.set('client', 'desktop');
  }
  url.protocol = location.protocol === 'https:' ? 'wss:' : 'ws:';

  const ws = new WebSocket(url);
  entry.socket = ws;
  if (entry.id === active) socket = ws;

  function timeout(ms) {
    clearTimeout(entry.heartbeat);
    entry.heartbeat = null;
    if (entry.id !== active) return;
    entry.heartbeat = setTimeout(() => {
      const sess = sessions.find(x => x.id === entry.id);
      if (entry.socket === ws && !entry.liveEnded && !sess?.exited && entry.id === active) {
        entry.netText = 'Reconnecting…';
        net(entry.netText);
        connectEntry(entry);
      }
    }, ms);
  }

  function probe() {
    if (entry.id !== active || ws !== entry.socket || ws.readyState !== WebSocket.OPEN) return;
    entry.probeAt = performance.now();
    entry.waitingNonce = crypto.randomUUID();
    ws.send(JSON.stringify({ type: 'ping', text: entry.waitingNonce }));
    timeout(entry.linkReady ? 6000 : 10000);
  }
  entry.probe = probe;

  timeout(10000);
  ws.onopen = () => { if (ws === entry.socket) probe(); };
  ws.onmessage = e => {
    if (ws !== entry.socket || !termPool.has(entry.id)) return;
    const f = JSON.parse(e.data);
    if (f.type === 'ping') { if (entry.id === active && !entry.waitingNonce) probe(); return; }
    if (f.type === 'pong') {
      if (f.text !== entry.waitingNonce) return;
      const wasReady = entry.linkReady;
      entry.waitingNonce = '';
      entry.linkReady = true;
      entry.backoff = 250;
      entry.netText = '';
      entry.latencyMs = Math.max(1, Math.round(performance.now() - entry.probeAt));
      if (entry.id === active) {
        timeout(20000);
        linkReady = true;
        net('');
        if (!ended()) {
          $('latency').firstElementChild.textContent = entry.latencyMs + ' ms';
          $('latency').hidden = false;
        }
        drainQueue();
        if (!wasReady) {
          const curSess = sessions.find(x => x.id === entry.id);
          if (isMobileViewport() && (entry.externalSize || (curSess?.cols && curSess.cols > geometry().cols + 8))) {
            entry.externalSize = true;
            fitFont();
          } else {
            scheduleSize(true);
          }
        }
      }
      return;
    }

    enqueueEntryFrame(entry, f);

    if (f.exited) {
      clearTimeout(entry.heartbeat);
      entry.linkReady = false;
      entry.liveEnded = true;
      if (entry.id === active) {
        linkReady = false;
        liveEnded = true;
        composeState();
      }
      refresh().catch(() => {});
    }
  };
  ws.onclose = () => {
    if (ws !== entry.socket || !termPool.has(entry.id) || entry.liveEnded) return;
    entry.linkReady = false;
    clearTimeout(entry.heartbeat);
    entry.netText = 'Reconnecting…';
    if (entry.id === active) {
      linkReady = false;
      net(entry.netText);
      entry.retry = setTimeout(() => connectEntry(entry), entry.backoff);
      entry.backoff = Math.min(5000, entry.backoff * 2);
    } else {
      entry.needsReconnect = true;
    }
  };
  ws.onerror = () => ws.close();
}

function resume() {
  if (document.hidden) return;
  connectEvents();
  const entry = termPool.get(active);
  if (entry && !ended()) {
    if (!entry.socket || entry.socket.readyState !== WebSocket.OPEN) connectEntry(entry);
    else if (!entry.waitingNonce) {
      try { entry.probe?.(); } catch { connectEntry(entry); }
    }
  }
  refresh().catch(() => {});
  updateWake();
}

document.addEventListener('visibilitychange', resume);
window.addEventListener('online', () => {
  connectEvents();
  const entry = termPool.get(active);
  if (entry && !ended()) connectEntry(entry);
  refresh().catch(() => {});
});
window.addEventListener('offline', () => {
  disconnectEvents();
  for (const entry of termPool.values()) {
    disconnectEntry(entry);
    if (entry.id === active && !ended()) {
      entry.netText = 'Offline';
      net(entry.netText);
    } else if (!entry.liveEnded) {
      entry.needsReconnect = true;
    }
  }
});

async function updateWake() {
  if (!prefs('wake', false) || document.hidden) {
    await wakeLock?.release().catch(() => {});
    wakeLock = null;
    return;
  }
  if (wakeLock && !wakeLock.released) return;
  try { wakeLock = await navigator.wakeLock.request('screen'); }
  catch { save('wake', false); notice('Screen wake lock unavailable'); }
}

// =====================================================================
// Sheets & Modals (Shared Fluid Spring Presentation, Detents & Back Stack)
// =====================================================================
const sheetCtl = window.Fluid.attachSheet(
  dialog,
  dialog.querySelector('.sheet'),
  dialog.querySelector('.sheet-head'),
  $('dialog-scrim'),
  $('sheet-grabber')
);
const sheetStack = [];
let currentSheetMeta = null;

function syncSheetBackBtn() {
  const back = $('sheet-back');
  if (back) back.hidden = sheetStack.length === 0;
}

dialog.onclose = () => {
  sheetStack.length = 0;
  currentSheetMeta = null;
  syncSheetBackBtn();
  sheetCtl.reset();
  delete dialog.dataset.mode;
};

function sheetSupportsMediumDetent(kind, mode) {
  if (mode === 'modal') return false;
  return kind === 'sessions' || kind === 'settings' || kind === 'hub-settings';
}

function renderSheetFrame(label, items, kind, mode, { isFreshOpen = false } = {}) {
  $('view-options').hidden = kind !== 'settings';
  sheetKind = kind;
  if (mode) dialog.dataset.mode = mode;
  else delete dialog.dataset.mode;
  $('sheet-title').textContent = label;
  content.replaceChildren(...items);
  content.scrollTop = 0;
  currentSheetMeta = { label, kind, mode };
  syncSheetBackBtn();

  const allowMedium = sheetSupportsMediumDetent(kind, mode);
  if (isFreshOpen) {
    dialog.showModal();
    sheetCtl.present({
      isModal: mode === 'modal',
      allowMedium,
      initialDetent: allowMedium ? 'medium' : 'large'
    });
    armMobileBack();
  } else {
    sheetCtl.configureDetents({
      allowMedium,
      initial: allowMedium ? 'medium' : 'large'
    });
  }
}

function pane(label, items, kind = '', mode = '') {
  const wasOpen = dialog.open;
  if (wasOpen && currentSheetMeta && currentSheetMeta.kind !== kind) {
    sheetStack.push({
      label: currentSheetMeta.label,
      kind: currentSheetMeta.kind,
      mode: currentSheetMeta.mode,
      nodes: Array.from(content.childNodes)
    });
  } else if (!wasOpen) {
    sheetStack.length = 0;
  }
  renderSheetFrame(label, items, kind, mode, { isFreshOpen: !wasOpen });
}

function popSheet() {
  const prev = sheetStack.pop();
  if (!prev) {
    dialog.close();
    return;
  }
  renderSheetFrame(prev.label, prev.nodes, prev.kind, prev.mode, { isFreshOpen: false });
  if (prev.kind === 'sessions') {
    rowSignature = '';
    fillSessionSheet();
  }
}

$('sheet-back')?.addEventListener('click', () => popSheet());

function makeSessionSheetRow(s) {
  const row = document.createElement('div');
  row.className = 'session-row';

  const mainBtn = button('', () => {
    const cur = row._sess;
    if (!cur) return;
    openMobileChat(cur.id);
    dialog.close();
  });
  mainBtn.className = 'session-row-main';

  const badge = document.createElement('span');
  badge.className = 'session-agent-badge';
  const badgeIconWrap = document.createElement('span');
  badgeIconWrap.style.display = 'inline-flex';
  const pip = document.createElement('i');
  badge.append(badgeIconWrap, pip);

  const info = document.createElement('div');
  info.className = 'session-row-info';
  const name = document.createElement('strong');
  const detail = document.createElement('small');
  const agSpan = document.createElement('span');
  agSpan.className = 'session-row-agent';
  const sep1 = document.createElement('span');
  sep1.className = 'hub-sub-sep session-row-dir-sep';
  sep1.textContent = '·';
  const dSpan = document.createElement('span');
  dSpan.className = 'hub-sub-dir session-row-dir';
  const sep2 = document.createElement('span');
  sep2.className = 'hub-sub-sep';
  sep2.textContent = '·';
  const stSpan = document.createElement('span');
  detail.append(agSpan, sep1, dSpan, sep2, stSpan);
  info.append(name, detail);
  mainBtn.append(badge, info);

  const side = document.createElement('div');
  side.className = 'session-row-side';
  const up = document.createElement('span');
  up.className = 'session-row-time';
  side.append(up);

  const ren = button('', () => { if (row._sess) renameSessionModal(row._sess); });
  ren.className = 'session-row-act';
  ren.title = 'Rename';
  ren.append(ico('edit'));

  const cls = button('', () => {
    const cur = row._sess;
    if (!cur) return;
    if (isMobileViewport() && status(cur) !== 'Running') {
      dialog.close();
      queueMobileClose(cur);
    } else {
      confirmAction('close', cur);
    }
  });
  cls.className = 'session-row-act danger';
  cls.title = 'Close';
  cls.append(ico('trash'));
  side.append(ren, cls);

  row.append(mainBtn, side);
  row._refs = { mainBtn, badge, badgeIconWrap, pip, name, agSpan, sep1, dSpan, stSpan, up, ren, cls };
  row._state = {};
  updateSessionSheetRow(row, s);
  return row;
}

function updateSessionSheetRow(row, s) {
  row._sess = s;
  const r = row._refs;
  const prev = row._state;
  const stLabel = status(s);
  const aKey = agentBrandKey(s.agent);
  const copy = hubRowCopy(s, stLabel);
  const upTxt = uptime(s);
  const isCur = s.id === active;
  const ro = !!s.read_only;
  let changed = false;

  if (prev.id !== s.id) { row.dataset.id = s.id; prev.id = s.id; changed = true; }
  if (prev.isCur !== isCur) {
    if (isCur) row.setAttribute('data-current', 'true');
    else row.removeAttribute('data-current');
    r.mainBtn.setAttribute('aria-current', String(isCur));
    prev.isCur = isCur;
    changed = true;
  }
  if (prev.aKey !== aKey) {
    r.badge.dataset.agent = aKey;
    r.badgeIconWrap.replaceChildren(agentIcon(s.agent));
    r.agSpan.dataset.agent = aKey;
    r.agSpan.textContent = agentDisplayName(s.agent);
    prev.aKey = aKey;
    changed = true;
  }
  if (prev.stLabel !== stLabel) {
    const quiet = stLabel === 'Ready' || stLabel === 'Exited';
    r.pip.className = 'session-agent-pip ' + dotClass(stLabel) + (quiet ? ' is-quiet' : '');
    r.stSpan.className = 'hub-sub-state'
      + (stLabel === 'Running' ? ' is-running' : stLabel === 'Waiting' ? ' is-waiting' : stLabel === 'Exited' ? ' is-exited' : '');
    r.stSpan.textContent = stLabel;
    prev.stLabel = stLabel;
    changed = true;
  }
  if (prev.heading !== copy.heading) {
    r.name.textContent = copy.heading;
    r.ren.setAttribute('aria-label', 'Rename ' + copy.heading);
    r.cls.setAttribute('aria-label', 'Close ' + copy.heading);
    prev.heading = copy.heading;
    changed = true;
  }
  if (prev.dir !== copy.dir) {
    r.sep1.hidden = !copy.dir;
    r.dSpan.hidden = !copy.dir;
    r.dSpan.textContent = copy.dir;
    prev.dir = copy.dir;
    changed = true;
  }
  if (prev.upTxt !== upTxt) {
    r.up.textContent = upTxt;
    prev.upTxt = upTxt;
    changed = true;
  }
  if (prev.ro !== ro) {
    r.ren.hidden = ro;
    r.cls.hidden = ro;
    prev.ro = ro;
    changed = true;
  }
  return changed;
}

const sessionSheetMatcher = window.SrvPerf ? window.SrvPerf.createSessionListMatcher() : null;

function fillSessionSheet() {
  const visible = sessions.filter(s => !mobilePendingCloseIds.has(s.id));
  if (sessionSheetMatcher) {
    if (content.querySelector('.sheet-group') && sessionSheetMatcher.isSame(visible, status, uptime, active || '', visible.length)) {
      return;
    }
    sessionSheetMatcher.commit(visible, status, uptime, active || '', visible.length);
  } else {
    const sig = JSON.stringify(visible.map(s => [s.id, s.worker || '', s.id === active, title(s), status(s), uptime(s), s.shared, s.read_only]));
    if (sig === rowSignature) return;
    rowSignature = sig;
  }

  let group = content.querySelector('#sessions-sheet-group');
  if (visible.length && group && window.SrvPerf) {
    window.SrvPerf.patchKeyedRows(group, visible, s => s.id, makeSessionSheetRow, updateSessionSheetRow);
    return;
  }

  const keepScroll = content.scrollTop;
  const out = [];
  if (visible.length) {
    const grp = document.createElement('div');
    grp.id = 'sessions-sheet-group';
    grp.className = 'sheet-group';
    if (window.SrvPerf) {
      window.SrvPerf.patchKeyedRows(grp, visible, s => s.id, makeSessionSheetRow, updateSessionSheetRow);
    } else {
      for (const s of visible) grp.append(makeSessionSheetRow(s));
    }
    out.push(grp);
  }
  const add = button('New Chat', () => newSession(false));
  add.className = 'primary nc-start-btn';
  out.push(add);

  content.replaceChildren(...out);
  content.scrollTop = keepScroll;
}

function showSessions() {
  rowSignature = '';
  pane('Chats', [], 'sessions');
  fillSessionSheet();
}
$('sessions').onclick = showSessions;
$('session-name').ondblclick = e => {
  const s = current();
  if (s && !s.read_only) { e.stopPropagation(); renameSessionModal(s); }
};
$('dismiss').onclick = () => dialog.close();
dialog.onclick = e => { if (e.target === dialog || e.target === $('dialog-scrim')) dialog.close(); };

// =====================================================================
// 1-Screen New Chat Sheet (Installed Agents First + Inline Folder Picker)
// =====================================================================
let starting = false;

function launchKey(host, targetVal) {
  return (targetVal && targetVal !== 'personal' ? targetVal + ':' : '') + host;
}

async function startSession(host, dir, agentId, name = '', targetVal = 'personal') {
  if (starting) return;
  starting = true;
  try {
    const { cols, rows } = geometry();
    const q = targetVal === 'team'
      ? 'execution=team'
      : (targetVal && targetVal !== 'personal' ? 'worker=' + encodeURIComponent(targetVal) : '');
    const body = { host, dir, agent: agentId, cols, rows };
    if (name && name.trim()) body.name = name.trim();
    const s = await api(q ? 'sessions?' + q : 'sessions', body);
    const key = launchKey(host, targetVal);
    save('agent:' + key, agentId);
    save('recent:' + key, [dir, ...prefs('recent:' + key, []).filter(p => p !== dir)].slice(0, 8));
    ++refreshSeq;
    pendingSessionId = s.id;
    pendingSessionUntil = Date.now() + 4500;
    sessions.push(s);
    const fromHub = !dialog.open && isMobileViewport() && appMode === 'terminal' && !mobileInChat;
    if (dialog.open) dialog.close();
    if (isMobileViewport()) {
      openMobileChat(s.id, { animate: fromHub });
    } else {
      mobileInChat = true;
      if (appMode !== 'terminal') setMode('terminal');
      select(s.id);
      syncMobileShell();
    }
    await refresh();
  } finally {
    starting = false;
  }
}

async function newSession(targetOpt = false, presetDir = '') {
  if (!catalog) return;
  let targetVal = 'personal';
  if (typeof targetOpt === 'string' && targetOpt) targetVal = targetOpt;
  else if (targetOpt === true) targetVal = 'team';

  const state = {
    target: targetVal,
    cat: catalog,
    host: 'local',
    agent: '',
    dir: presetDir || '',
    name: '',
    showAllAgents: false,
    browserOpen: false,
    browseTicket: 0,
    loading: false,
    error: ''
  };

  async function loadTargetCatalog() {
    const q = state.target === 'team'
      ? 'execution=team'
      : (state.target !== 'personal' ? 'worker=' + encodeURIComponent(state.target) : '');
    state.cat = q ? await api('catalog?' + q) : catalog;
    const hostList = Object.keys(state.cat.hosts || { local: ['~'] });
    if (!hostList.includes(state.host)) state.host = hostList[0] || 'local';

    const allAgents = state.cat.agents || [];
    const installed = allAgents.filter(a => a.installed !== false);
    const preferred = prefs('agent:' + launchKey(state.host, state.target), '');
    const pool = installed.length ? installed : allAgents;
    if (!state.agent || !allAgents.some(a => a.id === state.agent)) {
      state.agent = pool.find(a => a.id === preferred)?.id || pool[0]?.id || '';
    }

    if (!state.dir) {
      const saved = prefs('recent:' + launchKey(state.host, state.target), []);
      const curDir = (state.target === 'personal' && current() && !current().worker && current().host === state.host)
        ? current().dir
        : '';
      state.dir = curDir || saved[0] || state.cat.hosts?.[state.host]?.[0] || '~';
    }
  }

  try {
    await loadTargetCatalog();
  } catch (e) {
    notice(e.message || 'Failed to load catalog');
    return;
  }

  const form = document.createElement('form');
  form.className = 'nc-form';

  const errBox = document.createElement('div');
  errBox.className = 'form-error';
  errBox.hidden = true;

  const targetSection = document.createElement('div');
  targetSection.className = 'nc-section';
  const hostSection = document.createElement('div');
  hostSection.className = 'nc-section';
  const agentSection = document.createElement('div');
  agentSection.className = 'nc-section';
  const dirSection = document.createElement('div');
  dirSection.className = 'nc-section';
  const browserBox = document.createElement('div');
  browserBox.className = 'nc-browser';
  browserBox.hidden = true;

  const nameInput = document.createElement('input');
  nameInput.type = 'text';
  nameInput.maxLength = 80;
  nameInput.placeholder = 'Optional chat name (e.g. fix-scroll)';
  nameInput.autocomplete = 'off';
  nameInput.setAttribute('aria-label', 'Chat name');
  nameInput.oninput = () => { state.name = nameInput.value; };

  const nameSection = document.createElement('div');
  nameSection.className = 'nc-section';
  const nameLbl = document.createElement('span');
  nameLbl.className = 'nc-label';
  nameLbl.textContent = 'Name (optional)';
  const nameCard = document.createElement('div');
  nameCard.className = 'nc-card nc-input-card';
  nameCard.append(nameInput);
  nameSection.append(nameLbl, nameCard);

  const startBtn = document.createElement('button');
  startBtn.type = 'submit';
  startBtn.className = 'primary nc-start-btn';

  function showErr(msg) {
    state.error = msg || '';
    errBox.textContent = state.error;
    errBox.hidden = !state.error;
  }

  function updateStartBtn() {
    const aName = (state.cat.agents || []).find(a => a.id === state.agent)?.name || state.agent || 'Agent';
    const dName = folderBase(state.dir);
    startBtn.disabled = state.loading || !state.agent;
    startBtn.textContent = state.loading ? 'Starting…' : ('Start ' + aName + ' in ' + dName);
  }

  function renderTargetRow() {
    if (!isOwner() || (!catalog?.canInvite && grants.length === 0)) {
      targetSection.hidden = true;
      return;
    }
    targetSection.hidden = false;
    const lbl = document.createElement('span');
    lbl.className = 'nc-label';
    lbl.textContent = 'Workspace';
    const row = document.createElement('div');
    row.className = 'nc-agent-grid';
    const opts = [['personal', 'Personal'], ['team', 'Team'], ...grants.map(g => [g.id, '@' + (g.label || g.id)])];
    for (const [val, label] of opts) {
      const chip = button(label, async () => {
        if (state.target === val) return;
        state.target = val;
        state.dir = '';
        state.browserOpen = false;
        browserBox.hidden = true;
        showErr('');
        await loadTargetCatalog();
        renderAll();
      });
      chip.className = 'nc-chip';
      chip.setAttribute('aria-pressed', String(state.target === val));
      row.append(chip);
    }
    const card = document.createElement('div');
    card.className = 'nc-card';
    card.append(row);
    targetSection.replaceChildren(lbl, card);
  }

  function renderHostRow() {
    const hosts = Object.keys(state.cat.hosts || { local: ['~'] });
    if (hosts.length <= 1) {
      hostSection.hidden = true;
      return;
    }
    hostSection.hidden = false;
    const lbl = document.createElement('span');
    lbl.className = 'nc-label';
    lbl.textContent = 'Server';
    const row = document.createElement('div');
    row.className = 'nc-agent-grid';
    for (const h of hosts) {
      const chip = button(h === 'local' ? 'This Server' : h, () => {
        state.host = h;
        state.dir = state.cat.hosts[h]?.[0] || '~';
        renderAll();
      });
      chip.className = 'nc-chip';
      chip.setAttribute('aria-pressed', String(state.host === h));
      row.append(chip);
    }
    const card = document.createElement('div');
    card.className = 'nc-card';
    card.append(row);
    hostSection.replaceChildren(lbl, card);
  }

  function renderAgents() {
    const all = state.cat.agents || [];
    const installed = all.filter(a => a.installed !== false);
    const unavailable = all.filter(a => a.installed === false);
    const visible = state.showAllAgents ? all : (installed.length ? installed : all);

    const head = document.createElement('div');
    head.className = 'nc-label-row';
    const lbl = document.createElement('span');
    lbl.className = 'nc-label';
    lbl.textContent = 'Agent';
    head.append(lbl);
    if (unavailable.length && installed.length) {
      const toggle = button(
        state.showAllAgents ? 'Hide unavailable' : ('Show all (' + all.length + ')'),
        () => { state.showAllAgents = !state.showAllAgents; renderAgents(); }
      );
      toggle.className = 'nc-link';
      head.append(toggle);
    }

    const grid = document.createElement('div');
    grid.className = 'nc-agent-grid';
    for (const a of visible) {
      const chip = button('', () => {
        state.agent = a.id;
        showErr('');
        renderAgents();
        updateStartBtn();
      });
      chip.className = 'nc-chip' + (a.installed === false ? ' is-dim' : '');
      chip.dataset.agent = agentBrandKey(a.id);
      chip.setAttribute('aria-pressed', String(state.agent === a.id));
      const lblSpan = document.createElement('span');
      lblSpan.textContent = a.name || a.id;
      chip.append(agentIcon(a.id), lblSpan);
      grid.append(chip);
    }
    const card = document.createElement('div');
    card.className = 'nc-card';
    card.append(grid);
    agentSection.replaceChildren(head, card);
  }

  async function loadFolderBrowser(pathToLoad) {
    const ticket = ++state.browseTicket;
    browserBox.hidden = false;
    browserBox.replaceChildren(Object.assign(document.createElement('div'), { className: 'sb-empty-hint', textContent: 'Loading folders…' }));

    try {
      const params = { host: state.host, path: pathToLoad };
      if (state.target === 'team') params.execution = 'team';
      else if (state.target !== 'personal') params.worker = state.target;
      const res = await api('dirs?' + new URLSearchParams(params));
      if (ticket !== state.browseTicket || !dialog.open) return;

      state.dir = res.path || pathToLoad;
      renderDirSection(false);

      const roots = document.createElement('div');
      roots.className = 'nc-browser-roots';
      const rootChoices = (catalog?.fullAccess || (isOwner() && state.target === 'personal'))
        ? ['~', '/', '/opt', '/srv', '/var/www']
        : (state.cat.hosts?.[state.host]?.length ? state.cat.hosts[state.host] : ['~']);
      for (const r of rootChoices) {
        const rb = button(r, () => loadFolderBrowser(r));
        if (state.dir === r) rb.setAttribute('aria-pressed', 'true');
        roots.append(rb);
      }

      const pathInput = noAutocorrect(document.createElement('input'));
      pathInput.type = 'text';
      pathInput.placeholder = '/path/to/project';
      pathInput.value = state.dir;
      pathInput.setAttribute('aria-label', 'Folder path');
      const go = () => { if (pathInput.value.trim()) loadFolderBrowser(pathInput.value.trim()); };
      pathInput.onkeydown = e => { if (e.key === 'Enter') { e.preventDefault(); go(); } };
      const goBtn = button('Go', go);
      goBtn.className = 'secondary';
      const pathRow = document.createElement('div');
      pathRow.className = 'dir-add-row';
      pathRow.append(pathInput, goBtn);

      const list = document.createElement('div');
      list.className = 'nc-browser-list';

      if (res.missing) {
        const msg = document.createElement('div');
        msg.className = 'sb-empty-hint';
        msg.textContent = 'Folder does not exist: ' + res.path;
        list.append(msg);
        if (res.suggestion) {
          const sug = button('Use ' + res.suggestion, () => loadFolderBrowser(res.suggestion));
          sug.className = 'secondary';
          list.append(sug);
        }
        if (res.can_create) {
          const mk = button('Create folder ' + res.path, async () => {
            mk.disabled = true;
            const q = state.target === 'team'
              ? 'execution=team'
              : (state.target !== 'personal' ? 'worker=' + encodeURIComponent(state.target) : '');
            const created = await api(q ? 'dirs?' + q : 'dirs', { host: state.host, path: res.path });
            notice('Created ' + created.path);
            loadFolderBrowser(created.path);
          });
          mk.className = 'primary';
          list.append(mk);
        }
      } else {
        if (res.parent && res.parent !== res.path) {
          const upBtn = button('', () => loadFolderBrowser(res.parent));
          upBtn.append(ico('up'), document.createTextNode('.. (' + folderBase(res.parent) + ')'));
          list.append(upBtn);
        }
        for (const d of (res.dirs || [])) {
          const full = (res.path === '/' ? '' : res.path.replace(/\/$/, '')) + '/' + d;
          const b = button('', () => loadFolderBrowser(full));
          b.append(ico('folder'), document.createTextNode(d));
          list.append(b);
        }
        if (!res.dirs?.length) {
          const empty = document.createElement('div');
          empty.className = 'sb-empty-hint';
          empty.textContent = 'No subfolders here';
          list.append(empty);
        }
      }

      browserBox.replaceChildren(roots, pathRow, list);
    } catch (e) {
      if (ticket !== state.browseTicket) return;
      browserBox.replaceChildren(Object.assign(document.createElement('div'), { className: 'form-error', textContent: e.message || 'Cannot read folder' }));
    }
  }

  function renderDirSection(syncBrowser = true) {
    const saved = prefs('recent:' + launchKey(state.host, state.target), []);
    const fromSessions = sessions
      .filter(s => s.host === state.host && !s.read_only && (state.target === 'personal' ? !s.worker : s.worker === state.target))
      .slice()
      .reverse()
      .map(s => s.dir);
    const configured = state.cat.hosts?.[state.host] || [];
    const recent = [...new Set([...saved, ...fromSessions, ...configured])].slice(0, 6);

    const head = document.createElement('div');
    head.className = 'nc-label-row';
    const lbl = document.createElement('span');
    lbl.className = 'nc-label';
    lbl.textContent = 'Project folder';
    head.append(lbl);

    const pathBar = document.createElement('div');
    pathBar.className = 'nc-path-bar';
    const pathIco = ico('folder');
    pathIco.classList.add('nc-path-ico');
    const pathText = document.createElement('span');
    pathText.className = 'nc-path-text';
    pathText.textContent = state.dir;
    pathText.title = state.dir;

    const browseBtn = button(state.browserOpen ? 'Done' : 'Browse', () => {
      state.browserOpen = !state.browserOpen;
      if (state.browserOpen) loadFolderBrowser(state.dir);
      else browserBox.hidden = true;
      renderDirSection(false);
    });
    browseBtn.className = 'secondary nc-browse-btn';
    pathBar.append(pathIco, pathText, browseBtn);

    const dirCard = document.createElement('div');
    dirCard.className = 'nc-card nc-dir-card';
    dirCard.append(pathBar);
    if (recent.length && !state.browserOpen) {
      const chipsWrap = document.createElement('div');
      chipsWrap.className = 'nc-dir-recent';
      const chips = document.createElement('div');
      chips.className = 'nc-agent-grid';
      for (const dir of recent) {
        const chip = button(folderBase(dir) === '~' ? '~' : folderBase(dir), () => {
          state.dir = dir;
          showErr('');
          renderDirSection(false);
          updateStartBtn();
        });
        chip.title = dir;
        chip.className = 'nc-chip nc-chip-dir';
        chip.setAttribute('aria-pressed', String(state.dir === dir));
        chips.append(chip);
      }
      chipsWrap.append(chips);
      dirCard.append(chipsWrap);
    }
    if (syncBrowser && !state.browserOpen) browserBox.hidden = true;
    dirCard.append(browserBox);
    dirSection.replaceChildren(head, dirCard);
    updateStartBtn();
  }

  function renderAll() {
    renderTargetRow();
    renderHostRow();
    renderAgents();
    renderDirSection();
    updateStartBtn();
  }

  form.onsubmit = async e => {
    e.preventDefault();
    if (!state.agent || state.loading) return;
    showErr('');
    state.loading = true;
    updateStartBtn();
    try {
      await startSession(state.host, state.dir, state.agent, state.name, state.target);
    } catch (err) {
      state.loading = false;
      showErr(err.message || 'Failed to start chat');
      updateStartBtn();
    }
  };

  renderAll();
  form.append(errBox, agentSection, dirSection, targetSection, hostSection, nameSection, startBtn);
  pane('New Chat', [form], 'new-chat');
}

$('first').onclick = $('new-session').onclick = () => newSession(false);

// =====================================================================
// Clipboard & Actions Sheet
// =====================================================================
async function copyText(text) {
  let ok = false;
  if (navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(text);
      ok = true;
    } catch {}
  }
  if (!ok) {
    const ta = document.createElement('textarea');
    ta.value = text;
    ta.setAttribute('readonly', '');
    ta.style.cssText = 'position:fixed;top:0;left:0;width:2em;height:2em;padding:0;border:none;outline:none;box-shadow:none;background:transparent;opacity:0;font-size:16px;';
    document.body.append(ta);
    ta.focus({ preventScroll: true });
    ta.select();
    ta.setSelectionRange(0, text.length);
    try { ok = document.execCommand('copy'); } catch { ok = false; }
    ta.remove();
  }
  if (!ok) throw new Error('Clipboard copy failed');
  notice('Copied');
}

function outputSelection() {
  const ov = $('copy-overlay');
  if (ov && !ov.hidden && nativeSelectionIn(ov)) return window.getSelection().toString();
  const area = $(view === 'reader' ? 'reader' : 'terminal');
  if (nativeSelectionIn(area)) return window.getSelection().toString();
  return view === 'terminal' ? (term?.getSelection() || '') : '';
}

function copyOutput(selection) {
  clearModifiers();
  const text = selection || (term && bufferLines(term, true).join('\n'));
  if (!text) { notice('No text on screen'); return; }
  copyText(text).catch(() => notice('Clipboard permission denied'));
}

function confirmAction(op, targetSession = current()) {
  const s = targetSession;
  if (!s) return;
  const label = op === 'close' ? 'Close Chat' : op === 'shell' ? 'Drop to Shell' : 'Restart Agent';
  const confirmBtn = button(label, async () => {
    confirmBtn.disabled = true;
    const created = await api(target(op, s.id), {});
    dialog.close();
    if (op === 'close') disposePoolEntry(s.id);
    await refresh();
    if (created && active !== created.id) select(created.id);
  });
  confirmBtn.className = op === 'close' ? 'danger' : 'primary';
  const cancelBtn = button('Cancel', () => popSheet());
  cancelBtn.className = 'secondary';
  pane(label + ' · ' + title(s), [confirmBtn, cancelBtn], 'confirm');
}

function makeSheetGroup(label, rows, footer = '') {
  return window.UI.group(label, rows, footer);
}

function makeSheetRow(iconName, label, action, opts = {}) {
  return window.UI.row(iconName ? ico(iconName) : null, label, action, opts);
}

function makeSwitchRow(iconName, label, initial, onToggle) {
  return window.UI.switchRow(iconName ? ico(iconName) : null, label, initial, onToggle);
}

function settings(opts = {}) {
  const inChatContext = opts.context === 'chat'
    || (opts.context !== 'hub' && appMode === 'terminal' && !!active && (!isMobileViewport() || mobileInChat));
  const sections = [];

  let obsidianRow = null;
  const appearanceRow = window.UI.segmentedRow(
    ico('contrast'),
    'Appearance',
    [['auto', 'Auto'], ['apple-light', 'Light'], ['apple-glass', 'Dark']],
    webThemePref === 'warm-obsidian' ? '' : webThemePref,
    id => {
      applyWebTheme(id);
      obsidianRow?.setChecked(false);
    },
    'Appearance'
  );
  obsidianRow = window.UI.switchRow(
    ico('palette'),
    'Warm Obsidian',
    webThemePref === 'warm-obsidian',
    on => {
      applyWebTheme(on ? 'warm-obsidian' : 'auto');
      appearanceRow.syncValue(on ? '' : 'auto');
    }
  );

  const displayRows = [
    appearanceRow,
    obsidianRow,
    fontRow(),
    makeSwitchRow('sun', 'Keep Screen Awake', prefs('wake', false), async on => {
      save('wake', on);
      await updateWake();
    })
  ];
  sections.push(makeSheetGroup(
    'Appearance & Display',
    displayRows,
    'Auto follows your device Light or Dark appearance.'
  ));

  let soundPackRow = null;
  let bannerStyleRow = null;
  const openSoundPackPicker = () => {
    const groups = [];
    const curPack = prefs('soundPreset', 'tahoe-trophy');
    const voiceCatalog = Array.isArray(voiceCatalogCache) && voiceCatalogCache.length ? voiceCatalogCache : FEATURED_VOICE_PACKS;

    const voiceRows = voiceCatalog.map(p => {
      const key = 'pack:' + p.name;
      const selected = curPack === key;
      const statusTag = selected ? 'Active' : (p.installed ? (p.sound_count ? `${p.sound_count} lines` : 'Ready') : 'Install');
      const rowEl = makeSheetRow(
        selected ? 'check' : 'bell',
        p.display_name || p.name,
        async () => {
          save('soundPreset', key);
          const hintEl = soundPackRow?.querySelector('.sheet-row-hint');
          if (hintEl) hintEl.textContent = p.display_name || p.name;
          notice('Loading ' + (p.display_name || p.name) + '…');
          const quote = await playVoicePackClip(p.name, 'boot');
          if (quote) notice((p.display_name || p.name) + ': “' + quote + '”');
          openSoundPackPicker();
        },
        { hint: statusTag, selected, chevron: false }
      );
      if (p.description) {
        const lbl = rowEl.querySelector('.sheet-row-label');
        if (lbl) {
          const stack = el('span', { className: 'sheet-row-stack' },
            el('span', { className: 'sheet-row-title' }, p.display_name || p.name),
            el('span', { className: 'sheet-row-sub' }, p.description)
          );
          lbl.replaceWith(stack);
        }
      }
      if (p.installed && catalog?.isAdmin) {
        const delBtn = el('button', {
          type: 'button',
          className: 'sheet-row-del',
          title: 'Delete pack from server',
          style: 'margin-left:8px;padding:3px 8px;border-radius:6px;border:1px solid rgba(255,69,58,0.35);background:rgba(255,69,58,0.12);color:#ff453a;font-size:11px;cursor:pointer;flex-shrink:0;'
        }, 'Delete');
        delBtn.onclick = async ev => {
          ev.stopPropagation();
          try {
            await apiReq('DELETE', 'sound-packs/pack/' + encodeURIComponent(p.name));
            if (prefs('soundPreset', 'tahoe-trophy') === key) {
              save('soundPreset', 'tahoe-trophy');
              const hintEl = soundPackRow?.querySelector('.sheet-row-hint');
              if (hintEl) hintEl.textContent = webSoundLabel('tahoe-trophy');
            }
            voiceManifestCache.delete(p.name);
            voiceCatalogCache = null;
            notice('Deleted ' + (p.display_name || p.name));
            await fetchVoiceCatalog(true);
            if (dialog.open && dialog.dataset.pane === 'sound-packs') openSoundPackPicker();
          } catch (err) {
            notice(err?.message || 'Failed to delete pack');
          }
        };
        rowEl.appendChild(delBtn);
      }
      return rowEl;
    });
    groups.push(makeSheetGroup('SRV Facility Announcer', voiceRows));

    for (const cat of ['Apple Studio', 'Aperture & Lab']) {
      const catRows = WEB_SOUND_PACKS.filter(p => p.cat === cat).map(p =>
        makeSheetRow(
          p.id === curPack ? 'check' : 'bell',
          p.label,
          () => {
            save('soundPreset', p.id);
            playWebSound('completed', p.id);
            const hintEl = soundPackRow?.querySelector('.sheet-row-hint');
            if (hintEl) hintEl.textContent = p.label;
            openSoundPackPicker();
          },
          { hint: p.sub, selected: p.id === curPack }
        )
      );
      groups.push(makeSheetGroup(cat, catRows));
    }
    const auditionCue = async (cue, label) => {
      const quote = await playWebSound(cue);
      if (quote) notice(`${label}: “${quote}”`);
    };
    groups.push(makeSheetGroup('Situations Audition', [
      makeSheetRow('bell', 'Preview Boot', () => auditionCue('boot', 'Boot')),
      makeSheetRow('check', 'Preview Done', () => auditionCue('completed', 'Done')),
      makeSheetRow('bolt', 'Preview Marathon', () => auditionCue('done_marathon', 'Marathon')),
      makeSheetRow('bell', 'Preview Approval', () => auditionCue('approval', 'Approval')),
      makeSheetRow('bell', 'Preview Quota / 429', () => auditionCue('quota', 'Quota')),
      makeSheetRow('bell', 'Preview Error Streak', () => auditionCue('error_streak', 'Error Streak')),
      makeSheetRow('bolt', 'Test Liquid Trophy Banner', async () => {
        dialog.close();
        const quote = webNotifySoundEnabled() ? await playWebSound('approval') : null;
        showNotifBanner({
          kind: 'question',
          agent: current()?.agent || 'claude',
          titleText: 'Ready to apply changes?',
          detailText: webSoundLabel(prefs('soundPreset', 'tahoe-trophy')) + ' · tap to jump or swipe up',
          voiceQuote: quote || '',
          elapsedSecs: 142
        });
      })
    ]));
    pane('Alert Sound', groups, 'sound-packs');
    if (!voiceCatalogCache) {
      fetchVoiceCatalog(false).then(list => {
        if (Array.isArray(list) && list.length && dialog.open && dialog.dataset.pane === 'sound-packs') {
          openSoundPackPicker();
        }
      });
    }
  };

  const openBannerStylePicker = () => {
    const curStyle = prefs('notifyStyle', 'liquid-trophy');
    const opts = [
      { id: 'liquid-trophy', label: 'Liquid Trophy', hint: 'Apple Glass + specular sheen & Codec wave' },
      { id: 'classic-apple', label: 'Classic Apple', hint: 'Quiet macOS / iOS Communication banner' },
      { id: 'compact-feed',  label: 'Kill-Feed',     hint: 'Slim single-row multi-agent ticker' }
    ];
    pane('Banner Style', [
      makeSheetGroup('Presentation', opts.map(o =>
        makeSheetRow(o.id === curStyle ? 'check' : 'bell', o.label, () => {
          save('notifyStyle', o.id);
          const hintEl = bannerStyleRow?.querySelector('.sheet-row-hint');
          if (hintEl) hintEl.textContent = o.label;
          openBannerStylePicker();
        }, { hint: o.hint, selected: o.id === curStyle })
      ))
    ], 'banner-style');
  };

  soundPackRow = makeSheetRow('bell', 'Sound & Voice Pack', openSoundPackPicker, { hint: webSoundLabel(prefs('soundPreset', 'tahoe-trophy')) });
  bannerStyleRow = makeSheetRow('bolt', 'Banner Style', openBannerStylePicker, { hint: notifyStyleLabel(prefs('notifyStyle', 'liquid-trophy')) });
  sections.push(makeSheetGroup(
    'Notifications',
    [
      makeSwitchRow('bell', 'Alert Banners', prefs('notifyBanner', true), on => save('notifyBanner', on)),
      bannerStyleRow,
      makeSwitchRow('bolt', 'Alert Sounds', webNotifySoundEnabled(), on => {
        save('notifySound', on);
        if (on) playWebSound('completed');
      }),
      soundPackRow,
      makeSwitchRow('bell', 'Vibrate When Ready', prefs('vibrate', false), on => {
        save('vibrate', on);
        if (on) navigator.vibrate?.(30);
      })
    ],
    'Apple Liquid Trophy banners paired with 397 real game & media voice packs (Warcraft III, Portal, Dota, HL2) or studio Web Audio.'
  ));

  // Only non-tab utilities live here — Files, Grid, and Access live in the Tab Bar / Sidebar.
  const toolRows = [];
  if (typeof openCommandPalette === 'function') {
    toolRows.push(makeSheetRow('search', 'Command Palette', () => { dialog.close(); openCommandPalette(); }, { hint: '⌘K' }));
  }
  if (panelMode) {
    toolRows.push(makeSheetRow('server', 'Switch Server', () => { dialog.close(); setDrawer(true); }, { hint: activeServer || 'local' }));
  }
  toolRows.push(makeSheetRow('bolt', 'Quick Prompts…', editSnippets));
  sections.push(makeSheetGroup('Tools', toolRows));

  if (inChatContext) {
    const s = current();
    const chatRows = [];
    if (s && !s.read_only) {
      chatRows.push(makeSheetRow('edit', 'Rename Chat', () => renameSessionModal(s)));
    }
    if (s?.can_share) {
      chatRows.push(makeSheetRow('eye', 'Visibility', () => {
        pane('Chat Visibility', [
          button('Personal Only', () => changeVisibility(s.id, false)),
          button('Shared with Team' + (s.share_read_only ? ' · Read-Only' : ''), () => changeVisibility(s.id, true))
        ], 'visibility');
      }, { hint: s.shared ? 'Team' : 'Personal' }));
    }
    if (active && term) {
      chatRows.push(makeSheetRow('copy', 'Copy Visible Screen', () => { copyText(bufferLines(term, true).join('\n')); dialog.close(); }, { chevron: false }));
    }
    if (s && !s.read_only) {
      chatRows.push(makeSheetRow('refresh', 'Redraw Screen', async () => { await api(target('redraw'), {}); dialog.close(); }, { chevron: false }));
      if (!s.shell && !s.exited) {
        chatRows.push(makeSheetRow('terminal', 'Drop to Shell', () => confirmAction('shell')));
      }
      chatRows.push(makeSheetRow('refresh', 'Restart Agent', () => confirmAction('restart')));
    }
    if (chatRows.length) {
      sections.push(makeSheetGroup('Current Chat', chatRows));
    }

    if (s && !s.read_only) {
      sections.push(makeSheetGroup('', [
        makeSheetRow('trash', 'Close Chat', () => confirmAction('close'), { danger: true, chevron: false })
      ]));
    }
  }

  pane(inChatContext ? 'Actions & Display' : 'Settings', sections, inChatContext ? 'settings' : 'hub-settings');
}

async function changeVisibility(id, shared) {
  await api(target('visibility', id), { shared });
  dialog.close();
  await refresh();
}
$('menu').onclick = () => settings();

// =====================================================================
// Initialization
// =====================================================================
async function init() {
  $('queue').onclick = showQueue;
  queueLabel();
  installGeometry();
  installControls();
  installComposer();

  if (typeof detectPanelMode === 'function') {
    await detectPanelMode();
  }

  try {
    catalog = await api('catalog');
  } catch (e) {
    if (!panelMode) throw e;
    catalog = { agents: [], hosts: {} };
    notice('Server ' + (activeServer || '') + ': ' + (e.message || 'unreachable'));
  }

  $('new-session').disabled = false;
  $('sb-new-session').disabled = false;
  if ($('tab-new')) $('tab-new').disabled = false;

  const owner = isOwner();
  $('nav-access').hidden = !owner && !panelMode;
  $('access-toggle').hidden = !owner && !panelMode;
  if ($('tab-access')) $('tab-access').hidden = !owner && !panelMode;

  try {
    await refresh();
  } catch (e) {
    if (!panelMode) throw e;
  }
  if (owner) {
    fetchGrants().catch(() => {});
    if (typeof fetchAccessRequests === 'function') fetchAccessRequests().catch(() => {});
  }

  awaitingSession = false;
  if (sessions.length) {
    select(sessions.find(s => s.id === prefs('last', ''))?.id || sessions[0].id);
  }
  renderChatsHub();
  syncMobileShell();

  document.addEventListener('keydown', e => {
    if (e.key === 'Escape') {
      if (drawerOpen) {
        setDrawer(false);
      } else if (!dialog.open && appMode === 'grid') {
        setMode('terminal');
      }
    } else if (e.key === ' ' && dialog.open && dialog.dataset.view === 'file-preview') {
      const tag = document.activeElement?.tagName;
      if (tag !== 'TEXTAREA' && tag !== 'INPUT') {
        e.preventDefault();
        dialog.close();
      }
    }
  });

  if (activeServer !== 'local-pc') connectEvents();
  if (typeof startHostStatsPolling === 'function') startHostStatsPolling();

  setInterval(() => {
    if (!document.hidden && !eventsConnected && activeServer !== 'local-pc') {
      refresh().catch(() => {});
      if (appMode === 'access' && isOwner()) fetchGrants().catch(() => {});
      if (isOwner() && typeof fetchAccessRequests === 'function') fetchAccessRequests().catch(() => {});
    }
  }, 4000);

  setInterval(() => {
    if (document.hidden) return;
    renderStatus();
    renderSidebar();
    renderChatsHub();
    if (appMode === 'grid') renderBoard();
  }, 15000);

  updateWake();
  navigator.serviceWorker?.register('sw.js').catch(() => {});
}

init().catch(e => {
  notice(e.message);
  net('Offline');
  setTimeout(() => location.reload(), 4000);
});
