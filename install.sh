#!/bin/sh
set -eu

install_mode="ask"
for arg in "$@"; do
    case "$arg" in
        --desktop) install_mode="both" ;;
        --desktop-only) install_mode="desktop" ;;
        --cli-only|--no-desktop) install_mode="cli" ;;
    esac
done

primary_release="${SRV_RELEASE_URL:-https://github.com/MiracleWeb3/srv/releases/latest/download}"
fallback_release="https://get.95.133.236.222.sslip.io"

umask 022
bin="$HOME/.local/bin"
dest="$bin/srv"
mkdir -p "$bin"

case "$(uname -s)" in
    Linux) os=linux ;;
    Darwin) os=darwin ;;
    *) printf 'srv: supported platforms are Linux and macOS.\n' >&2; exit 1 ;;
esac
case "$(uname -m)" in
    x86_64|amd64) arch=amd64 ;;
    arm64|aarch64) arch=arm64 ;;
    *) printf 'srv: supported architectures are x86-64 and ARM64.\n' >&2; exit 1 ;;
esac

asset="srv-$os-$arch"
desktop_asset=""
if [ "$os" = "linux" ] && [ "$arch" = "amd64" ]; then
    desktop_asset="srv-desktop-linux-amd64"
elif [ "$os" = "darwin" ] && [ "$arch" = "arm64" ]; then
    desktop_asset="srv-desktop-darwin-arm64"
fi

release="${primary_release%/}"
cli_installed=false
desktop_installed=false
icons_fetched=false
launch_desktop=false
restart_old_desktop=false
running_pids=""
receipt_shown=false
chosen_theme=""

icon_png_dir="$HOME/.local/share/icons/hicolor/512x512/apps"
icon_svg_dir="$HOME/.local/share/icons/hicolor/scalable/apps"
pixmap_dir="$HOME/.local/share/pixmaps"
app_dir="$HOME/.local/share/applications"

fetch() {
    curl -fsSL --proto '=https' --proto-redir '=https' --retry 2 "$@"
}

if command -v python3 >/dev/null 2>&1 && [ "${SRV_PLAIN:-0}" != "1" ]; then
    state_file="$(mktemp "${TMPDIR:-/tmp}/.srv-install-state.XXXXXXXX")"
    trap 'rm -f "$state_file"' EXIT HUP INT TERM

    SRV_PRIMARY="${primary_release%/}" \
    SRV_FALLBACK="${fallback_release%/}" \
    SRV_EXPLICIT="${SRV_RELEASE_URL:+1}" \
    SRV_INSTALL_MODE="$install_mode" \
    SRV_BIN="$bin" \
    SRV_CLI_ASSET="$asset" \
    SRV_DESKTOP_ASSET="$desktop_asset" \
    SRV_OS="$os" \
    SRV_ICON_PNG="$icon_png_dir/srv-desktop.png" \
    SRV_ICON_SVG="$icon_svg_dir/srv-desktop.svg" \
    SRV_STATE_FILE="$state_file" \
    SRV_NONINTERACTIVE="${SRV_NONINTERACTIVE:-0}" \
    python3 - <<'PY_SRV_INSTALLER'
import concurrent.futures
import errno
import getpass
import hashlib
import json
import math
import os
import random
import re
import select
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import termios
import threading
import time
import tty

PRIMARY = os.environ["SRV_PRIMARY"]
FALLBACK = os.environ["SRV_FALLBACK"]
EXPLICIT = bool(os.environ.get("SRV_EXPLICIT"))
INSTALL_MODE_ARG = os.environ.get("SRV_INSTALL_MODE", "ask")
BIN_DIR = os.environ["SRV_BIN"]
CLI_ASSET = os.environ["SRV_CLI_ASSET"]
DESKTOP_ASSET = os.environ.get("SRV_DESKTOP_ASSET", "")
OS_NAME = os.environ["SRV_OS"]
ICON_PNG = os.environ["SRV_ICON_PNG"]
ICON_SVG = os.environ["SRV_ICON_SVG"]
STATE_FILE = os.environ["SRV_STATE_FILE"]
NONINTERACTIVE = os.environ.get("SRV_NONINTERACTIVE") == "1"
NO_COLOR = bool(os.environ.get("NO_COLOR"))

CURL_BASE = ["curl", "-fsSL", "--proto", "=https", "--proto-redir", "=https"]
BLOCKS = " ▏▎▍▌▋▊▉█"
SPINNER = "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏"

GAME_CATEGORIES = [
    ("all", "Все"),
    ("arcade", "Аркада"),
    ("strategy", "Рогалики"),
    ("cards", "Карты"),
    ("tables", "Столы"),
    ("crypto", "Крипто"),
]

# (slug, category, glyph, color256, title, desc)
GAME_CHOICES = [
    # --- Аркада & Экшн (7) ---
    ("cyber-runner", "arcade", "◆", 51, "Cyber Runner", "TrueColor спринт, трамплины ▲, Fever-комбо · [Space]×2 [↓]"),
    ("geometry-dash", "arcade", "■", 226, "Geometry Dash", "Неоновый куб, 3D-платформы, орбы ◎, бит · [Space]"),
    ("katana-zero", "arcade", "»", 201, "Katana ZERO", "Катаны, отбивание пуль, Chronos-фильтр · [Space/↓]"),
    ("space-blaster", "arcade", "▲", 208, "Space Blaster", "Шутер, Нова-луч, апгрейды [W]/[S], Босс · [←/→ Space]"),
    ("vampire-shell", "arcade", "@", 141, "Vampire Shell", "Horde Survivor: молния, орбитали, Shockwave · [WASD Space]"),
    ("typerunner-kinetic", "arcade", "✦", 51, "Typerunner // Kinetic", "Ритм-буллетхелл Ikaruga: CYAN/CRIMSON полярность · [Space]"),
    ("sigkill-rootkit", "arcade", "#", 82, "SIGKILL // ROOTKIT", "Взлом сети: пайпы nice/dd под WATCHDOG и Cron · [←→ Space]"),
    # --- Рогалики & Стратегии (6) ---
    ("depth-000", "strategy", "≈", 44, "DEPTH://000", "Физический рогалик: метан, вода, взрывы и сонар · [WASD Space]"),
    ("cargo-and-rust", "strategy", "◈", 214, "Cargo & Rust", "Отсеки корабля, O2, вакуум-тушение и арбитраж · [←→ Space]"),
    ("chrono-diff", "strategy", "⌥", 87, "CHRONO-DIFF", "Git-петля времени: клоны-фантомы и CONFLICT · [WASD Space]"),
    ("bureau-of-ash", "strategy", "?", 220, "The Bureau of Ash", "Нуар-детектив: ломай алиби, пульс NPC 72→135 BPM · [Space]"),
    ("autowar-cell", "strategy", "◎", 118, "AUTOWAR // CELL", "Рой клеток: Фаланга, Вирус, Митоз на арене · [←→ Space]"),
    ("ashen-colony", "strategy", "▓", 208, "ASHEN_COLONY", "Теплокарта бункера -45°C, генератор и законы · [↑↓←→ Space]"),
    # --- Карты & Рогалик-Казино (8) ---
    ("blackjack", "cards", "♠", 220, "Blackjack 21", "6-колодный шуз, карты, Hi-Lo Count & Heat · [Space/↓/→]"),
    ("texas-holdem", "cards", "♥", 196, "Texas Hold'em NLH", "Техасский Холдем vs адаптивный AI Shark · [Space/↑/→/↓]"),
    ("baccarat", "cards", "♦", 214, "Baccarat Punto Banco", "Правила 3-й карты, Card Squeeze и табло Big Road · [Space]"),
    ("video-poker", "cards", "♣", 51, "Video Poker 9/6 JoB", "5 карт с HOLD, подсказка EV и Double-Up · [←→ ↑ Space]"),
    ("three-card-poker", "cards", "♠", 207, "Three Card Poker", "Q-High дилер, Straight > Flush, Pair Plus 40:1 · [Space/↓]"),
    ("seka-ochko", "cards", "♥", 203, "Сека / Очко 21", "36 карт, Золотое Очко (A+A=22) и Свара · [Space/↓/c]"),
    ("symbolic-debt", "cards", "▣", 226, "Symbolic Debt", "Слот-декбилдер 5×4: Ключ+Сундук, Кот+Молоко · [Space/←→]"),
    ("devils-ante", "cards", "★", 201, "Devil's Ante", "Рогалик-покер: Chips × Mult и комбо Джокеров · [←→ ↑ Space]"),
    # --- Столы & Кости (6) ---
    ("roulette", "tables", "◉", 196, "European Roulette", "Честное EU-колесо, La Partage 50% на 0, Voisins · [←→ Space]"),
    ("craps", "tables", "▪", 82, "Casino Craps", "Come-Out/Point, Pass Line и 0% HE Free Odds · [←→ ↑ Space]"),
    ("sic-bo", "tables", "▫", 214, "Sic Bo 3-Dice", "3 кости: Small/Big, Any Triple 30:1, Double · [←→ Space]"),
    ("crazy-tty", "tables", "✧", 201, "Crazy TTY Wheel", "Колесо 54 сектора + Top Slot 2x..25x и бонусы · [←→ Space]"),
    ("liars-dice", "tables", "◈", 51, "Liar's Dice (Perudo)", "Блеф на костях vs байесовский AI, Palifico · [↑↓←→ Space/c]"),
    ("farkle-zonk", "tables", "✦", 226, "Farkle // Zonk", "6 костей: комбо, Hot Dice и риск Zonk до 5000 · [Space/c]"),
    # --- Крипто & Тотализатор (10) ---
    ("crash-ascent", "crypto", "↗", 82, "Crash // Ascent", "Braille-ракета, Provably Fair HMAC-SHA256 · [Space] Out"),
    ("mines-depth", "crypto", "◈", 49, "Mines // Depth", "5×5 кристаллы/мины, живой множитель и шанс · [Space/c]"),
    ("tty-buckshot", "crypto", "✕", 196, "TTY Buckshot", "Русская рулетка vs AI Дилер + Лупа/Пиво/Пила · [←→ Space]"),
    ("degen-tick", "crypto", "▊", 46, "Degen Tick x1000", "Свечи Jump-Diffusion, x1000 LONG/SHORT, LIQ · [↑/↓ Space]"),
    ("plinko", "crypto", "●", 220, "Plinko Pyramid", "Provably Fair пирамида пинов, мульти-шары, 99% RTP · [Space]"),
    ("dice-limbo", "crypto", "%", 51, "Dice // Limbo Lab", "Roll Under + бэктестер Мартингейла 10K [c] · [←→ Space]"),
    ("tower-keno", "crypto", "▲", 118, "Tower Climb", "Башня этажей 3×1 ловушка, рост (3/2)^k · [←→ Space/c]"),
    ("turbo-roach", "crypto", "»", 208, "Turbo Roach Bets", "Pari-Mutuel бега 5 дорожек, лужи, живые кэфы · [↑↓ Space]"),
    ("tty-arena", "crypto", "✕", 201, "TTY Gladiator Arena", "Ставки на AI-гладиаторов с вигом и HP-барами · [←→ Space]"),
    ("scratch-tty", "crypto", "▓", 250, "Scratch TTY", "Скретч-карты 3×3: стирай фольгу, Match-3 джекпот · [Space/c]"),
    # --- Без игры ---
    ("none", "all", "─", 244, "Без игры", "Только быстрая многопоточная загрузка и прогресс"),
]

THEME_CHOICES = [
    ("dark-modern", 39, 236, "Dark Modern", "VS Code classic charcoal & azure"),
    ("deus-ex", 220, 235, "Deus Ex: HR", "Sarif obsidian & cyber-gold HUD"),
    ("katana-zero", 201, 51, "Katana ZERO", "New Mecca neo-noir cyan & magenta"),
    ("fallout-nv", 214, 130, "Fallout: New Vegas", "Mojave Pip-Boy 3000 warm amber"),
    ("black-mesa", 208, 237, "Half-Life: Black Mesa", "HEV Mark IV slate & lambda orange"),
    ("warm-obsidian", 180, 236, "Warm Obsidian", "Matte charcoal & sandstone, zero blue"),
    ("skip", 242, 238, "Не запускать сейчас", "Завершить установку и вернуться в терминал"),
]

ARCADE_THEMES = [
    {
        "key": "obsidian",
        "name": "OBSIDIAN GOLD",
        "bg": (12, 11, 10),
        "bg2": (18, 17, 15),
        "panel": (24, 22, 19),
        "border": (78, 70, 56),
        "text": (242, 237, 226),
        "muted": (146, 138, 122),
        "accent": (235, 184, 84),
        "accent2": (118, 206, 235),
        "good": (95, 212, 142),
        "warn": (245, 192, 72),
        "bad": (240, 89, 103),
        "gold": (250, 212, 104),
    },
    {
        "key": "cyber",
        "name": "NEON TOKYO",
        "bg": (7, 10, 22),
        "bg2": (12, 16, 34),
        "panel": (16, 22, 44),
        "border": (48, 86, 132),
        "text": (234, 246, 255),
        "muted": (124, 150, 186),
        "accent": (46, 242, 255),
        "accent2": (255, 62, 168),
        "good": (116, 255, 120),
        "warn": (255, 218, 74),
        "bad": (255, 68, 108),
        "gold": (255, 228, 96),
    },
    {
        "key": "velvet",
        "name": "MONTE CARLO",
        "bg": (6, 22, 17),
        "bg2": (10, 32, 24),
        "panel": (14, 42, 31),
        "border": (82, 118, 88),
        "text": (246, 241, 228),
        "muted": (146, 176, 154),
        "accent": (242, 203, 98),
        "accent2": (236, 74, 88),
        "good": (98, 226, 152),
        "warn": (245, 198, 82),
        "bad": (238, 78, 92),
        "gold": (255, 216, 108),
    },
    {
        "key": "blood",
        "name": "CRIMSON SYNTH",
        "bg": (17, 6, 12),
        "bg2": (26, 10, 19),
        "panel": (36, 14, 26),
        "border": (118, 44, 72),
        "text": (255, 237, 242),
        "muted": (178, 124, 142),
        "accent": (255, 52, 94),
        "accent2": (255, 152, 58),
        "good": (118, 236, 162),
        "warn": (255, 192, 68),
        "bad": (255, 62, 86),
        "gold": (255, 206, 92),
    },
    {
        "key": "crt",
        "name": "AMBER CRT",
        "bg": (11, 9, 4),
        "bg2": (18, 14, 6),
        "panel": (26, 20, 8),
        "border": (122, 84, 24),
        "text": (255, 232, 168),
        "muted": (178, 134, 62),
        "accent": (255, 179, 46),
        "accent2": (255, 228, 132),
        "good": (166, 236, 98),
        "warn": (255, 198, 62),
        "bad": (255, 92, 66),
        "gold": (255, 224, 118),
    },
    {
        "key": "arctic",
        "name": "POLAR NOIR",
        "bg": (6, 13, 23),
        "bg2": (10, 20, 34),
        "panel": (15, 28, 46),
        "border": (58, 96, 136),
        "text": (237, 247, 255),
        "muted": (132, 164, 196),
        "accent": (120, 228, 255),
        "accent2": (94, 242, 194),
        "good": (94, 242, 184),
        "warn": (255, 212, 98),
        "bad": (255, 107, 122),
        "gold": (250, 224, 128),
    },
]

GAME_DEFAULT_THEME = {
    "cyber-runner": "cyber",
    "geometry-dash": "cyber",
    "katana-zero": "blood",
    "space-blaster": "arctic",
    "vampire-shell": "blood",
    "typerunner-kinetic": "cyber",
    "sigkill-rootkit": "crt",
    "depth-000": "arctic",
    "cargo-and-rust": "crt",
    "chrono-diff": "cyber",
    "bureau-of-ash": "obsidian",
    "autowar-cell": "velvet",
    "ashen-colony": "arctic",
    "blackjack": "velvet",
    "texas-holdem": "velvet",
    "baccarat": "velvet",
    "video-poker": "obsidian",
    "three-card-poker": "velvet",
    "seka-ochko": "obsidian",
    "symbolic-debt": "obsidian",
    "devils-ante": "blood",
    "roulette": "velvet",
    "craps": "velvet",
    "sic-bo": "obsidian",
    "crazy-tty": "cyber",
    "liars-dice": "obsidian",
    "farkle-zonk": "crt",
    "crash-ascent": "cyber",
    "mines-depth": "arctic",
    "tty-buckshot": "blood",
    "degen-tick": "obsidian",
    "plinko": "cyber",
    "dice-limbo": "arctic",
    "tower-keno": "obsidian",
    "turbo-roach": "crt",
    "tty-arena": "blood",
    "scratch-tty": "obsidian",
}


def theme_by_key(key):
    for idx, t in enumerate(ARCADE_THEMES):
        if t["key"] == key:
            return idx, t
    return 0, ARCADE_THEMES[0]


def rgb_fg(c):
    return f"\x1b[38;2;{c[0]};{c[1]};{c[2]}m"


def rgb_bg(c):
    return f"\x1b[48;2;{c[0]};{c[1]};{c[2]}m"


def rgb_style(fg, bg, bold=False):
    b = "1;" if bold else ""
    return f"\x1b[{b}38;2;{fg[0]};{fg[1]};{fg[2]};48;2;{bg[0]};{bg[1]};{bg[2]}m"


def apply_game_theme(game, theme):
    if game is not None and hasattr(game, "set_theme"):
        try:
            game.set_theme(dict(theme))
        except Exception:
            pass

active_procs = set()
procs_lock = threading.Lock()
cancel_event = threading.Event()


def track_popen(cmd, **kwargs):
    p = subprocess.Popen(cmd, **kwargs)
    with procs_lock:
        if cancel_event.is_set():
            try:
                p.kill()
            except OSError:
                pass
        else:
            active_procs.add(p)
    return p


def untrack_proc(p):
    with procs_lock:
        active_procs.discard(p)


def kill_all_procs():
    cancel_event.set()
    with procs_lock:
        procs = list(active_procs)
    for p in procs:
        try:
            p.kill()
        except OSError:
            pass


class ArcadeSfx:
    """Zero-dependency synthesized retro arcade SFX engine with non-blocking playback."""

    def __init__(self, enabled=True):
        self.enabled = enabled
        self.player = self._detect_player()
        self.cache = {}
        self.last_play = 0.0

    @staticmethod
    def _detect_player():
        candidates = (
            [("afplay", [])] if OS_NAME == "darwin"
            else [("pw-play", []), ("paplay", []), ("aplay", ["-q"])]
        )
        for cmd, args in candidates:
            if shutil.which(cmd):
                return (cmd, args)
        return None

    @staticmethod
    def _synth(kind):
        sr = 22050
        # List of (start_s, dur_s, f0, f1, wave, vol)
        specs = {
            "select":  [(0.0, 0.055, 620.0, 820.0, "sin", 0.35)],
            "jump":    [(0.0, 0.095, 290.0, 680.0, "sq", 0.32)],
            "boost":   [(0.0, 0.07, 460.0, 740.0, "sin", 0.38), (0.05, 0.13, 740.0, 1180.0, "sin", 0.42)],
            "coin":    [(0.0, 0.065, 988.0, 988.0, "sin", 0.38), (0.055, 0.14, 1319.0, 1319.0, "sin", 0.42)],
            "slash":   [(0.0, 0.09, 1100.0, 260.0, "noise_mix", 0.40)],
            "deflect": [(0.0, 0.06, 1200.0, 1850.0, "sin", 0.46), (0.04, 0.12, 1600.0, 2200.0, "sin", 0.36)],
            "slowmo":  [(0.0, 0.22, 420.0, 130.0, "sin", 0.44)],
            "laser":   [(0.0, 0.07, 940.0, 320.0, "sq", 0.26)],
            "crash":   [(0.0, 0.20, 180.0, 55.0, "noise", 0.46)],
            "win":     [(0.0, 0.10, 523.25, 523.25, "sin", 0.40), (0.08, 0.11, 659.25, 659.25, "sin", 0.42), (0.16, 0.24, 783.99, 783.99, "sin", 0.46)],
        }.get(kind, [(0.0, 0.08, 520.0, 680.0, "sin", 0.35)])

        tot = max(s + d for s, d, _, _, _, _ in specs) + 0.01
        n = int(tot * sr)
        mix = [0.0] * n
        phase = 0.0
        for start, dur, f0, f1, wave, vol in specs:
            i0 = int(start * sr)
            ln = max(1, int(dur * sr))
            for i in range(ln):
                idx = i0 + i
                if idx >= n:
                    break
                p = i / ln
                freq = f0 + (f1 - f0) * p
                phase += 2.0 * math.pi * freq / sr
                env = min(1.0, i / max(1.0, 0.004 * sr)) * math.exp(-3.8 * p)
                if wave == "sq":
                    val = 0.6 if math.sin(phase) >= 0 else -0.6
                elif wave == "noise":
                    val = random.uniform(-1.0, 1.0) * 0.75 + 0.25 * math.sin(phase)
                elif wave == "noise_mix":
                    val = random.uniform(-0.55, 0.55) + 0.45 * math.sin(phase)
                else:
                    val = math.sin(phase) + 0.22 * math.sin(2.0 * phase)
                mix[idx] += val * env * vol

        pcm = bytearray()
        for s in mix:
            v = int(max(-0.96, min(0.96, s)) * 32767)
            pcm += struct.pack("<h", v)
        hdr = struct.pack(
            "<4sI4s4sIHHIIHH4sI",
            b"RIFF", 36 + len(pcm), b"WAVE", b"fmt ", 16, 1, 1,
            sr, sr * 2, 2, 16, b"data", len(pcm),
        )
        return bytes(hdr) + bytes(pcm)

    def _path(self, kind):
        if kind in self.cache:
            return self.cache[kind]
        path = os.path.join(tempfile.gettempdir(), f"srv-gsfx-{kind}-v1.wav")
        if not os.path.isfile(path):
            try:
                tmp = f"{path}.{os.getpid()}.tmp"
                with open(tmp, "wb") as f:
                    f.write(self._synth(kind))
                os.replace(tmp, path)
            except OSError:
                self.cache[kind] = None
                return None
        self.cache[kind] = path
        return path

    def play(self, kind):
        if not self.enabled or not self.player:
            return
        now = time.monotonic()
        if kind not in ("win", "crash", "deflect") and (now - self.last_play) < 0.045:
            return
        self.last_play = now
        wav = self._path(kind)
        if not wav:
            return
        cmd, args = self.player
        try:
            subprocess.Popen(
                [cmd] + args + [wav],
                stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
        except OSError:
            self.player = None


def curl_text(url, timeout=6):
    p = track_popen(
        CURL_BASE + ["--connect-timeout", "3", "--max-time", str(timeout), url],
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
    )
    try:
        out, _ = p.communicate(timeout=timeout + 2)
        return out.decode("utf-8", "replace") if p.returncode == 0 else None
    except Exception:
        try:
            p.kill()
        except OSError:
            pass
        return None
    finally:
        untrack_proc(p)


def parse_semver(v):
    if not v:
        return (0, 0, 0)
    m = re.search(r"(\d+)\.(\d+)\.(\d+)", str(v))
    return (int(m.group(1)), int(m.group(2)), int(m.group(3))) if m else (0, 0, 0)


def parse_sums_text(text):
    sums = {}
    if not text:
        return sums
    for line in text.splitlines():
        parts = line.strip().split()
        if len(parts) >= 2 and re.fullmatch(r"[0-9a-fA-F]{64}", parts[0]):
            sums[parts[1].lstrip("*")] = parts[0].lower()
    return sums


def fetch_host_manifest(base_url, label):
    t0 = time.monotonic()
    raw = curl_text(f"{base_url}/latest.json", timeout=6)
    if raw:
        try:
            data = json.loads(raw)
            assets = {}
            for name, meta in (data.get("assets") or {}).items():
                digest = str(meta.get("sha256", "")).lower()
                if re.fullmatch(r"[0-9a-f]{64}", digest):
                    assets[name] = {
                        "sha256": digest,
                        "size": int(meta.get("size") or 0),
                    }
            if CLI_ASSET in assets or (DESKTOP_ASSET and DESKTOP_ASSET in assets):
                return {
                    "base": base_url,
                    "label": label,
                    "version": str(data.get("version") or "").lstrip("v"),
                    "assets": assets,
                    "latency": time.monotonic() - t0,
                }
        except Exception:
            pass

    sums = parse_sums_text(curl_text(f"{base_url}/SHA256SUMS", timeout=6))
    if CLI_ASSET not in sums:
        return None
    assets = {k: {"sha256": v, "size": 0} for k, v in sums.items()}
    if DESKTOP_ASSET:
        d_sums = parse_sums_text(curl_text(f"{base_url}/{DESKTOP_ASSET}.sha256", timeout=5))
        if DESKTOP_ASSET in d_sums:
            assets[DESKTOP_ASSET] = {"sha256": d_sums[DESKTOP_ASSET], "size": 0}
    return {
        "base": base_url,
        "label": label,
        "version": "",
        "assets": assets,
        "latency": time.monotonic() - t0,
    }


def race_manifests():
    candidates = [(PRIMARY, "Custom" if EXPLICIT else "GitHub")]
    if not EXPLICIT and FALLBACK and FALLBACK != PRIMARY:
        candidates.append((FALLBACK, "Fast Mirror"))
    if len(candidates) == 1:
        return fetch_host_manifest(*candidates[0]), None

    results = []
    ev = threading.Event()
    lock = threading.Lock()

    def worker(url, lbl):
        r = fetch_host_manifest(url, lbl)
        if r:
            with lock:
                results.append(r)
            ev.set()

    threads = [threading.Thread(target=worker, args=c, daemon=True) for c in candidates]
    for t in threads:
        t.start()
    ev.wait(timeout=7.0)
    if results:
        deadline = time.monotonic() + 0.9
        while time.monotonic() < deadline and any(t.is_alive() for t in threads):
            time.sleep(0.04)

    with lock:
        found = list(results)
    if not found:
        return None, None
    found.sort(key=lambda r: (parse_semver(r["version"]), -r["latency"]), reverse=True)
    primary = found[0]
    alt = found[1] if len(found) > 1 and parse_semver(found[1]["version"]) == parse_semver(primary["version"]) else None
    return primary, alt


def probe_range_target(url):
    p = track_popen(
        CURL_BASE + ["-I", "--connect-timeout", "4", "--max-time", "6", "-w", "\n__EFF__%{url_effective}\n", url],
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
    )
    try:
        out, _ = p.communicate(timeout=8)
        if p.returncode != 0:
            return url, 0, False
        eff, size, can_range = url, 0, False
        for line in out.decode("utf-8", "replace").splitlines():
            if line.startswith("__EFF__"):
                eff = line[7:].strip() or url
            else:
                low = line.lower()
                if low.startswith("accept-ranges:") and "bytes" in low:
                    can_range = True
                elif low.startswith("content-length:"):
                    try:
                        val = int(low.split(":", 1)[1].strip())
                        if val > 0:
                            size = val
                    except ValueError:
                        pass
        return eff, size, can_range
    except Exception:
        try:
            p.kill()
        except OSError:
            pass
        return url, 0, False
    finally:
        untrack_proc(p)


_GAME_CLASS_CACHE = {}


def load_selected_game_module(slug, manifest, alt_manifest, width, height, sfx):
    """Fetches ONLY the chosen game module on demand, verifies SHA-256, and caches its class."""
    if slug == "none" or not manifest:
        return None
    cached_cls = _GAME_CLASS_CACHE.get(slug)
    if cached_cls is not None:
        try:
            return cached_cls(width, height, sfx)
        except Exception:
            pass
    asset_name = f"game-{slug}.py"
    expected = (manifest.get("assets") or {}).get(asset_name, {}).get("sha256", "")
    bases = [manifest["base"]] + ([alt_manifest["base"]] if alt_manifest and alt_manifest["base"] != manifest["base"] else [])

    for base in bases:
        if cancel_event.is_set():
            return None
        exp = expected
        if not exp:
            s_txt = curl_text(f"{base}/{asset_name}.sha256", timeout=4)
            exp = parse_sums_text(s_txt).get(asset_name, "")
        if not re.fullmatch(r"[0-9a-f]{64}", exp or ""):
            continue
        code = curl_text(f"{base}/{asset_name}", timeout=5)
        if not code:
            continue
        actual = hashlib.sha256(code.encode("utf-8")).hexdigest().lower()
        if actual != exp:
            continue
        ns = {}
        try:
            exec(compile(code, asset_name, "exec"), ns)
            cls = ns.get("Game")
            if cls is not None:
                _GAME_CLASS_CACHE[slug] = cls
                return cls(width, height, sfx)
        except Exception:
            return None
    return None


class AssetProgress:
    def __init__(self, key, label, asset, dest, sha256, size, streams):
        self.key = key
        self.label = label
        self.asset = asset
        self.dest = dest
        self.sha256 = sha256
        self.total = size
        self.streams = streams
        self.parts = []
        self.verified = False
        self.failed = False
        self.error = ""
        self.status = "queued"
        self.final_bytes = 0
        self.lock = threading.Lock()

    def current_bytes(self):
        with self.lock:
            if self.verified:
                return self.total or self.final_bytes
            parts = list(self.parts)
        got = 0
        for fp in parts:
            try:
                got += os.path.getsize(fp)
            except OSError:
                pass
        return min(got, self.total) if self.total else got


def run_curl_file(url, out_path, byte_range=None):
    cmd = CURL_BASE + [
        "--connect-timeout", "8",
        "--speed-limit", "8192",
        "--speed-time", "12",
        "--retry", "2",
        "--retry-delay", "1",
    ]
    if byte_range is not None:
        cmd += ["-r", f"{byte_range[0]}-{byte_range[1]}"]
    cmd += ["-o", out_path, url]
    p = track_popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        return p.wait() == 0
    finally:
        untrack_proc(p)


def download_one_asset(item, base_url, alt_url, workdir):
    bases = [base_url] + ([alt_url] if alt_url and alt_url != base_url else [])
    last_err = "download failed"

    for host_idx, base in enumerate(bases):
        if cancel_event.is_set():
            return False
        url = f"{base}/{item.asset}"
        item.status = "downloading"
        eff_url, head_size, can_range = probe_range_target(url)
        size = item.total or head_size
        if size and not item.total:
            item.total = size

        ok = False
        part_paths = []
        use_streams = item.streams if (can_range and size >= 4 * 1024 * 1024) else 1

        if use_streams > 1:
            chunk = math.ceil(size / use_streams)
            ranges = []
            for i in range(use_streams):
                start = i * chunk
                if start >= size:
                    break
                end = min(size - 1, start + chunk - 1)
                part_p = os.path.join(workdir, f"{item.key}.{host_idx}.part{i}")
                ranges.append((start, end, part_p))
                part_paths.append(part_p)
            with item.lock:
                item.parts = list(part_paths)

            with concurrent.futures.ThreadPoolExecutor(max_workers=len(ranges)) as pool:
                futs = [(s, e, p, pool.submit(run_curl_file, eff_url, p, (s, e))) for (s, e, p) in ranges]
                ok = True
                for s, e, p, f in futs:
                    if not f.result():
                        ok = False
                    else:
                        try:
                            if os.path.getsize(p) != (e - s + 1):
                                ok = False
                        except OSError:
                            ok = False

        if not ok and not cancel_event.is_set():
            for p in part_paths:
                try:
                    os.remove(p)
                except OSError:
                    pass
            single_p = os.path.join(workdir, f"{item.key}.{host_idx}.full")
            part_paths = [single_p]
            with item.lock:
                item.parts = [single_p]
            ok = run_curl_file(url, single_p)

        if not ok:
            last_err = f"failed downloading {item.asset} from {base}"
            for p in part_paths:
                try:
                    os.remove(p)
                except OSError:
                    pass
            continue

        item.status = "verifying"
        fd, tmp_dest = tempfile.mkstemp(prefix=".srv-dl.", dir=os.path.dirname(item.dest))
        h = hashlib.sha256()
        written = 0
        try:
            with os.fdopen(fd, "wb") as out_f:
                for p in part_paths:
                    with open(p, "rb") as in_f:
                        while True:
                            buf = in_f.read(1024 * 1024)
                            if not buf:
                                break
                            h.update(buf)
                            out_f.write(buf)
                            written += len(buf)
            if h.hexdigest().lower() != item.sha256:
                try:
                    os.remove(tmp_dest)
                except OSError:
                    pass
                last_err = f"SHA-256 mismatch for {item.asset}"
                continue
            os.chmod(tmp_dest, 0o755)
            os.replace(tmp_dest, item.dest)
            with item.lock:
                item.final_bytes = written
                if not item.total:
                    item.total = written
                item.verified = True
                item.status = "done"
            return True
        except Exception as exc:
            try:
                os.remove(tmp_dest)
            except OSError:
                pass
            last_err = str(exc)
        finally:
            for p in part_paths:
                try:
                    os.remove(p)
                except OSError:
                    pass

    item.failed = True
    item.error = last_err
    item.status = "error"
    return False


def save_desktop_theme(theme_key):
    xdg = os.environ.get("XDG_CONFIG_HOME", "").strip()
    cfg_dir = os.path.join(xdg, "srv") if xdg else os.path.join(os.path.expanduser("~"), ".config", "srv")
    os.makedirs(cfg_dir, exist_ok=True)
    path = os.path.join(cfg_dir, "desktop.json")
    data = {}
    if os.path.isfile(path):
        try:
            with open(path, "r", encoding="utf-8") as f:
                loaded = json.load(f)
                if isinstance(loaded, dict):
                    data = loaded
        except Exception:
            data = {}
    data["theme"] = theme_key
    tmp = f"{path}.{os.getpid()}.tmp"
    with open(tmp, "w", encoding="utf-8") as f:
        json.dump(data, f, indent=2)
        f.write("\n")
    os.replace(tmp, path)


def colorize(text, code, use_color, bold=False):
    if not use_color or code is None:
        return text
    prefix = f"\x1b[1;38;5;{code}m" if bold else f"\x1b[38;5;{code}m"
    return f"{prefix}{text}\x1b[0m"


def fmt_mb(n):
    return f"{n / (1024 * 1024):.1f}"


def detect_running_desktop_pids():
    """Returns PIDs of any currently running srv-desktop processes (for clean restart offer)."""
    my_pid = os.getpid()
    pids = []
    try:
        out = subprocess.check_output(["pgrep", "-x", "srv-desktop"], stderr=subprocess.DEVNULL, timeout=2)
        for tok in out.decode("utf-8", "replace").split():
            if tok.isdigit() and int(tok) != my_pid:
                pids.append(int(tok))
    except Exception:
        pass
    return pids


def fmt_bar(frac, width, use_color, done=False, pulse_phase=0):
    if frac < 0:
        s = "".join("━" if (i - pulse_phase) % width < 4 else "─" for i in range(width))
        return f"\x1b[38;5;44m{s}\x1b[0m" if use_color else s
    frac = max(0.0, min(1.0, frac))
    units = frac * width
    full = int(units)
    rem = units - full
    if full >= width:
        filled, empty = "━" * width, ""
    else:
        tip = "╸" if rem >= 0.35 else ""
        filled = ("━" * full) + tip
        empty = "─" * (width - len(filled))
    if not use_color:
        return filled + empty
    if done:
        return f"\x1b[38;5;42m{filled}\x1b[38;5;238m{empty}\x1b[0m"
    grad = [38, 39, 44, 43, 79, 42]
    parts, cur = [], None
    for idx, ch in enumerate(filled):
        c = grad[min(len(grad) - 1, int((idx / max(1, width - 1)) * len(grad)))]
        if c != cur:
            parts.append(f"\x1b[38;5;{c}m")
            cur = c
        parts.append(ch)
    if empty:
        parts.append(f"\x1b[38;5;238m{empty}")
    parts.append("\x1b[0m")
    return "".join(parts)


def pad_box_line(styled, vis_len, inner_w, use_color, b_col=240):
    pad = max(0, inner_w - vis_len)
    b = f"\x1b[38;5;{b_col}m│\x1b[0m" if use_color else "│"
    return f"{b} {styled}{' ' * pad} {b}"


def build_box_frame(title_plain, body_rows, box_w, use_color, b_col=240, title_col=51):
    if len(title_plain) > box_w - 4:
        title_plain = title_plain[: box_w - 5] + " "
    dash_r = max(1, box_w - 3 - len(title_plain))
    if use_color:
        top = f"\x1b[38;5;{b_col}m╭─\x1b[1;38;5;{title_col}m{title_plain}\x1b[0;38;5;{b_col}m{'─' * dash_r}╮\x1b[0m"
        bot = f"\x1b[38;5;{b_col}m╰{'─' * (box_w - 2)}╯\x1b[0m"
    else:
        top = f"╭─{title_plain}{'─' * dash_r}╮"
        bot = f"╰{'─' * (box_w - 2)}╯"
    return [top] + body_rows + [bot]


def main():
    tty_fd = None
    orig_termios = None
    use_tui = False

    if not NONINTERACTIVE:
        try:
            fd = os.open("/dev/tty", os.O_RDWR | os.O_NONBLOCK)
            if os.isatty(fd):
                tty_fd = fd
                use_tui = True
            else:
                os.close(fd)
        except OSError:
            pass

    try:
        ts = os.get_terminal_size(tty_fd) if use_tui else os.terminal_size((80, 24))
        cols, rows_term = ts.columns, ts.lines
    except OSError:
        cols, rows_term = 80, 24
    if cols < 52:
        use_tui = False
        if tty_fd is not None:
            os.close(tty_fd)
            tty_fd = None

    use_color = use_tui and not NO_COLOR
    # Full-screen arcade viewport: uses 100% of terminal width & height!
    # Wizard/receipt dialogs stay cleanly centered inside the terminal.
    def compute_layout(c, r):
        c = max(52, c)
        r = max(16, r)
        bw = min(max(60, c - 2), 108)
        iw = bw - 4
        gw = c
        gh = max(10, r - 4)  # 1 top bar + game_h + 1 controls bar + 2 bottom download strip
        return bw, iw, gw, gh

    box_w, inner_w, game_w, game_h = compute_layout(cols, rows_term)
    resized_flag = [False]

    def on_winch(_signum, _frame):
        resized_flag[0] = True

    if hasattr(signal, "SIGWINCH"):
        signal.signal(signal.SIGWINCH, on_winch)

    try:
        username = getpass.getuser() or os.environ.get("USER") or "user"
    except Exception:
        username = os.environ.get("USER") or "user"

    # Kick off fast Mirror vs GitHub manifest probe immediately in background!
    probe_state = {"done": False, "primary": None, "alt": None}
    probe_ev = threading.Event()

    def probe_worker():
        p, a = race_manifests()
        probe_state["primary"] = p
        probe_state["alt"] = a
        probe_state["done"] = True
        probe_ev.set()

    threading.Thread(target=probe_worker, daemon=True).start()

    interrupted = [False]

    def on_signal(_signum, _frame):
        interrupted[0] = True
        kill_all_procs()

    signal.signal(signal.SIGINT, on_signal)
    signal.signal(signal.SIGTERM, on_signal)

    def write_tty(data):
        if tty_fd is None:
            return
        raw = data.encode("utf-8")
        view = memoryview(raw)
        sent = 0
        while sent < len(raw):
            try:
                sent += os.write(tty_fd, view[sent:])
            except BlockingIOError:
                select.select([], [tty_fd], [], 0.05)
            except OSError:
                break

    drawn_lines = [0]
    in_alt_screen = [False]
    prev_frame_lines = []

    def invalidate_screen():
        prev_frame_lines.clear()

    def enter_alt_screen():
        if use_tui and not in_alt_screen[0]:
            in_alt_screen[0] = True
            prev_frame_lines.clear()
            write_tty("\x1b[?1049h\x1b[2J\x1b[H\x1b[?25l")
            drawn_lines[0] = 0

    def leave_alt_screen():
        if use_tui and in_alt_screen[0]:
            in_alt_screen[0] = False
            prev_frame_lines.clear()
            write_tty("\x1b[0m\x1b[?1049l")
            drawn_lines[0] = 0

    def flush_lines(lines):
        """Synchronized differential row renderer: sends only changed rows on alt-screen."""
        buf = ["\x1b[?2026h"]
        if in_alt_screen[0]:
            prev_n = len(prev_frame_lines)
            cur_n = len(lines)
            any_diff = False
            for idx, ln in enumerate(lines):
                if idx >= prev_n or prev_frame_lines[idx] != ln:
                    buf.append(f"\x1b[{idx + 1};1H{ln}\x1b[0m\x1b[K")
                    any_diff = True
            if cur_n < prev_n:
                for idx in range(cur_n, prev_n):
                    buf.append(f"\x1b[{idx + 1};1H\x1b[0m\x1b[K")
                any_diff = True
            if not any_diff:
                return
            prev_frame_lines[:] = lines
        else:
            if drawn_lines[0] > 0:
                buf.append(f"\x1b[{drawn_lines[0]}A\r")
            for ln in lines:
                buf.append(ln + "\x1b[0m\x1b[K\n")
            if len(lines) < drawn_lines[0]:
                extra = drawn_lines[0] - len(lines)
                for _ in range(extra):
                    buf.append("\x1b[K\n")
                buf.append(f"\x1b[{extra}A")
        buf.append("\x1b[?2026l")
        write_tty("".join(buf))
        drawn_lines[0] = len(lines)

    sfx = ArcadeSfx(enabled=use_tui)
    key_buf = [b""]

    def _read_nonblock():
        got = False
        while True:
            try:
                chunk = os.read(tty_fd, 512)
                if not chunk:
                    break
                key_buf[0] += chunk
                got = True
                if len(chunk) < 512:
                    break
            except OSError as e:
                if e.errno in (errno.EAGAIN, errno.EWOULDBLOCK):
                    break
                break
        return got

    def _parse_key_buf():
        events = []
        buf = key_buf[0]
        while buf:
            b0 = buf[0:1]
            if b0 == b"\x03":
                interrupted[0] = True
                kill_all_procs()
                buf = buf[1:]
            elif b0 == b"\x07":  # Ctrl+G -> finish arcade & proceed to install
                events.append("finish")
                buf = buf[1:]
            elif b0 == b"\x1b":
                if len(buf) == 1:
                    # Brief 12ms peek so split CSI/SS3 sequences never register as bare Esc
                    r2, _, _ = select.select([tty_fd], [], [], 0.012)
                    if r2:
                        try:
                            more = os.read(tty_fd, 64)
                            if more:
                                buf += more
                                continue
                        except OSError:
                            pass
                    events.append("esc")
                    buf = b""
                elif buf[1:2] == b"[":
                    # Parse full CSI sequence: \x1b [ <params> <final byte 0x40..0x7E>
                    end_i = 2
                    while end_i < len(buf) and not (0x40 <= buf[end_i] <= 0x7E):
                        end_i += 1
                    if end_i >= len(buf):
                        if len(buf) < 16:
                            break
                        buf = buf[1:]
                        continue
                    seq = buf[: end_i + 1]
                    buf = buf[end_i + 1 :]
                    if seq in (b"\x1b[A", b"\x1b[1A"):
                        events.append("up")
                    elif seq in (b"\x1b[B", b"\x1b[1B"):
                        events.append("down")
                    elif seq in (b"\x1b[C", b"\x1b[1C"):
                        events.append("right")
                    elif seq in (b"\x1b[D", b"\x1b[1D"):
                        events.append("left")
                    elif seq in (b"\x1b[5~",):
                        events.append("pgup")
                    elif seq in (b"\x1b[6~",):
                        events.append("pgdn")
                    elif seq in (b"\x1b[11~",):
                        events.append("help")
                    elif seq in (b"\x1b[12~",):
                        events.append("finish")
                elif buf[1:2] == b"O":
                    if len(buf) < 3:
                        break
                    seq = buf[:3]
                    buf = buf[3:]
                    if seq == b"\x1bOA":
                        events.append("up")
                    elif seq == b"\x1bOB":
                        events.append("down")
                    elif seq == b"\x1bOC":
                        events.append("right")
                    elif seq == b"\x1bOD":
                        events.append("left")
                    elif seq == b"\x1bOP":  # F1
                        events.append("help")
                    elif seq == b"\x1bOQ":  # F2
                        events.append("finish")
                else:
                    events.append("esc")
                    buf = buf[1:]
            else:
                buf = buf[1:]
                if b0 in (b"\r", b"\n"):
                    events.append("enter")
                elif b0 == b"\t":
                    events.append("tab")
                elif b0 == b" ":
                    events.append("space")
                elif b0 in (b"w", b"W", b"k", b"K"):
                    events.append("up")
                elif b0 in (b"s", b"S", b"j", b"J"):
                    events.append("down")
                elif b0 in (b"a", b"A", b"h", b"H"):
                    events.append("left")
                elif b0 in (b"d", b"D", b"l", b"L"):
                    events.append("right")
                elif b0 in (b"z", b"Z", b"e", b"E", b"f", b"F"):
                    events.append("action")
                elif b0 in (b"x", b"X", b"c", b"C"):
                    events.append("slow")
                elif b0 in (b"r", b"R"):
                    events.append("restart")
                elif b0 in (b"t", b"T"):
                    events.append("theme")
                elif b0 == b"?":
                    events.append("help")
                elif b0 in (b"g", b"G"):
                    events.append("games")
                elif b0 in (b"m", b"M"):
                    events.append("mute")
                elif b0 in (b"q", b"Q"):
                    events.append("q")
                elif b"0" <= b0 <= b"9":
                    events.append(b0.decode("ascii"))
        key_buf[0] = buf
        return events

    def poll_events(wait_s):
        if wait_s > 0.0 and not key_buf[0]:
            try:
                r, _, _ = select.select([tty_fd], [], [], wait_s)
                if not r:
                    return []
            except (InterruptedError, OSError):
                return []
        _read_nonblock()
        return _parse_key_buf()

    def run_menu(title_fn, subtitle_lines, items, footer_fn, default_idx=0):
        """Interactive arrow-key selector inside the unified Unicode TUI box."""
        sel = default_idx
        while not interrupted[0]:
            rows = []
            rows.append(pad_box_line("", 0, inner_w, use_color))
            for txt, col, is_bold in subtitle_lines:
                t = txt[:inner_w]
                rows.append(pad_box_line(colorize(t, col, use_color, bold=is_bold), len(t), inner_w, use_color))
            rows.append(pad_box_line("", 0, inner_w, use_color))
            for idx, (glyph, g_col, name, desc) in enumerate(items):
                active = idx == sel
                ptr = "▸ " if active else "  "
                name_pad = f"{name:<21s}"
                max_desc = max(0, inner_w - (2 + len(glyph) + 1 + len(name_pad) + 2))
                d_txt = desc[:max_desc]
                plain_len = 2 + len(glyph) + 1 + len(name_pad) + 2 + len(d_txt)
                if active:
                    styled = (
                        colorize(ptr, 51, use_color, bold=True)
                        + colorize(glyph, g_col, use_color, bold=True) + " "
                        + colorize(name_pad, 231, use_color, bold=True) + "  "
                        + colorize(d_txt, 250, use_color)
                    )
                else:
                    styled = (
                        colorize(ptr, 240, use_color)
                        + colorize(glyph, g_col, use_color) + " "
                        + colorize(name_pad, 248, use_color) + "  "
                        + colorize(d_txt, 242, use_color)
                    )
                rows.append(pad_box_line(styled, plain_len, inner_w, use_color))
            rows.append(pad_box_line("", 0, inner_w, use_color))
            foot = footer_fn()[:inner_w]
            rows.append(pad_box_line(colorize(foot, 244, use_color), len(foot), inner_w, use_color))
            flush_lines(build_box_frame(title_fn(), rows, box_w, use_color, b_col=240, title_col=51))

            for ev in poll_events(0.08):
                if ev == "up":
                    sel = (sel - 1) % len(items)
                    sfx.play("select")
                elif ev == "down":
                    sel = (sel + 1) % len(items)
                    sfx.play("select")
                elif ev == "mute":
                    sfx.enabled = not sfx.enabled
                elif ev in ("enter", "space"):
                    sfx.play("coin")
                    return sel
                elif ev == "esc":
                    return len(items) - 1
        return None

    # Default selections (used directly for non-TTY / explicit CLI flags)
    want_cli = INSTALL_MODE_ARG in ("both", "cli", "ask")
    want_desktop = bool(DESKTOP_ASSET) and INSTALL_MODE_ARG in ("both", "desktop", "ask")
    chosen_game = "none"
    chosen_theme = ""
    launch_desktop = False
    restart_old_desktop = False
    running_desktop_pids = detect_running_desktop_pids() if want_desktop else []

    dl_state = {
        "phase": "probing",
        "host_label": "probing...",
        "version": "",
        "release_base": PRIMARY,
        "items": [],
        "done": False,
        "done_at": 0.0,
        "fatal": "",
        "cli_installed": False,
        "desktop_installed": False,
        "icons_fetched": False,
        "streams": 0,
        "game_obj": None,
        "game_loaded": False,
        "loading_slug": "",
    }
    dl_lock = threading.Lock()

    try:
        if use_tui:
            orig_termios = termios.tcgetattr(tty_fd)
            tty.setcbreak(tty_fd)
            enter_alt_screen()

            # --- WIZARD STEP 1: Greeting + Target Selection ---
            if INSTALL_MODE_ARG == "ask" and DESKTOP_ASSET:
                target_items = [
                    ("●", 51, "Desktop + CLI", "Нативное GPU-приложение SRV + консольный srv"),
                    ("◈", 82, "Только Desktop", "Только нативное GPU-приложение srv-desktop"),
                    ("▸", 220, "Только CLI", "Только консольный клиент / сервер srv"),
                ]
                ver_title = lambda: (
                    f" SRV Installer · v{probe_state['primary']['version']} "
                    if probe_state["primary"] and probe_state["primary"].get("version")
                    else " SRV Installer "
                )
                pick = run_menu(
                    ver_title,
                    [
                        (f"  Привет, {username}! Тебя приветствует установщик SRV.", 231, True),
                        ("  Выбери, что нужно установить:", 248, False),
                    ],
                    target_items,
                    lambda: "  [↑/↓] выбор · [Enter] далее · [Ctrl+C] выход",
                    default_idx=0,
                )
                if interrupted[0] or pick is None:
                    sys.exit(130)
                if pick == 0:
                    want_cli, want_desktop = True, True
                elif pick == 1:
                    want_cli, want_desktop = False, True
                else:
                    want_cli, want_desktop = True, False

            def refresh_term_size():
                nonlocal cols, rows_term, box_w, inner_w, game_w, game_h
                if not resized_flag[0]:
                    return False
                resized_flag[0] = False
                try:
                    ts2 = os.get_terminal_size(tty_fd)
                    nc, nr = ts2.columns, ts2.lines
                except OSError:
                    return False
                if nc == cols and nr == rows_term:
                    return False
                cols, rows_term = nc, nr
                box_w, inner_w, game_w, game_h = compute_layout(cols, rows_term)
                invalidate_screen()
                write_tty("\x1b[2J\x1b[H")
                return True

            arcade_theme_idx = [0]

            def cur_theme():
                return ARCADE_THEMES[arcade_theme_idx[0]]

            def select_default_theme_for(slug):
                tkey = GAME_DEFAULT_THEME.get(slug, "obsidian")
                idx, th = theme_by_key(tkey)
                arcade_theme_idx[0] = idx
                return th

            def _fit_bar(left_txt, right_txt, width, fg_l, fg_r, bg, bold_l=False, bold_r=False):
                if len(left_txt) + len(right_txt) + 2 > width:
                    left_txt = left_txt[: max(0, width - len(right_txt) - 2)]
                gap = max(1, width - len(left_txt) - len(right_txt))
                if not use_color:
                    return (left_txt + (" " * gap) + right_txt)[:width]
                return (
                    rgb_style(fg_l, bg, bold_l) + left_txt
                    + rgb_style(fg_r, bg, False) + (" " * gap)
                    + rgb_style(fg_r, bg, bold_r) + right_txt
                    + "\x1b[0m"
                )

            def render_picker_screen(cat_idx, sel, scroll, active_slug, is_live_swap, dl_banner_txt=""):
                """Full-screen responsive 2-column Arcade Game Browser."""
                th = cur_theme()
                bg, bg2, panel, border = th["bg"], th["bg2"], th["panel"], th["border"]
                txt, muted, acc, acc2, gold, good = th["text"], th["muted"], th["accent"], th["accent2"], th["gold"], th["good"]
                cat_key = GAME_CATEGORIES[cat_idx][0]
                filtered = [
                    g for g in GAME_CHOICES
                    if cat_key == "all" or g[1] == cat_key or g[0] == "none"
                ]
                total_n = len(filtered)
                if sel >= total_n:
                    sel = 0
                # Reserve 1 top bar, 1 cat tab bar, 1 sep, 1 bottom help bar, +1 live dl bar if swap
                extra_bot = 2 if is_live_swap else 1
                win_h = max(6, rows_term - 3 - extra_bot)
                if sel < scroll:
                    scroll = sel
                elif sel >= scroll + win_h:
                    scroll = sel - win_h + 1
                scroll = max(0, min(scroll, max(0, total_n - win_h)))

                lines = []
                # Row 1: Top bar
                l_hdr = f" ◈ SRV ARCADE · {len(GAME_CHOICES) - 1} ИГР НА ВЕСЬ ЭКРАН ({cols}×{rows_term}) "
                r_hdr = f" ТЕМА: {th['name']} [t] · ЗВУК: {'ВКЛ' if sfx.enabled else 'ВЫКЛ'} [m] "
                lines.append(_fit_bar(l_hdr, r_hdr, cols, acc, muted, panel, bold_l=True))

                # Row 2: Category tabs
                tab_parts = []
                tab_plain = 1
                if use_color:
                    tab_parts.append(rgb_style(muted, bg2) + " ")
                else:
                    tab_parts.append(" ")
                for ci, (ck, cname) in enumerate(GAME_CATEGORIES):
                    cnt = (len(GAME_CHOICES) - 1) if ck == "all" else sum(1 for g in GAME_CHOICES if g[1] == ck)
                    tok = f" [{ci + 1}] {cname} ({cnt}) " if ci == cat_idx else f" {ci + 1}:{cname} "
                    if tab_plain + len(tok) + 1 > cols:
                        break
                    if use_color:
                        if ci == cat_idx:
                            tab_parts.append(rgb_style(bg, acc, True) + tok + rgb_style(muted, bg2) + " ")
                        else:
                            tab_parts.append(rgb_style(muted, bg2) + tok + " ")
                    else:
                        tab_parts.append(tok + " ")
                    tab_plain += len(tok) + 1
                pad_t = max(0, cols - tab_plain)
                if use_color:
                    tab_parts.append(rgb_style(muted, bg2) + (" " * pad_t) + "\x1b[0m")
                else:
                    tab_parts.append(" " * pad_t)
                lines.append("".join(tab_parts))

                # Row 3: Separator
                sep_line = ("─" * cols)
                lines.append((rgb_style(border, bg) + sep_line + "\x1b[0m") if use_color else sep_line)

                # Two-column body when terminal is wide (>= 100 cols)
                two_col = cols >= 100
                right_w = min(46, max(34, cols // 3)) if two_col else 0
                left_w = (cols - right_w - 1) if two_col else cols

                # Build right preview panel rows for currently highlighted game
                sel_item = filtered[sel]
                s_slug, s_cat, s_glyph, _scol, s_name, s_desc = sel_item
                _, s_th = theme_by_key(GAME_DEFAULT_THEME.get(s_slug, "obsidian"))
                cat_label = next((cn for ck, cn in GAME_CATEGORIES if ck == s_cat), "Аркада")
                preview_rows = []
                if two_col:
                    pw = right_w - 4
                    def p_line(text, fg_c=txt, bold=False):
                        t = text[:pw]
                        pad = " " * max(0, pw - len(t))
                        if not use_color:
                            return f"  {t}{pad}  "
                        return rgb_style(fg_c, bg2, bold) + f"  {t}{pad}  "

                    preview_rows.append(p_line(""))
                    preview_rows.append(p_line(f" {s_glyph}  {s_name.upper()}", acc, True))
                    preview_rows.append(p_line("─" * pw, border))
                    preview_rows.append(p_line(f"Жанр:   {cat_label}", muted))
                    preview_rows.append(p_line(f"Тема:   {s_th['name']}", s_th["accent"], True))
                    # Theme color swatch bar
                    if use_color:
                        sw_cells = (
                            rgb_style(s_th["bg"], s_th["bg"]) + "   "
                            + rgb_style(s_th["panel"], s_th["panel"]) + "   "
                            + rgb_style(s_th["accent"], s_th["accent"]) + "   "
                            + rgb_style(s_th["accent2"], s_th["accent2"]) + "   "
                            + rgb_style(s_th["good"], s_th["good"]) + "   "
                            + rgb_style(s_th["gold"], s_th["gold"]) + "   "
                            + rgb_style(s_th["bad"], s_th["bad"]) + "   "
                        )
                        sw_pad = max(0, pw - 21)
                        preview_rows.append(rgb_style(txt, bg2) + "  " + sw_cells + rgb_style(txt, bg2) + (" " * sw_pad) + "  ")
                    else:
                        preview_rows.append(p_line("Палитра: [■■■■■■■]", muted))
                    preview_rows.append(p_line(""))
                    # Word-wrap description cleanly into preview card
                    words = s_desc.split()
                    cur_l = ""
                    for w_tok in words:
                        if cur_l and len(cur_l) + 1 + len(w_tok) > pw:
                            preview_rows.append(p_line(cur_l, txt))
                            cur_l = w_tok
                        else:
                            cur_l = (cur_l + " " + w_tok).strip()
                    if cur_l:
                        preview_rows.append(p_line(cur_l, txt))
                    preview_rows.append(p_line(""))
                    preview_rows.append(p_line("─" * pw, border))
                    preview_rows.append(p_line("УНИВЕРСАЛЬНЫЕ КЛАВИШИ", gold, True))
                    preview_rows.append(p_line("  ↑↓←→ / WASD / hjkl  Движение", muted))
                    preview_rows.append(p_line("  Space / Enter       Действие", muted))
                    preview_rows.append(p_line("  1-9                 Быстрый выбор", muted))
                    preview_rows.append(p_line("  r                   Мгновенный рестарт", muted))
                    preview_rows.append(p_line("  ? / F1              Легенда символов", muted))
                    preview_rows.append(p_line("  t                   Сменить тему (6 тем)", muted))
                    preview_rows.append(p_line("  Tab                 Сменить игру на лету", muted))
                    preview_rows.append(p_line("  F2 / Esc            Пауза / Установка", muted))
                    preview_rows.append(p_line(""))
                    preview_rows.append(p_line("✓ После загрузки из игры НЕ выкинет!", good, True))
                    preview_rows.append(p_line("  Подгружается только 1 файл (~25 KB).", muted))
                    while len(preview_rows) < win_h:
                        preview_rows.append(p_line(""))

                vis = filtered[scroll : scroll + win_h]
                for vi in range(win_h):
                    if vi < len(vis):
                        slug, _cat, glyph, _gcol, name, desc = vis[vi]
                        real_i = scroll + vi
                        active = real_i == sel
                        mark = "★ " if (is_live_swap and slug == active_slug) else ("▸ " if active else "  ")
                        name_pad = f"{name:<23s}"
                        sb_ch = ""
                        if total_n > win_h:
                            tpos = int(round((scroll / max(1, total_n - win_h)) * (win_h - 1)))
                            sb_ch = " ┃" if vi == tpos else " │"
                        avail_d = max(0, left_w - (1 + len(mark) + len(glyph) + 1 + len(name_pad) + 1 + len(sb_ch) + 1))
                        d_txt = desc[:avail_d]
                        pad_m = " " * max(0, avail_d - len(d_txt))
                        if use_color:
                            row_bg = panel if active else bg
                            _, g_th = theme_by_key(GAME_DEFAULT_THEME.get(slug, "obsidian"))
                            l_part = (
                                rgb_style(acc if active else (gold if slug == active_slug else muted), row_bg, active) + " " + mark
                                + rgb_style(g_th["accent"], row_bg, active) + glyph + " "
                                + rgb_style(txt if active else (210, 206, 198), row_bg, active) + name_pad + " "
                                + rgb_style(txt if active else muted, row_bg) + d_txt + pad_m
                                + rgb_style(acc if "┃" in sb_ch else border, row_bg) + sb_ch + " "
                            )
                        else:
                            l_part = f" {mark}{glyph} {name_pad} {d_txt}{pad_m}{sb_ch} "
                    else:
                        l_part = (rgb_style(txt, bg) + (" " * left_w)) if use_color else (" " * left_w)

                    if two_col:
                        div_ch = (rgb_style(border, bg) + "│") if use_color else "│"
                        r_part = preview_rows[vi] if vi < len(preview_rows) else ((rgb_style(txt, bg2) + (" " * right_w)) if use_color else (" " * right_w))
                        lines.append(l_part + div_ch + r_part + ("\x1b[0m" if use_color else ""))
                    else:
                        lines.append(l_part + ("\x1b[0m" if use_color else ""))

                # Bottom bar(s)
                if is_live_swap and dl_banner_txt:
                    lines.append(_fit_bar(" " + dl_banner_txt, " [Tab/Esc] Вернуться в игру ", cols, good, acc, bg2, bold_l=True))
                foot_l = f" [↑↓/jk] Игра ({sel + 1}/{total_n}) · [←→/1-6] Категория · [Enter] Запустить · [t] Тема "
                foot_r = " [Esc] Назад " if is_live_swap else " [Esc] Без игры "
                lines.append(_fit_bar(foot_l, foot_r, cols, muted, acc, panel))
                return lines, filtered, sel, scroll

            # --- WIZARD STEP 2: Full-Screen Categorized On-Demand Arcade Picker (37 games!) ---
            def run_game_picker():
                cat_idx = 0
                sel = 0
                scroll = 0
                invalidate_screen()
                while not interrupted[0]:
                    refresh_term_size()
                    lines, filtered, sel, scroll = render_picker_screen(cat_idx, sel, scroll, "", False)
                    flush_lines(lines)
                    total_n = len(filtered)
                    for ev in poll_events(0.06):
                        if ev == "up":
                            sel = (sel - 1) % total_n
                            sfx.play("select")
                        elif ev == "down":
                            sel = (sel + 1) % total_n
                            sfx.play("select")
                        elif ev == "pgup":
                            sel = max(0, sel - 8)
                            sfx.play("select")
                        elif ev == "pgdn":
                            sel = min(total_n - 1, sel + 8)
                            sfx.play("select")
                        elif ev == "left":
                            cat_idx = (cat_idx - 1) % len(GAME_CATEGORIES)
                            sel, scroll = 0, 0
                            sfx.play("select")
                        elif ev == "right":
                            cat_idx = (cat_idx + 1) % len(GAME_CATEGORIES)
                            sel, scroll = 0, 0
                            sfx.play("select")
                        elif ev in ("1", "2", "3", "4", "5", "6"):
                            ci = int(ev) - 1
                            if ci < len(GAME_CATEGORIES):
                                cat_idx = ci
                                sel, scroll = 0, 0
                                sfx.play("select")
                        elif ev == "theme":
                            arcade_theme_idx[0] = (arcade_theme_idx[0] + 1) % len(ARCADE_THEMES)
                            sfx.play("select")
                        elif ev == "mute":
                            sfx.enabled = not sfx.enabled
                        elif ev in ("enter", "space"):
                            sfx.play("coin")
                            return filtered[sel][0]
                        elif ev == "esc":
                            return "none"
                return None

            chosen_game = run_game_picker()
            if interrupted[0] or chosen_game is None:
                sys.exit(130)
            if chosen_game != "none":
                select_default_theme_for(chosen_game)

        # --- STEP 3: Start Turbo Download + On-Demand Single Game Fetch ---
        def download_orchestrator():
            workdir = tempfile.mkdtemp(prefix=".srv-dl-work-", dir=BIN_DIR)
            try:
                probe_ev.wait(timeout=8.0)
                primary, alt = probe_state["primary"], probe_state["alt"]
                if not primary:
                    with dl_lock:
                        dl_state["fatal"] = f"srv: failed to download release manifest from {PRIMARY}"
                        dl_state["done"] = True
                        dl_state["done_at"] = time.monotonic()
                    return

                alt_base = alt["base"] if alt else None
                assets = primary["assets"]
                items = []
                if want_cli and CLI_ASSET in assets:
                    m = assets[CLI_ASSET]
                    items.append(AssetProgress("cli", "CLI", CLI_ASSET, os.path.join(BIN_DIR, "srv"), m["sha256"], m["size"], 2))
                if want_desktop and DESKTOP_ASSET and DESKTOP_ASSET in assets:
                    m = assets[DESKTOP_ASSET]
                    items.append(AssetProgress("desktop", "Desktop", DESKTOP_ASSET, os.path.join(BIN_DIR, "srv-desktop"), m["sha256"], m["size"], 4))
                if not items:
                    with dl_lock:
                        dl_state["fatal"] = "srv: requested binary is not available in this release"
                        dl_state["done"] = True
                        dl_state["done_at"] = time.monotonic()
                    return

                with dl_lock:
                    dl_state["phase"] = "downloading"
                    dl_state["host_label"] = primary["label"]
                    dl_state["version"] = primary["version"]
                    dl_state["release_base"] = primary["base"]
                    dl_state["items"] = items
                    dl_state["streams"] = sum(it.streams for it in items)

                def load_game_worker():
                    target_slug = chosen_game
                    if not use_tui or target_slug == "none":
                        with dl_lock:
                            dl_state["game_loaded"] = True
                        return
                    with dl_lock:
                        if dl_state["loading_slug"] and dl_state["loading_slug"] != target_slug:
                            return
                        dl_state["loading_slug"] = target_slug
                    g_obj = load_selected_game_module(target_slug, primary, alt, game_w, game_h, sfx)
                    if g_obj is not None:
                        apply_game_theme(g_obj, cur_theme())
                    with dl_lock:
                        if dl_state["loading_slug"] == target_slug:
                            dl_state["game_obj"] = g_obj
                            dl_state["game_loaded"] = True

                def fetch_icons():
                    if OS_NAME != "linux" or not any(it.key == "desktop" for it in items):
                        return
                    try:
                        os.makedirs(os.path.dirname(ICON_PNG), exist_ok=True)
                        os.makedirs(os.path.dirname(ICON_SVG), exist_ok=True)
                        ok_png = run_curl_file(f"{primary['base']}/srv-desktop.png", ICON_PNG)
                        run_curl_file(f"{primary['base']}/srv-desktop.svg", ICON_SVG)
                        if ok_png:
                            with dl_lock:
                                dl_state["icons_fetched"] = True
                    except Exception:
                        pass

                with concurrent.futures.ThreadPoolExecutor(max_workers=len(items) + 2) as pool:
                    game_fut = pool.submit(load_game_worker)
                    icon_fut = pool.submit(fetch_icons)
                    futs = {pool.submit(download_one_asset, it, primary["base"], alt_base, workdir): it for it in items}
                    for f, it in futs.items():
                        if not f.result():
                            with dl_lock:
                                dl_state["fatal"] = f"srv: {it.error}"
                                dl_state["done"] = True
                                dl_state["done_at"] = time.monotonic()
                            return
                    icon_fut.result()
                    game_fut.result()

                c_item = next((it for it in items if it.key == "cli"), None)
                d_item = next((it for it in items if it.key == "desktop"), None)
                if c_item and c_item.verified:
                    with dl_lock:
                        dl_state["cli_installed"] = True
                if d_item and d_item.verified:
                    if primary["version"]:
                        try:
                            with open(os.path.join(BIN_DIR, ".srv-desktop-version"), "w", encoding="utf-8") as vf:
                                vf.write(primary["version"] + "\n")
                        except OSError:
                            pass
                    with dl_lock:
                        dl_state["desktop_installed"] = True

                with dl_lock:
                    dl_state["phase"] = "done"
                    dl_state["done"] = True
                    dl_state["done_at"] = time.monotonic()
            except Exception as exc:
                with dl_lock:
                    dl_state["fatal"] = f"srv: installer error: {exc}"
                    dl_state["done"] = True
                    dl_state["done_at"] = time.monotonic()
            finally:
                shutil.rmtree(workdir, ignore_errors=True)

        worker = threading.Thread(target=download_orchestrator, daemon=True)
        worker.start()

        if not use_tui:
            names = [n for flag, n in [(want_cli, CLI_ASSET), (want_desktop, DESKTOP_ASSET)] if flag and n]
            sys.stdout.write(f"Downloading {' + '.join(names)}...\n")
            sys.stdout.flush()
            worker.join()
            if interrupted[0]:
                sys.exit(130)
            if dl_state["fatal"]:
                sys.stderr.write(dl_state["fatal"] + "\n")
                sys.exit(1)
            for it in dl_state["items"]:
                if it.verified:
                    sys.stdout.write(f"  ✓ {it.asset} ({fmt_mb(it.total)} MB, 100.0%, SHA-256 verified)\n")
            sys.stdout.flush()
        else:
            show_game = chosen_game != "none"
            finish_requested = False
            played_win = False
            picker_open = False
            pause_open = False
            pause_sel = 0
            p_cat_idx = 0
            p_sel = 0
            p_scroll = 0
            t_start = time.monotonic()
            last_t = t_start
            speed_ewma = 0.0
            last_bytes = 0
            last_speed_t = t_start
            invalidate_screen()

            def request_game_switch(new_slug):
                nonlocal chosen_game, show_game, picker_open, pause_open
                chosen_game = new_slug
                picker_open = False
                pause_open = False
                invalidate_screen()
                if new_slug == "none":
                    show_game = False
                    with dl_lock:
                        dl_state["loading_slug"] = ""
                        dl_state["game_obj"] = None
                        dl_state["game_loaded"] = True
                    return
                show_game = True
                th = select_default_theme_for(new_slug)
                cached_cls = _GAME_CLASS_CACHE.get(new_slug)
                if cached_cls is not None:
                    try:
                        g_new = cached_cls(game_w, game_h, sfx)
                        apply_game_theme(g_new, th)
                        with dl_lock:
                            dl_state["loading_slug"] = new_slug
                            dl_state["game_obj"] = g_new
                            dl_state["game_loaded"] = True
                        return
                    except Exception:
                        pass
                with dl_lock:
                    dl_state["loading_slug"] = new_slug
                    dl_state["game_obj"] = None
                    dl_state["game_loaded"] = False

                def _swap_worker(target_slug, target_theme):
                    probe_ev.wait(timeout=6.0)
                    g_new = load_selected_game_module(
                        target_slug,
                        probe_state["primary"],
                        probe_state["alt"],
                        game_w,
                        game_h,
                        sfx,
                    )
                    if g_new is not None:
                        apply_game_theme(g_new, target_theme)
                    with dl_lock:
                        if dl_state["loading_slug"] == target_slug:
                            dl_state["game_obj"] = g_new
                            dl_state["game_loaded"] = True

                threading.Thread(target=_swap_worker, args=(new_slug, dict(th)), daemon=True).start()

            def apply_live_resize(game):
                if not refresh_term_size():
                    return
                if game is None or chosen_game == "none":
                    return
                if hasattr(game, "resize"):
                    try:
                        game.resize(game_w, game_h)
                        apply_game_theme(game, cur_theme())
                        return
                    except Exception:
                        pass
                cached_cls = _GAME_CLASS_CACHE.get(chosen_game)
                if cached_cls is not None:
                    try:
                        g_new = cached_cls(game_w, game_h, sfx)
                        g_new.best = max(getattr(g_new, "best", 0), getattr(game, "best", 0))
                        g_new.ever_played = getattr(game, "ever_played", False)
                        g_new.auto_mode = getattr(game, "auto_mode", False)
                        apply_game_theme(g_new, cur_theme())
                        with dl_lock:
                            dl_state["game_obj"] = g_new
                    except Exception:
                        pass

            def format_dl_summary_strip(now, items, cur_bytes, tot_bytes, is_done, done_at, ver_tag, host_label, streams, phase, spin, pulse_ph, th):
                bg2, panel, border = th["bg2"], th["panel"], th["border"]
                txt, muted, acc, good, gold = th["text"], th["muted"], th["accent"], th["good"], th["gold"]
                sep = (rgb_style(good if (is_done and not dl_state["fatal"]) else border, bg2) + ("─" * cols) + "\x1b[0m") if use_color else ("─" * cols)
                if (is_done) and not dl_state["fatal"]:
                    dl_el = max(0.1, (done_at - t_start) if done_at > t_start else (now - t_start))
                    avg_mb = (tot_bytes / dl_el) / (1024 * 1024) if tot_bytes > 0 else 0.0
                    left_s = f" ✓ SRV {ver_tag} ЗАГРУЖЕН ({dl_el:.1f}s · {avg_mb:.1f} MB/s · SHA-256 OK)  ▸ Играй сколько хочешь! "
                    right_s = " [F2 / Ctrl+G] Установить SRV · [Esc] Меню "
                    bar_line = _fit_bar(left_s, right_s, cols, good, gold, panel, bold_l=True, bold_r=True)
                    return sep, bar_line, left_s.strip()

                if not items:
                    left_s = f" {spin} Поиск самого быстрого сервера (GitHub vs Fast Mirror)..."
                    right_s = " [Tab] Игры (37) · [t] Тема · [Esc] Меню "
                    return sep, _fit_bar(left_s, right_s, cols, acc, muted, bg2), left_s.strip()

                all_done = all(it.verified for it in items)
                tf = 1.0 if all_done else (cur_bytes / tot_bytes if tot_bytes > 0 else -1.0)
                pct = 100.0 if all_done else (max(0.0, min(99.9, tf * 100.0)) if tf >= 0 else 0.0)
                spd_mb = speed_ewma / (1024 * 1024)
                rem_b = max(0, tot_bytes - cur_bytes)
                eta_s = (rem_b / speed_ewma) if speed_ewma > 1024 and tot_bytes > 0 else 0.0
                eta_txt = f"ETA {eta_s:.0f}s" if eta_s >= 1.0 else ("ETA <1s" if spd_mb > 0.1 else "...")
                s_tag = f" {streams}x" if streams else ""
                lp = f" {spin} SRV {ver_tag} ({host_label}{s_tag}) "
                rp = f" {pct:5.1f}%  {fmt_mb(cur_bytes)}/{fmt_mb(tot_bytes)} MB  {spd_mb:4.1f} MB/s  {eta_txt} " if tot_bytes > 0 else f" {fmt_mb(cur_bytes)} MB "
                bw = max(12, cols - len(lp) - len(rp) - 2)
                bar_s = fmt_bar(tf, bw, use_color, done=all_done, pulse_phase=pulse_ph)
                if use_color:
                    bar_line = (
                        rgb_style(acc, bg2, True) + lp
                        + rgb_bg(bg2) + bar_s
                        + rgb_style(txt, bg2) + rp
                        + rgb_bg(bg2) + (" " * max(0, cols - len(lp) - bw - len(rp)))
                        + "\x1b[0m"
                    )
                else:
                    bar_line = (lp + bar_s + rp).ljust(cols)[:cols]
                return sep, bar_line, f"Загрузка SRV {ver_tag}: {pct:.0f}% ({spd_mb:.1f} MB/s · {eta_txt})"

            def overlay_pause_menu(base_lines, is_done, th):
                """Draws a crisp centered pause/exit modal over the active full-screen game."""
                bg, panel, border = th["bg"], th["panel"], th["border"]
                txt, muted, acc, good, gold = th["text"], th["muted"], th["accent"], th["good"], th["gold"]
                opts = [
                    ("▶", "Продолжить игру", "Вернуться прямо туда, где остановился", acc),
                    ("◈", "Сменить игру (37 игр)", "Открыть каталог SRV Arcade (загрузка не прервётся)", acc),
                    ("◐", f"Сменить тему ({th['name']})", "Переключить визуальную палитру (6 тем)", gold),
                    (
                        "✓" if is_done else "─",
                        "Перейти к установке SRV" if is_done else "Скрыть игру (смотреть загрузку)",
                        "Перейти к выбору темы SRV Desktop и запуску" if is_done else "Вернуться в аркаду можно клавишей [Tab]",
                        good if is_done else muted,
                    ),
                ]
                mw = min(64, max(44, cols - 6))
                mi = mw - 4
                m_rows = []
                def mline(styled_s, vis_l, b_bg=panel):
                    pad = max(0, mi - vis_l)
                    if not use_color:
                        return f"│ {styled_s}{' ' * pad} │"
                    return (
                        rgb_style(acc if is_done else border, b_bg) + "│ "
                        + styled_s
                        + rgb_style(txt, b_bg) + (" " * pad)
                        + rgb_style(acc if is_done else border, b_bg) + " │\x1b[0m"
                    )

                title = " ✓ SRV ГОТОВ · ПАУЗА " if is_done else " ◈ ПАУЗА · SRV ARCADE "
                tdash = max(1, mw - 3 - len(title))
                if use_color:
                    top = rgb_style(good if is_done else acc, panel, True) + f"╭─{title}{'─' * tdash}╮\x1b[0m"
                    bot = rgb_style(good if is_done else acc, panel) + f"╰{'─' * (mw - 2)}╯\x1b[0m"
                else:
                    top = f"╭─{title}{'─' * tdash}╮"
                    bot = f"╰{'─' * (mw - 2)}╯"
                m_rows.append(top)
                m_rows.append(mline("", 0))
                for idx_o, (ic, lbl, dsc, col_c) in enumerate(opts):
                    act = idx_o == pause_sel
                    ptr = "▸ " if act else "  "
                    line1 = f"{ptr}{ic} {lbl}"[:mi]
                    if use_color:
                        row_bg = bg if act else panel
                        st1 = rgb_style(col_c if act else txt, row_bg, act) + line1
                    else:
                        row_bg = panel
                        st1 = line1
                    m_rows.append(mline(st1, len(line1), row_bg))
                    d_line = f"    {dsc}"[:mi]
                    st2 = (rgb_style(muted, panel) + d_line) if use_color else d_line
                    m_rows.append(mline(st2, len(d_line), panel))
                m_rows.append(mline("", 0))
                hint = "[↑/↓] выбор · [Enter] ок · [Esc] вернуться в игру"[:mi]
                m_rows.append(mline((rgb_style(muted, panel) + hint) if use_color else hint, len(hint)))
                m_rows.append(bot)

                out = list(base_lines)
                start_r = max(1, (len(out) - len(m_rows)) // 2)
                pad_l = max(0, (cols - mw) // 2)
                pad_r = max(0, cols - pad_l - mw)
                for i_m, mr in enumerate(m_rows):
                    ri = start_r + i_m
                    if 0 <= ri < len(out):
                        if use_color:
                            out[ri] = rgb_bg(bg) + (" " * pad_l) + mr + rgb_bg(bg) + (" " * pad_r) + "\x1b[0m"
                        else:
                            out[ri] = (" " * pad_l) + mr + (" " * pad_r)
                return out

            def render_download_frame(final=False):
                nonlocal speed_ewma, last_bytes, last_speed_t, p_sel, p_scroll
                now = time.monotonic()
                with dl_lock:
                    phase = dl_state["phase"]
                    host_label = dl_state["host_label"]
                    version = dl_state["version"]
                    items = list(dl_state["items"])
                    streams = dl_state["streams"]
                    is_done = dl_state["done"]
                    done_at = dl_state["done_at"]
                    game = dl_state["game_obj"]
                    game_loaded = dl_state["game_loaded"]

                cur_bytes = sum(it.current_bytes() for it in items)
                tot_bytes = sum(it.total for it in items)
                if not is_done and now - last_speed_t >= 0.14:
                    dt_s = now - last_speed_t
                    inst = max(0.0, (cur_bytes - last_bytes) / dt_s)
                    speed_ewma = inst if speed_ewma == 0 else (0.35 * inst + 0.65 * speed_ewma)
                    last_bytes = cur_bytes
                    last_speed_t = now

                spin = SPINNER[int((now - t_start) * 14) % len(SPINNER)]
                pulse_ph = int((now - t_start) * 20)
                ver_tag = f"v{version}" if version else "latest"
                th = cur_theme()
                sep_ln, dl_ln, dl_short = format_dl_summary_strip(
                    now, items, cur_bytes, tot_bytes, is_done, done_at,
                    ver_tag, host_label, streams, phase, spin, pulse_ph, th,
                )

                # Full-screen live game switcher overlay
                if not final and picker_open:
                    lines, _, p_sel, p_scroll = render_picker_screen(
                        p_cat_idx, p_sel, p_scroll, chosen_game, True, dl_short
                    )
                    flush_lines(lines)
                    return

                # Full-screen Arcade view
                if show_game and not final:
                    bg, bg2, panel = th["bg"], th["bg2"], th["panel"]
                    txt, muted, acc, gold, good = th["text"], th["muted"], th["accent"], th["gold"], th["good"]
                    all_lines = []
                    if game is not None:
                        hdr_l = f" ◈ SRV ARCADE │ {game.TITLE} │ {th['name']} "
                        hdr_r = f" HI {game.best:04d} │ [Tab] Игры ({len(GAME_CHOICES) - 1}) · [t] Тема · [?] Легенда · [r] Рестарт · [m] {'SFX' if sfx.enabled else 'MUTE'} "
                        all_lines.append(_fit_bar(hdr_l, hdr_r, cols, acc, gold if not game.auto_mode else muted, panel, bold_l=True))
                        g_rows = game.render(use_color)
                        if len(g_rows) < game_h:
                            blank = (rgb_bg(bg) + (" " * cols) + "\x1b[0m") if use_color else (" " * cols)
                            g_rows = list(g_rows) + [blank] * (game_h - len(g_rows))
                        all_lines.extend(g_rows[:game_h])
                        ctrl_l = f" {game.CONTROLS} "
                        ctrl_r = " [F2] Установить SRV · [Esc] Пауза " if is_done else " [Esc] Пауза · [Tab] Сменить игру "
                        all_lines.append(_fit_bar(ctrl_l, ctrl_r, cols, txt if not game.auto_mode else muted, good if is_done else muted, bg2))
                    else:
                        hdr_l = f" ◈ SRV ARCADE │ {chosen_game} │ {th['name']} "
                        hdr_r = f" [Tab] Игры ({len(GAME_CHOICES) - 1}) · [t] Тема · [Esc] Меню "
                        all_lines.append(_fit_bar(hdr_l, hdr_r, cols, acc, muted, panel, bold_l=True))
                        blank = (rgb_bg(bg) + (" " * cols) + "\x1b[0m") if use_color else (" " * cols)
                        mid = game_h // 2
                        msg = (
                            f"{spin} Подгружаю {chosen_game} (~25 KB, SHA-256)..."
                            if not game_loaded
                            else f"Не удалось загрузить {chosen_game} — нажми [Tab] чтобы выбрать другую игру"
                        )
                        pad_l = max(0, (cols - len(msg)) // 2)
                        pad_r = max(0, cols - pad_l - len(msg))
                        msg_ln = (rgb_style(acc if not game_loaded else gold, bg, True) + (" " * pad_l) + msg + (" " * pad_r) + "\x1b[0m") if use_color else ((" " * pad_l) + msg + (" " * pad_r))
                        for ri in range(game_h):
                            all_lines.append(msg_ln if ri == mid else blank)
                        all_lines.append(_fit_bar(" Ожидание загрузки модуля игры...", " [Tab] Выбрать другую игру ", cols, muted, acc, bg2))

                    all_lines.append(sep_ln)
                    all_lines.append(dl_ln)
                    if pause_open:
                        all_lines = overlay_pause_menu(all_lines, is_done, th)
                    flush_lines(all_lines)
                    return

                # Clean centered download-only view (when user chose "Без игры" or final screen)
                dl_b_col, dl_t_col = (42, 42) if (final or (is_done and not dl_state["fatal"])) else (240, 51)
                dl_body = []
                if not items:
                    msg = f"{spin} Поиск самого быстрого сервера (GitHub vs Fast Mirror)..."
                    dl_body.append(pad_box_line(colorize(msg[:inner_w], 250, use_color), min(len(msg), inner_w), inner_w, use_color, dl_b_col))
                else:
                    if len(items) > 1:
                        all_done = all(it.verified for it in items)
                        tf = 1.0 if all_done else (cur_bytes / tot_bytes if tot_bytes > 0 else -1.0)
                        tp = 100.0 if all_done else (max(0.0, min(99.9, tf * 100.0)) if tf >= 0 else 0.0)
                        rp = f" {tp:5.1f}%  {fmt_mb(cur_bytes):>4s}/{fmt_mb(tot_bytes):>4s} MB" if tot_bytes > 0 else f" {fmt_mb(cur_bytes):>4s} MB"
                        lp = "Total  "
                        bw = max(10, inner_w - 2 - len(lp) - 1 - len(rp))
                        bar_s = fmt_bar(tf, bw, use_color, done=all_done, pulse_phase=pulse_ph)
                        rs = f"{colorize('✓' if all_done else spin, 82 if all_done else 51, use_color)} {colorize(lp, 82 if all_done else 87, use_color, bold=True)} {bar_s}{colorize(rp, 82 if all_done else 252, use_color)}"
                        dl_body.append(pad_box_line(rs, 2 + len(lp) + 1 + bw + len(rp), inner_w, use_color, dl_b_col))
                    for it in items:
                        got, tot = it.current_bytes(), it.total
                        fr = 1.0 if it.verified else (got / tot if tot > 0 else -1.0)
                        pct = 100.0 if it.verified else (max(0.0, min(99.9, fr * 100.0)) if fr >= 0 else 0.0)
                        ic, ic_col = ("✓", 82) if it.verified else (("✕", 196) if it.failed else (spin, 51))
                        rp = f" {pct:5.1f}%  {fmt_mb(got):>4s}/{fmt_mb(tot):>4s} MB" if tot > 0 else f" {fmt_mb(got):>4s} MB"
                        lp = f"{it.label:<7s}"
                        bw = max(10, inner_w - 2 - len(lp) - 1 - len(rp))
                        bar_s = fmt_bar(fr, bw, use_color, done=it.verified, pulse_phase=pulse_ph)
                        rs = f"{colorize(ic, ic_col, use_color)} {colorize(lp, 250, use_color)} {bar_s}{colorize(rp, 82 if it.verified else 246, use_color)}"
                        dl_body.append(pad_box_line(rs, 2 + len(lp) + 1 + bw + len(rp), inner_w, use_color, dl_b_col))

                dl_el = (done_at - t_start) if (is_done and done_at > t_start) else (now - t_start)
                if (final or is_done) and not dl_state["fatal"]:
                    avg_mb = (tot_bytes / max(0.05, dl_el)) / (1024 * 1024)
                    left_p = f"✓ Установлен {ver_tag} за {dl_el:.1f}s ({avg_mb:.1f} MB/s)"
                    right_p = f"BEST {game.best:04d}" if (game is not None and game.ever_played) else "SHA-256 OK"
                    gap = max(1, inner_w - len(left_p) - len(right_p))
                    hs = colorize(left_p, 82, use_color, bold=True) + (" " * gap) + colorize(right_p, 220 if (game and game.ever_played) else 82, use_color)
                    dl_body.append(pad_box_line(hs, len(left_p) + gap + len(right_p), inner_w, use_color, dl_b_col))
                else:
                    spd_mb = speed_ewma / (1024 * 1024)
                    left_p = f"» {spd_mb:4.1f} MB/s" if spd_mb > 0.05 else f"» {phase}..."
                    right_p = "[Tab] Открыть SRV Arcade (37 игр)"
                    gap = max(1, inner_w - len(left_p) - len(right_p))
                    hs = colorize(left_p, 45, use_color) + (" " * gap) + colorize(right_p, 245, use_color)
                    dl_body.append(pad_box_line(hs, len(left_p) + gap + len(right_p), inner_w, use_color, dl_b_col))

                stream_txt = f" · {streams} streams" if streams else ""
                dl_title = f" Загрузка SRV {ver_tag} · {host_label}{stream_txt} "
                flush_lines(build_box_frame(dl_title, dl_body, box_w, use_color, b_col=dl_b_col, title_col=dl_t_col))

            # Smooth 50 FPS fixed-timestep loop with non-blocking drain & repeat coalescing
            frame_dt = 1.0 / 50.0
            pending_events = []
            while not interrupted[0]:
                t0 = time.monotonic()
                dt = min(0.05, max(0.0, t0 - last_t))
                last_t = t0
                is_done = dl_state["done"]
                game = dl_state["game_obj"]
                apply_live_resize(game)
                game = dl_state["game_obj"]

                if is_done and not dl_state["fatal"] and not played_win:
                    played_win = True
                    sfx.play("win")

                # Drain any queued events and coalesce excessive held-key repeats (zero PTY lag!)
                raw_evs = pending_events + poll_events(0.0)
                pending_events = []
                if raw_evs:
                    coalesced = []
                    dir_counts = {}
                    for ev in raw_evs:
                        if ev in ("up", "down", "left", "right"):
                            dir_counts[ev] = dir_counts.get(ev, 0) + 1
                            if dir_counts[ev] <= 2:
                                coalesced.append(ev)
                        else:
                            coalesced.append(ev)
                    for ev in coalesced:
                        if ev == "mute":
                            sfx.enabled = not sfx.enabled
                        elif ev == "finish":
                            if is_done:
                                finish_requested = True
                        elif ev == "theme" and not picker_open:
                            arcade_theme_idx[0] = (arcade_theme_idx[0] + 1) % len(ARCADE_THEMES)
                            apply_game_theme(game, cur_theme())
                            invalidate_screen()
                            sfx.play("select")
                        elif picker_open:
                            cat_key = GAME_CATEGORIES[p_cat_idx][0]
                            filtered = [
                                g for g in GAME_CHOICES
                                if cat_key == "all" or g[1] == cat_key or g[0] == "none"
                            ]
                            if ev == "up":
                                p_sel = (p_sel - 1) % len(filtered)
                                sfx.play("select")
                            elif ev == "down":
                                p_sel = (p_sel + 1) % len(filtered)
                                sfx.play("select")
                            elif ev == "pgup":
                                p_sel = max(0, p_sel - 8)
                                sfx.play("select")
                            elif ev == "pgdn":
                                p_sel = min(len(filtered) - 1, p_sel + 8)
                                sfx.play("select")
                            elif ev == "left":
                                p_cat_idx = (p_cat_idx - 1) % len(GAME_CATEGORIES)
                                p_sel, p_scroll = 0, 0
                                sfx.play("select")
                            elif ev == "right":
                                p_cat_idx = (p_cat_idx + 1) % len(GAME_CATEGORIES)
                                p_sel, p_scroll = 0, 0
                                sfx.play("select")
                            elif ev in ("1", "2", "3", "4", "5", "6"):
                                ci = int(ev) - 1
                                if ci < len(GAME_CATEGORIES):
                                    p_cat_idx = ci
                                    p_sel, p_scroll = 0, 0
                                    sfx.play("select")
                            elif ev == "theme":
                                arcade_theme_idx[0] = (arcade_theme_idx[0] + 1) % len(ARCADE_THEMES)
                                sfx.play("select")
                            elif ev in ("enter", "space"):
                                sfx.play("coin")
                                request_game_switch(filtered[p_sel][0])
                            elif ev in ("esc", "tab", "games"):
                                picker_open = False
                                invalidate_screen()
                                sfx.play("select")
                        elif pause_open:
                            if ev == "up":
                                pause_sel = (pause_sel - 1) % 4
                                sfx.play("select")
                            elif ev == "down":
                                pause_sel = (pause_sel + 1) % 4
                                sfx.play("select")
                            elif ev == "esc":
                                pause_open = False
                                invalidate_screen()
                                sfx.play("select")
                            elif ev in ("tab", "games"):
                                pause_open = False
                                picker_open = True
                                invalidate_screen()
                                sfx.play("select")
                            elif ev == "q":
                                if is_done:
                                    finish_requested = True
                                else:
                                    pause_open = False
                                    show_game = False
                                    invalidate_screen()
                            elif ev in ("enter", "space"):
                                sfx.play("coin")
                                if pause_sel == 0:
                                    pause_open = False
                                    invalidate_screen()
                                elif pause_sel == 1:
                                    pause_open = False
                                    picker_open = True
                                    invalidate_screen()
                                elif pause_sel == 2:
                                    arcade_theme_idx[0] = (arcade_theme_idx[0] + 1) % len(ARCADE_THEMES)
                                    apply_game_theme(game, cur_theme())
                                    invalidate_screen()
                                elif pause_sel == 3:
                                    if is_done:
                                        finish_requested = True
                                    else:
                                        pause_open = False
                                        show_game = False
                                        invalidate_screen()
                        elif ev in ("tab", "games"):
                            picker_open = True
                            invalidate_screen()
                            sfx.play("select")
                        elif ev == "esc":
                            if show_game:
                                pause_open = True
                                pause_sel = 3 if is_done else 0
                                sfx.play("select")
                            elif is_done:
                                finish_requested = True
                        elif ev == "q" and not show_game:
                            if is_done:
                                finish_requested = True
                            else:
                                show_game = True
                                invalidate_screen()
                        elif game is not None and show_game:
                            # Pass rich ergonomic key actions directly to the active game!
                            if getattr(game, "V2_KEYS", False):
                                game.on_key(ev)
                            elif ev == "space":
                                game.on_key("jump" if chosen_game in ("cyber-runner", "geometry-dash") else "action")
                            elif ev == "up":
                                game.on_key("jump")
                            elif ev == "enter":
                                game.on_key("action")
                            else:
                                game.on_key(ev)

                if show_game and not picker_open and not pause_open and game is not None:
                    game.step(dt, download_done=is_done)

                # NEVER kick the user out of an active game when download finishes!
                # Auto-advance ONLY on fatal error, when the user chose "Без игры", or when they explicitly chose Finish.
                if is_done and (dl_state["fatal"] or not show_game or finish_requested):
                    break

                render_download_frame(final=False)

                # Pace cleanly to 50 FPS without flooding PTY on held keys
                deadline = t0 + frame_dt
                while True:
                    rem = deadline - time.monotonic()
                    if rem <= 0.001 or interrupted[0] or resized_flag[0]:
                        break
                    evs = poll_events(rem)
                    if evs:
                        pending_events.extend(evs)
                        # Wait remaining budget if holding a directional key; wake immediately on fresh discrete press
                        if any(e not in ("up", "down", "left", "right") for e in evs):
                            break

            if not interrupted[0] and not dl_state["fatal"]:
                invalidate_screen()
                render_download_frame(final=True)

            # --- WIZARD STEP 4: Theme Picker + Old Instance Restart Prompt! ---
            running_desktop_pids = detect_running_desktop_pids() if dl_state["desktop_installed"] else []
            if not interrupted[0] and not dl_state["fatal"] and dl_state["desktop_installed"]:
                time.sleep(0.30)
                ver_tag = f"v{dl_state['version']}" if dl_state["version"] else "latest"
                dl_el = max(0.1, dl_state["done_at"] - t_start)
                tot_mb = fmt_mb(sum(it.total for it in dl_state["items"]))
                skip_label = "Оставить старое окно" if running_desktop_pids else "Не запускать сейчас"
                skip_desc = (
                    "Не закрывать запущенный SRV (обновится при перезапуске)"
                    if running_desktop_pids
                    else "Завершить установку и вернуться в терминал"
                )
                theme_menu = [
                    (
                        "───" if k == "skip" else "███",
                        c_acc,
                        skip_label if k == "skip" else name,
                        skip_desc if k == "skip" else desc,
                    )
                    for k, c_acc, _c_bg, name, desc in THEME_CHOICES
                ]
                if running_desktop_pids:
                    pids_s = ", ".join(str(p) for p in running_desktop_pids[:3])
                    step4_title = f" SRV {ver_tag} установлен · Перезапуск и выбор темы "
                    step4_sub = [
                        (f"  ✓ Загрузка завершена ({tot_mb} MB за {dl_el:.1f}s · SHA-256 OK)", 42, True),
                        (f"  ! Обнаружен запущенный старый SRV Desktop (PID {pids_s})", 220, True),
                        (f"  Выбери тему — закрою старое окно и сразу открою новую {ver_tag}:", 248, False),
                    ]
                    step4_foot = "  [↑/↓] выбор темы · [Enter] закрыть старый и запустить новый · [Esc] пропустить"
                else:
                    step4_title = f" SRV {ver_tag} установлен · Выбор темы запуска "
                    step4_sub = [
                        (f"  ✓ Загрузка завершена ({tot_mb} MB за {dl_el:.1f}s · SHA-256 OK)", 42, True),
                        ("  Выбери тему, с которой сразу запустить SRV Desktop:", 248, False),
                    ]
                    step4_foot = "  [↑/↓] выбор темы · [Enter] поехали! · [Esc] не запускать"

                tpick = run_menu(
                    lambda: step4_title,
                    step4_sub,
                    theme_menu,
                    lambda: step4_foot,
                    default_idx=0,
                )
                if not interrupted[0] and tpick is not None:
                    tkey = THEME_CHOICES[tpick][0]
                    if tkey != "skip":
                        chosen_theme = tkey
                        save_desktop_theme(tkey)
                        launch_desktop = True
                        if running_desktop_pids:
                            restart_old_desktop = True

            # --- FINAL CULTURED UNICODE RECEIPT CARD (printed on normal screen so it stays in scrollback!) ---
            leave_alt_screen()
            if not interrupted[0] and not dl_state["fatal"]:
                ver_tag = f"v{dl_state['version']}" if dl_state["version"] else "latest"
                dl_el = max(0.1, dl_state["done_at"] - t_start)
                tot_b = sum(it.total for it in dl_state["items"])
                avg_spd = (tot_b / dl_el) / (1024 * 1024)
                ts_now = time.strftime("%H:%M:%S")
                theme_name = next((n for k, _, _, n, _ in THEME_CHOICES if k == chosen_theme), chosen_theme)
                game_obj = dl_state["game_obj"]
                receipt = []
                receipt.append(pad_box_line("", 0, inner_w, use_color, 42))

                def r_row(branch, b_col_c, label, val, val_col=252):
                    br_p = f"{branch:<2s}"
                    lbl = f"{label:<10s}"
                    max_v = max(0, inner_w - 2 - len(br_p) - 1 - len(lbl) - 1)
                    vt = val[:max_v]
                    st = (
                        "  " + colorize(br_p, b_col_c, use_color, bold=True) + " "
                        + colorize(lbl, 245, use_color) + " "
                        + colorize(vt, val_col, use_color)
                    )
                    receipt.append(pad_box_line(st, 2 + len(br_p) + 1 + len(lbl) + 1 + len(vt), inner_w, use_color, 42))

                r_row("◈", 42, "Сборка", f"{ver_tag}  ·  SHA-256 OK  ·  {dl_state['host_label']} ({avg_spd:.1f} MB/s · {dl_el:.1f}s)", 231)
                entries = []
                cli_it = next((it for it in dl_state["items"] if it.key == "cli" and it.verified), None)
                desk_it = next((it for it in dl_state["items"] if it.key == "desktop" and it.verified), None)
                if cli_it:
                    entries.append(("CLI", f"~/.local/bin/srv  ({fmt_mb(cli_it.total)} MB · готов)", 252))
                if desk_it:
                    entries.append(("Desktop", f"~/.local/bin/srv-desktop  ({fmt_mb(desk_it.total)} MB · готов)", 252))
                    if OS_NAME == "linux":
                        entries.append(("Ярлыки", "Меню приложений + Рабочий стол + иконки", 248))
                if chosen_theme:
                    entries.append(("Тема", f"{theme_name}  ·  ~/.config/srv/desktop.json", 51))
                if game_obj is not None and game_obj.ever_played:
                    entries.append(("Рекорд", f"{game_obj.TITLE}  ·  BEST {game_obj.best:04d}", 220))
                for idx_e, (elbl, eval_s, ecol) in enumerate(entries):
                    br = "╰─" if idx_e == len(entries) - 1 else "├─"
                    r_row(br, 240, elbl, eval_s, ecol)

                receipt.append(pad_box_line("", 0, inner_w, use_color, 42))
                if restart_old_desktop:
                    r_row("▸", 42, "Статус", f"Закрываю старый SRV и запускаю новую {ver_tag} ({theme_name})...", 42)
                elif launch_desktop:
                    r_row("▸", 42, "Статус", f"Запускаю SRV Desktop {ver_tag} ({theme_name})...", 42)
                elif running_desktop_pids:
                    r_row("!", 220, "Внимание", f"Старый SRV Desktop ещё открыт — перезапусти его для {ver_tag}", 220)
                else:
                    r_row("▸", 51, "Запуск", "srv-desktop (GUI)  ·  srv (CLI / TUI)", 231)
                receipt.append(pad_box_line("", 0, inner_w, use_color, 42))
                flush_lines(build_box_frame(f" ✓ SRV {ver_tag} установлен · {ts_now} ", receipt, box_w, use_color, b_col=42, title_col=42))
    finally:
        if use_tui:
            leave_alt_screen()
            write_tty("\x1b[?25h")
            if orig_termios is not None:
                try:
                    termios.tcsetattr(tty_fd, termios.TCSAFLUSH, orig_termios)
                except OSError:
                    pass
            if tty_fd is not None:
                try:
                    os.close(tty_fd)
                except OSError:
                    pass

    if interrupted[0]:
        sys.stderr.write("\nsrv: installation cancelled.\n")
        sys.exit(130)
    if dl_state["fatal"]:
        sys.stderr.write("\n" + dl_state["fatal"] + "\n")
        sys.exit(1)

    with open(STATE_FILE, "w", encoding="utf-8") as sf:
        sf.write(f"release={dl_state['release_base']}\n")
        sf.write(f"cli_installed={'true' if dl_state['cli_installed'] else 'false'}\n")
        sf.write(f"desktop_installed={'true' if dl_state['desktop_installed'] else 'false'}\n")
        sf.write(f"icons_fetched={'true' if dl_state['icons_fetched'] else 'false'}\n")
        sf.write(f"launch_desktop={'true' if launch_desktop else 'false'}\n")
        sf.write(f"restart_old_desktop={'true' if restart_old_desktop else 'false'}\n")
        sf.write(f"running_pids={' '.join(str(p) for p in running_desktop_pids)}\n")
        sf.write(f"chosen_theme={chosen_theme}\n")
        sf.write(f"receipt_shown={'true' if use_tui else 'false'}\n")


if __name__ == "__main__":
    main()
PY_SRV_INSTALLER

    receipt_shown=false
    restart_old_desktop=false
    running_pids=""
    while IFS='=' read -r k v; do
        case "$k" in
            release) release="$v" ;;
            cli_installed) cli_installed="$v" ;;
            desktop_installed) desktop_installed="$v" ;;
            icons_fetched) icons_fetched="$v" ;;
            launch_desktop) launch_desktop="$v" ;;
            restart_old_desktop) restart_old_desktop="$v" ;;
            running_pids) running_pids="$v" ;;
            chosen_theme) chosen_theme="$v" ;;
            receipt_shown) receipt_shown="$v" ;;
        esac
    done < "$state_file"
    rm -f "$state_file"
    trap - EXIT HUP INT TERM
else
    # Pure-POSIX fallback when python3 is absent (minimal containers / Alpine)
    if ! manifest="$(fetch --connect-timeout 4 "$release/SHA256SUMS" 2>/dev/null)"; then
        if [ -z "${SRV_RELEASE_URL:-}" ] && manifest="$(fetch --connect-timeout 4 "$fallback_release/SHA256SUMS" 2>/dev/null)"; then
            release="$fallback_release"
        else
            printf 'srv: failed to download SHA256SUMS from %s\n' "$release" >&2
            exit 1
        fi
    fi

    sha256_of() {
        if command -v sha256sum >/dev/null 2>&1; then
            sha256sum "$1" | awk '{print $1}'
        else
            shasum -a 256 "$1" | awk '{print $1}'
        fi
    }

    parse_sum() {
        printf '%s\n' "$1" | awk -v asset="$2" '{
            f = $2; sub(/^\*/, "", f);
            if (f == asset) { print tolower($1); exit }
        }'
    }

    verify_and_install() {
        _asset="$1"
        _dest="$2"
        _manifest="$3"
        _expected="$(parse_sum "$_manifest" "$_asset")"
        case "$_expected" in
            ''|*[!0-9a-f]*) printf 'srv: missing valid checksum for %s.\n' "$_asset" >&2; exit 1 ;;
        esac
        if [ "${#_expected}" -ne 64 ]; then
            printf 'srv: invalid SHA-256 length for %s.\n' "$_asset" >&2
            exit 1
        fi
        _tmp="$(mktemp "$(dirname "$_dest")/.srv-dl.XXXXXXXX")"
        fetch "$release/$_asset" -o "$_tmp"
        _actual="$(sha256_of "$_tmp")"
        if [ "$_actual" != "$_expected" ]; then
            rm -f "$_tmp"
            printf 'srv: SHA-256 checksum mismatch for %s.\n' "$_asset" >&2
            exit 1
        fi
        chmod 755 "$_tmp"
        mv -f "$_tmp" "$_dest"
    }

    if [ "$install_mode" != "desktop" ]; then
        printf 'Downloading %s...\n' "$asset"
        verify_and_install "$asset" "$dest" "$manifest"
        cli_installed=true
    fi

    if [ "$install_mode" != "cli" ] && [ -n "$desktop_asset" ]; then
        printf 'Downloading %s...\n' "$desktop_asset"
        if d_manifest="$(fetch "$release/$desktop_asset.sha256" 2>/dev/null)"; then
            verify_and_install "$desktop_asset" "$bin/srv-desktop" "$d_manifest"
            desktop_installed=true
        else
            printf 'srv: %s is not available in this release; installed CLI only.\n' "$desktop_asset" >&2
        fi
    fi
fi

# Install Linux desktop entry, hicolor icons, and ~/Desktop shortcut
if "$desktop_installed" && [ "$os" = "linux" ]; then
    mkdir -p "$icon_png_dir" "$icon_svg_dir" "$pixmap_dir" "$app_dir"

    icon_value="srv-desktop"
    if "$icons_fetched" && [ -f "$icon_png_dir/srv-desktop.png" ]; then
        cp -f "$icon_png_dir/srv-desktop.png" "$pixmap_dir/srv-desktop.png"
        icon_value="$icon_png_dir/srv-desktop.png"
    elif fetch "$release/srv-desktop.png" -o "$icon_png_dir/srv-desktop.png" 2>/dev/null; then
        cp -f "$icon_png_dir/srv-desktop.png" "$pixmap_dir/srv-desktop.png"
        icon_value="$icon_png_dir/srv-desktop.png"
    fi
    if ! "$icons_fetched"; then
        fetch "$release/srv-desktop.svg" -o "$icon_svg_dir/srv-desktop.svg" 2>/dev/null || true
    fi

    desktop_file="$app_dir/srv-desktop.desktop"
    cat > "$desktop_file" <<EOF
[Desktop Entry]
Type=Application
Version=1.0
Name=SRV
GenericName=Remote AI Agent Workspace
Comment=Native GPU Workspace for Remote AI Agents, Code Editing & SSH Servers
Exec=$bin/srv-desktop
Icon=$icon_value
Terminal=false
Categories=Development;System;TerminalEmulator;
StartupWMClass=srv-desktop
StartupNotify=true
Keywords=ssh;terminal;ai;agent;remote;ide;srv;
EOF
    chmod 644 "$desktop_file"

    if [ -d "$HOME/Desktop" ]; then
        cp -f "$desktop_file" "$HOME/Desktop/srv-desktop.desktop"
        chmod 755 "$HOME/Desktop/srv-desktop.desktop"
        if command -v gio >/dev/null 2>&1; then
            gio set "$HOME/Desktop/srv-desktop.desktop" metadata::trusted true 2>/dev/null || true
        fi
    fi

    if command -v gtk-update-icon-cache >/dev/null 2>&1; then
        gtk-update-icon-cache -f -t "$HOME/.local/share/icons/hicolor" >/dev/null 2>&1 || true
    fi
    if command -v update-desktop-database >/dev/null 2>&1; then
        update-desktop-database -q "$app_dir" >/dev/null 2>&1 || true
    fi
fi

# Ensure ~/.local/bin is on PATH
# shellcheck disable=SC2016
path_line='export PATH="$HOME/.local/bin:$PATH"'
for rc in "$HOME/.zshrc" "$HOME/.bashrc"; do
    if [ -f "$rc" ] && ! grep -Fqx "$path_line" "$rc" 2>/dev/null; then
        printf '\n%s\n' "$path_line" >> "$rc"
    fi
done

interactive=false
if [ "${SRV_NONINTERACTIVE:-0}" != "1" ] && ( : </dev/tty ) 2>/dev/null; then
    interactive=true
fi

if [ -n "${SRV_JOIN_URL:-}" ] && "$cli_installed"; then
    printf '\nsrv installed at %s\n' "$dest"
    "$dest" join "$SRV_JOIN_URL"
    if "$interactive"; then
        exec "$dest" </dev/tty >/dev/tty
    fi
    exit 0
fi

# Skip SSH key prompt if user already chose to launch SRV Desktop right away!
if ! "$launch_desktop"; then
    key="$HOME/.ssh/id_ed25519"
    if [ ! -e "$key" ] && [ ! -L "$key" ]; then
        if "$interactive" && command -v ssh-keygen >/dev/null 2>&1 && [ ! -e "$key.pub" ] && [ ! -L "$key.pub" ]; then
            printf 'Generate an Ed25519 SSH key? [y/N] ' >/dev/tty
            if IFS= read -r answer </dev/tty; then
                case "$answer" in
                    [Yy]|[Yy][Ee][Ss])
                        mkdir -p "$HOME/.ssh"
                        chmod 700 "$HOME/.ssh"
                        ssh-keygen -t ed25519 -f "$key" </dev/tty >/dev/tty 2>&1 || true
                        ;;
                esac
            fi
        fi
    fi

    cfg="${XDG_CONFIG_HOME:-$HOME/.config}/srv/config.yaml"
    if "$interactive" && "$cli_installed" && [ ! -e "$cfg" ] && [ ! -L "$cfg" ] && ! "$desktop_installed"; then
        "$dest" init </dev/tty >/dev/tty || true
    fi
fi

if [ "${receipt_shown:-false}" != "true" ]; then
    printf '\n╭─ ✓ SRV установлен ───────────────────────────────────────────────╮\n'
    if "$cli_installed"; then
        printf '│  ├─ CLI       %s\n' "$dest"
    fi
    if "$desktop_installed"; then
        printf '│  ├─ Desktop   %s\n' "$bin/srv-desktop"
        if [ "$os" = "linux" ]; then
            printf '│  ├─ Ярлыки    Меню приложений + Рабочий стол + иконки\n'
        fi
    fi
    printf '│  ╰─ Запуск    srv-desktop (GUI) · srv (CLI / TUI)\n'
    printf '╰──────────────────────────────────────────────────────────────────╯\n'
fi

if [ "${restart_old_desktop:-false}" = "true" ] && [ -n "${running_pids:-}" ]; then
    for _pid in $running_pids; do
        kill "$_pid" 2>/dev/null || true
    done
    _wait=0
    while [ "$_wait" -lt 20 ]; do
        _still=false
        for _pid in $running_pids; do
            if kill -0 "$_pid" 2>/dev/null; then
                _still=true
            fi
        done
        if ! "$_still"; then break; fi
        sleep 0.1
        _wait=$((_wait + 1))
    done
fi

if "$launch_desktop" && "$desktop_installed"; then
    if [ "$os" = "darwin" ] || [ -n "${DISPLAY:-}" ] || [ -n "${WAYLAND_DISPLAY:-}" ]; then
        nohup "$bin/srv-desktop" </dev/null >/dev/null 2>&1 &
    else
        printf '  ◈ Тема сохранена (%s). GUI-дисплей не найден — запусти srv-desktop на рабочем столе.\n' "${chosen_theme:-dark-modern}"
    fi
fi
