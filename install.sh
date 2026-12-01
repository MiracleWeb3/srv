#!/bin/sh
set -eu

install_desktop=true
for arg in "$@"; do
    case "$arg" in
        --desktop) install_desktop=true ;;
        --cli-only|--no-desktop) install_desktop=false ;;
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
if "$install_desktop"; then
    if [ "$os" = "linux" ] && [ "$arch" = "amd64" ]; then
        desktop_asset="srv-desktop-linux-amd64"
    elif [ "$os" = "darwin" ] && [ "$arch" = "arm64" ]; then
        desktop_asset="srv-desktop-darwin-arm64"
    fi
fi

release="${primary_release%/}"
desktop_installed=false
icons_fetched=false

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
import hashlib
import json
import math
import os
import random
import re
import select
import shutil
import signal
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


def curl_text(url, timeout=6):
    p = track_popen(
        CURL_BASE + ["--connect-timeout", "3", "--max-time", str(timeout), url],
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
    )
    try:
        out, _ = p.communicate(timeout=timeout + 2)
        if p.returncode == 0:
            return out.decode("utf-8", "replace")
        return None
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
            if CLI_ASSET in assets:
                return {
                    "base": base_url,
                    "label": label,
                    "version": str(data.get("version") or "").lstrip("v"),
                    "assets": assets,
                    "latency": time.monotonic() - t0,
                }
        except Exception:
            pass

    sums_txt = curl_text(f"{base_url}/SHA256SUMS", timeout=6)
    sums = parse_sums_text(sums_txt)
    if CLI_ASSET not in sums:
        return None
    assets = {k: {"sha256": v, "size": 0} for k, v in sums.items()}
    if DESKTOP_ASSET:
        d_txt = curl_text(f"{base_url}/{DESKTOP_ASSET}.sha256", timeout=5)
        d_sums = parse_sums_text(d_txt)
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
        res = fetch_host_manifest(*candidates[0])
        return res, None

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
        # Grace window so a newer release on the second host wins over a stale mirror
        deadline = time.monotonic() + 0.9
        while time.monotonic() < deadline:
            if not any(t.is_alive() for t in threads):
                break
            time.sleep(0.05)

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
        CURL_BASE + [
            "-I", "--connect-timeout", "4", "--max-time", "6",
            "-w", "\n__EFF__%{url_effective}\n", url,
        ],
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
    )
    try:
        out, _ = p.communicate(timeout=8)
        if p.returncode != 0:
            return url, 0, False
        text = out.decode("utf-8", "replace")
        eff = url
        size = 0
        accept_ranges = False
        for line in text.splitlines():
            if line.startswith("__EFF__"):
                eff = line[7:].strip() or url
            else:
                low = line.lower()
                if low.startswith("accept-ranges:") and "bytes" in low:
                    accept_ranges = True
                elif low.startswith("content-length:"):
                    try:
                        val = int(low.split(":", 1)[1].strip())
                        if val > 0:
                            size = val
                    except ValueError:
                        pass
        return eff, size, accept_ranges
    except Exception:
        try:
            p.kill()
        except OSError:
            pass
        return url, 0, False
    finally:
        untrack_proc(p)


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
        if self.total and got > self.total:
            got = self.total
        return got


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
        rc = p.wait()
        return rc == 0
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
                futs = [
                    (s, e, p, pool.submit(run_curl_file, eff_url, p, (s, e)))
                    for (s, e, p) in ranges
                ]
                all_ok = True
                for s, e, p, f in futs:
                    if not f.result():
                        all_ok = False
                    else:
                        try:
                            if os.path.getsize(p) != (e - s + 1):
                                all_ok = False
                        except OSError:
                            all_ok = False
                ok = all_ok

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
            actual = h.hexdigest().lower()
            if actual != item.sha256:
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


class CyberRunner:
    def __init__(self, width):
        self.w = width
        self.h = 4
        self.player_x = 6
        self.y = 0.0
        self.vy = 0.0
        self.jumps_used = 0
        self.duck_timer = 0.0
        self.boost_flash = 0.0
        self.crash_timer = 0.0
        self.auto_mode = True
        self.ever_played = False
        self.score = 0.0
        self.best = 0
        self.speed = 23.0
        self.dist = 0.0
        self.next_spawn = 14.0
        self.obstacles = [
            [float(max(20, min(width - 18, 25))), "spike"],
            [float(max(36, min(width - 3, 45))), "pillar"],
        ]  # [x, kind] kind: spike, double, pillar, drone
        self.gems = [
            [float(max(21, min(width - 17, 26))), 1],
            [float(max(37, min(width - 2, 46))), 1],
        ]  # [x, row] row: 1 or 2
        self.particles = []  # [x, y, vx, vy, ch, ttl, color]
        self.stars = [
            (random.uniform(0, width), random.choice([0, 0, 1]), random.choice(["·", "·", "∙", "✦", "✧"]))
            for _ in range(max(7, width // 6))
        ]
        self.stride_t = 0.0
        self.track_phase = 0.0

    def spawn_sparks(self, x, y, count, color):
        for _ in range(count):
            self.particles.append([
                x + random.uniform(-0.8, 0.8),
                y + random.uniform(-0.3, 0.4),
                random.uniform(-9.0, 4.0),
                random.uniform(1.0, 6.0),
                random.choice(["✦", "✧", "·", "°"]),
                random.uniform(0.18, 0.42),
                color,
            ])

    def jump(self, from_user=False):
        if from_user:
            if self.auto_mode:
                self.auto_mode = False
                self.ever_played = True
                self.score = 0.0
                self.crash_timer = 0.0
        if self.crash_timer > 0:
            return
        self.duck_timer = 0.0
        if self.y <= 0.05:
            self.vy = 12.2
            self.jumps_used = 1
            self.spawn_sparks(self.player_x, 0.1, 3, 51)
        elif self.jumps_used < 2:
            self.vy = 10.6
            self.jumps_used = 2
            self.boost_flash = 0.18
            self.spawn_sparks(self.player_x, self.y, 5, 220)

    def duck(self, from_user=False):
        if from_user and self.auto_mode:
            self.auto_mode = False
            self.ever_played = True
            self.score = 0.0
        if self.y > 0.1:
            self.vy = min(self.vy, -15.5)
        else:
            self.duck_timer = 0.36

    def step(self, dt):
        dt = min(dt, 0.05)
        self.stride_t += dt
        self.track_phase += dt * self.speed
        if self.boost_flash > 0:
            self.boost_flash = max(0.0, self.boost_flash - dt)
        if self.duck_timer > 0:
            self.duck_timer = max(0.0, self.duck_timer - dt)
        if self.crash_timer > 0:
            self.crash_timer = max(0.0, self.crash_timer - dt)

        # Parallax stars
        new_stars = []
        for sx, sr, ch in self.stars:
            sx -= dt * (3.2 if sr == 0 else 6.0)
            if sx < 0:
                sx = self.w - 1
                ch = random.choice(["·", "·", "∙", "✦", "✧"])
            new_stars.append((sx, sr, ch))
        self.stars = new_stars

        # Particles
        next_p = []
        for p in self.particles:
            p[0] += p[2] * dt
            p[1] += p[3] * dt
            p[5] -= dt
            if p[5] > 0 and 0 <= p[0] < self.w:
                next_p.append(p)
        self.particles = next_p

        if self.crash_timer > 0:
            return

        # Autopilot reflexes
        if self.auto_mode:
            for ox, kind in self.obstacles:
                dx = ox - self.player_x
                if 1.4 <= dx <= 6.2:
                    if kind == "drone":
                        self.duck(False)
                    elif self.y <= 0.05:
                        self.jump(False)
                    break
            else:
                for gx, grow in self.gems:
                    dx = gx - self.player_x
                    if 1.5 <= dx <= 5.0 and self.y <= 0.05:
                        self.jump(False)
                        break

        # Runner physics
        self.vy -= 36.0 * dt
        self.y += self.vy * dt
        if self.y <= 0.0:
            self.y = 0.0
            self.vy = 0.0
            self.jumps_used = 0
        elif self.y > 2.35:
            self.y = 2.35
            self.vy = min(self.vy, 0.0)

        # Advance world
        move = self.speed * dt
        self.dist += move
        self.score += dt * 18.0
        self.speed = min(35.0, 23.0 + self.score * 0.025)
        if int(self.score) > self.best and not self.auto_mode:
            self.best = int(self.score)

        self.obstacles = [[ox - move, k] for ox, k in self.obstacles if ox - move > -3]
        self.gems = [[gx - move, gr] for gx, gr in self.gems if gx - move > -2]

        self.next_spawn -= move
        if self.next_spawn <= 0:
            kind = random.choices(["spike", "double", "pillar", "drone"], weights=[38, 22, 22, 18])[0]
            self.obstacles.append([float(self.w + 1), kind])
            if random.random() < 0.65:
                gx = float(self.w + (2 if kind in ("spike", "double") else 9))
                grow = 1 if kind == "pillar" else random.choice([1, 2])
                self.gems.append([gx, grow])
            min_gap = max(13.5, self.speed * 0.56)
            self.next_spawn = random.uniform(min_gap, min_gap + 10.0)

        # Player hitbox in grid coords: rows 0(top)..3(ground)
        py_row = 3 - int(round(self.y))
        px_l = self.player_x - 1
        px_r = self.player_x + 1
        ducking = self.duck_timer > 0 and self.y <= 0.05
        p_rows = {3} if ducking else {max(0, py_row - 1), min(3, py_row)}

        # Gem pickup
        kept_gems = []
        for gx, grow in self.gems:
            gcol = int(round(gx))
            if px_l - 1 <= gcol <= px_r + 1 and grow in p_rows:
                self.score += 25.0
                if not self.auto_mode and int(self.score) > self.best:
                    self.best = int(self.score)
                self.spawn_sparks(gx, 3 - grow, 5, 220)
            else:
                kept_gems.append([gx, grow])
        self.gems = kept_gems

        # Obstacle collision
        hit = False
        for ox, kind in self.obstacles:
            ocol = int(round(ox))
            if kind == "spike":
                o_cols, o_rows = {ocol}, {3}
            elif kind == "double":
                o_cols, o_rows = {ocol, ocol + 1}, {3}
            elif kind == "pillar":
                o_cols, o_rows = {ocol}, {2, 3}
            else:  # drone
                o_cols, o_rows = {ocol}, {2}
            if (o_cols & {self.player_x - 1, self.player_x, self.player_x + 1}) and (o_rows & p_rows):
                hit = True
                break

        if hit:
            if self.auto_mode:
                self.jump(False)
            else:
                self.best = max(self.best, int(self.score))
                self.score = 0.0
                self.speed = 23.0
                self.crash_timer = 0.32
                self.obstacles = [o for o in self.obstacles if o[0] > self.player_x + 10]
                self.spawn_sparks(self.player_x, self.y + 0.5, 8, 203)

    def render_rows(self, use_color):
        w = self.w
        grid = [[(" ", None) for _ in range(w)] for _ in range(self.h)]

        def put(r, c, ch, col):
            if 0 <= r < self.h and 0 <= c < w:
                grid[r][c] = (ch, col)

        # Stars
        for sx, sr, ch in self.stars:
            put(sr, int(sx), ch, 239 if ch in ("·", "∙") else 245)

        # Gems
        for gx, grow in self.gems:
            put(grow, int(round(gx)), "◆", 220)

        # Obstacles
        bases = set()
        for ox, kind in self.obstacles:
            c = int(round(ox))
            if kind == "spike":
                put(3, c, "▲", 203)
                bases.add(c)
            elif kind == "double":
                put(3, c, "▲", 203)
                put(3, c + 1, "▲", 203)
                bases.add(c)
                bases.add(c + 1)
            elif kind == "pillar":
                put(2, c, "▓", 203)
                put(3, c, "▓", 196)
                bases.add(c)
            elif kind == "drone":
                put(2, c, "◈", 207)

        # Particles
        for px, py, _, _, ch, _, col in self.particles:
            put(3 - int(round(py)), int(round(px)), ch, col)

        # Runner sprite
        px = self.player_x
        if self.crash_timer > 0:
            for i, ch in enumerate("✦✕✦"):
                put(3, px - 1 + i, ch, 196)
        elif self.duck_timer > 0 and self.y <= 0.05:
            for i, ch in enumerate("▄██"):
                put(3, px - 1 + i, ch, 51)
        elif self.y > 0.15:
            r_low = max(1, 3 - int(round(self.y)))
            r_top = max(0, r_low - 1)
            top_sp = "◢█◣"
            low_sp = "✦▀✦" if self.boost_flash > 0 else " ▀ "
            for i, ch in enumerate(top_sp):
                put(r_top, px - 1 + i, ch, 51)
            for i, ch in enumerate(low_sp):
                if ch != " ":
                    put(r_low, px - 1 + i, ch, 220 if ch == "✦" else 45)
        else:
            stride = int(self.stride_t * 10) % 2
            low_sp = "▀▛▘" if stride == 0 else "▀▜▖"
            for i, ch in enumerate("▄█▄"):
                put(2, px - 1 + i, ch, 51)
            for i, ch in enumerate(low_sp):
                put(3, px - 1 + i, ch, 45)

        # Build styled sky rows
        rows = []
        for r in range(self.h):
            out = []
            cur_col = None
            for ch, col in grid[r]:
                if use_color and col != cur_col:
                    out.append("\x1b[0m" if col is None else f"\x1b[38;5;{col}m")
                    cur_col = col
                out.append(ch)
            if use_color and cur_col is not None:
                out.append("\x1b[0m")
            rows.append("".join(out))

        # Animated neon ground track row
        shift = int(self.track_phase)
        track = []
        cur_col = None
        for c in range(w):
            if c in bases:
                ch, col = "╩", 203
            elif (c + shift) % 9 == 0:
                ch, col = "━", 45
            else:
                ch, col = "═", 238
            if use_color and col != cur_col:
                track.append(f"\x1b[38;5;{col}m")
                cur_col = col
            track.append(ch)
        if use_color:
            track.append("\x1b[0m")
        rows.append("".join(track))
        return rows


def colorize(text, code, use_color):
    if not use_color or code is None:
        return text
    return f"\x1b[38;5;{code}m{text}\x1b[0m"


def fmt_mb(n):
    return f"{n / (1024 * 1024):.1f}"


def fmt_bar(frac, width, use_color, done=False):
    frac = max(0.0, min(1.0, frac))
    full_units = frac * width
    full = int(full_units)
    rem = int((full_units - full) * 8)
    if full >= width:
        filled = "█" * width
        empty = ""
    else:
        mid = BLOCKS[rem] if rem > 0 else ""
        filled = ("█" * full) + mid
        empty = "░" * (width - len(filled))
    if not use_color:
        return filled + empty
    bar_col = 82 if done else 45
    return f"\x1b[38;5;{bar_col}m{filled}\x1b[38;5;238m{empty}\x1b[0m"


def pad_box_line(styled, visible_len, inner_w, use_color):
    pad = max(0, inner_w - visible_len)
    b = "\x1b[38;5;240m│\x1b[0m" if use_color else "│"
    return f"{b} {styled}{' ' * pad} {b}"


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
        cols = os.get_terminal_size(tty_fd).columns if use_tui else 72
    except OSError:
        cols = 72
    if cols < 46:
        use_tui = False
        if tty_fd is not None:
            os.close(tty_fd)
            tty_fd = None

    use_color = use_tui and not NO_COLOR
    box_w = min(max(50, cols - 2), 68)
    inner_w = box_w - 4  # inside "│ " and " │"

    # Shared download coordinator state
    state = {
        "phase": "probing",
        "host_label": "probing...",
        "version": "",
        "release_base": PRIMARY,
        "items": [],
        "done": False,
        "fatal": "",
        "desktop_installed": False,
        "icons_fetched": False,
        "streams": 0,
    }
    state_lock = threading.Lock()

    def write_tty(data):
        if tty_fd is None:
            return
        raw = data.encode("utf-8")
        view = memoryview(raw)
        sent = 0
        while sent < len(raw):
            try:
                n = os.write(tty_fd, view[sent:])
                sent += n
            except BlockingIOError:
                select.select([], [tty_fd], [], 0.05)
            except OSError:
                break

    def download_orchestrator():
        workdir = tempfile.mkdtemp(prefix=".srv-dl-work-", dir=BIN_DIR)
        try:
            primary, alt = race_manifests()
            if not primary:
                with state_lock:
                    state["fatal"] = f"srv: failed to download release manifest from {PRIMARY}"
                    state["done"] = True
                return

            alt_base = alt["base"] if alt else None
            assets = primary["assets"]
            items = []
            cli_meta = assets[CLI_ASSET]
            items.append(AssetProgress(
                "cli", "CLI", CLI_ASSET, os.path.join(BIN_DIR, "srv"),
                cli_meta["sha256"], cli_meta["size"], 2
            ))
            if DESKTOP_ASSET and DESKTOP_ASSET in assets:
                d_meta = assets[DESKTOP_ASSET]
                items.append(AssetProgress(
                    "desktop", "Desktop", DESKTOP_ASSET, os.path.join(BIN_DIR, "srv-desktop"),
                    d_meta["sha256"], d_meta["size"], 4
                ))

            with state_lock:
                state["phase"] = "downloading"
                state["host_label"] = primary["label"]
                state["version"] = primary["version"]
                state["release_base"] = primary["base"]
                state["items"] = items
                state["streams"] = sum(it.streams for it in items)

            def fetch_icons():
                if OS_NAME != "linux" or not any(it.key == "desktop" for it in items):
                    return
                try:
                    os.makedirs(os.path.dirname(ICON_PNG), exist_ok=True)
                    os.makedirs(os.path.dirname(ICON_SVG), exist_ok=True)
                    ok_png = run_curl_file(f"{primary['base']}/srv-desktop.png", ICON_PNG)
                    run_curl_file(f"{primary['base']}/srv-desktop.svg", ICON_SVG)
                    if ok_png:
                        with state_lock:
                            state["icons_fetched"] = True
                except Exception:
                    pass

            with concurrent.futures.ThreadPoolExecutor(max_workers=len(items) + 1) as pool:
                futs = {pool.submit(download_one_asset, it, primary["base"], alt_base, workdir): it for it in items}
                icon_fut = pool.submit(fetch_icons)
                for f, it in futs.items():
                    ok = f.result()
                    if not ok and it.key == "cli":
                        with state_lock:
                            state["fatal"] = f"srv: {it.error}"
                            state["done"] = True
                        return
                icon_fut.result()

            d_item = next((it for it in items if it.key == "desktop"), None)
            if d_item and d_item.verified:
                ver = primary["version"]
                if ver:
                    ver_path = os.path.join(BIN_DIR, ".srv-desktop-version")
                    try:
                        with open(ver_path, "w", encoding="utf-8") as vf:
                            vf.write(ver + "\n")
                    except OSError:
                        pass
                with state_lock:
                    state["desktop_installed"] = True

            with state_lock:
                state["phase"] = "done"
                state["done"] = True
        except Exception as exc:
            with state_lock:
                state["fatal"] = f"srv: installer error: {exc}"
                state["done"] = True
        finally:
            shutil.rmtree(workdir, ignore_errors=True)

    interrupted = [False]

    def on_signal(_signum, _frame):
        interrupted[0] = True
        kill_all_procs()

    signal.signal(signal.SIGINT, on_signal)
    signal.signal(signal.SIGTERM, on_signal)

    worker = threading.Thread(target=download_orchestrator, daemon=True)
    worker.start()

    if not use_tui:
        sys.stdout.write(f"Downloading {CLI_ASSET}" + (f" + {DESKTOP_ASSET}" if DESKTOP_ASSET else "") + "...\n")
        sys.stdout.flush()
        worker.join()
        if interrupted[0]:
            sys.exit(130)
        if state["fatal"]:
            sys.stderr.write(state["fatal"] + "\n")
            sys.exit(1)
        for it in state["items"]:
            if it.verified:
                sys.stdout.write(f"  ✓ {it.asset} ({fmt_mb(it.total)} MB, SHA-256 verified)\n")
        sys.stdout.flush()
    else:
        runner = CyberRunner(inner_w)
        show_game = True
        drawn_lines = 0
        t_start = time.monotonic()
        last_t = t_start
        speed_ewma = 0.0
        last_bytes = 0
        last_speed_t = t_start
        key_buf = b""

        try:
            orig_termios = termios.tcgetattr(tty_fd)
            tty.setcbreak(tty_fd)
            write_tty("\x1b[?25l")

            def read_keys(wait_s):
                nonlocal key_buf, show_game
                r, _, _ = select.select([tty_fd], [], [], max(0.0, wait_s))
                if not r:
                    return
                try:
                    chunk = os.read(tty_fd, 64)
                except OSError as e:
                    if e.errno in (errno.EAGAIN, errno.EWOULDBLOCK):
                        return
                    return
                if not chunk:
                    return
                key_buf += chunk
                while key_buf:
                    if key_buf[0:1] == b"\x03":
                        interrupted[0] = True
                        kill_all_procs()
                        key_buf = key_buf[1:]
                    elif key_buf.startswith(b"\x1b[A"):
                        runner.jump(True)
                        key_buf = key_buf[3:]
                    elif key_buf.startswith(b"\x1b[B"):
                        runner.duck(True)
                        key_buf = key_buf[3:]
                    elif key_buf[0:1] == b"\x1b":
                        if len(key_buf) >= 3:
                            key_buf = key_buf[3:]
                        elif len(key_buf) == 2 and key_buf[1:2] != b"[":
                            key_buf = key_buf[1:]
                        else:
                            break
                    else:
                        b0 = key_buf[0:1]
                        key_buf = key_buf[1:]
                        if b0 in (b" ", b"w", b"W", b"k", b"K"):
                            runner.jump(True)
                        elif b0 in (b"s", b"S", b"j", b"J"):
                            runner.duck(True)
                        elif b0 in (b"q", b"Q"):
                            show_game = not show_game

            def render_frame(final=False):
                nonlocal drawn_lines, speed_ewma, last_bytes, last_speed_t
                now = time.monotonic()
                with state_lock:
                    phase = state["phase"]
                    host_label = state["host_label"]
                    version = state["version"]
                    items = list(state["items"])
                    streams = state["streams"]

                cur_bytes = sum(it.current_bytes() for it in items)
                tot_bytes = sum(it.total for it in items)
                if now - last_speed_t >= 0.15:
                    dt_s = now - last_speed_t
                    inst = max(0.0, (cur_bytes - last_bytes) / dt_s)
                    speed_ewma = inst if speed_ewma == 0 else (0.35 * inst + 0.65 * speed_ewma)
                    last_bytes = cur_bytes
                    last_speed_t = now

                spin = SPINNER[int((now - t_start) * 12) % len(SPINNER)]
                ver_tag = f"v{version}" if version else "latest"
                stream_txt = f" · {streams} streams" if streams else ""
                title_plain = f" SRV {ver_tag} · {host_label}{stream_txt} "
                if len(title_plain) > box_w - 4:
                    title_plain = title_plain[: box_w - 5] + " "
                dash_r = max(1, box_w - 3 - len(title_plain))
                if use_color:
                    top_line = (
                        f"\x1b[38;5;240m╭─\x1b[1;38;5;51m{title_plain}\x1b[0;38;5;240m"
                        + ("─" * dash_r) + "╮\x1b[0m"
                    )
                    sep_line = f"\x1b[38;5;240m├{'─' * (box_w - 2)}┤\x1b[0m"
                    bot_line = f"\x1b[38;5;240m╰{'─' * (box_w - 2)}╯\x1b[0m"
                else:
                    top_line = f"╭─{title_plain}{'─' * dash_r}╮"
                    sep_line = f"├{'─' * (box_w - 2)}┤"
                    bot_line = f"╰{'─' * (box_w - 2)}╯"

                lines = [top_line]
                if show_game:
                    for gr in runner.render_rows(use_color):
                        lines.append(pad_box_line(gr, inner_w, inner_w, use_color))
                    lines.append(sep_line)

                # Progress rows
                if not items:
                    msg = f"{spin} Racing GitHub & Fast Mirror for fastest route..."
                    msg = msg[:inner_w]
                    styled = colorize(spin, 51, use_color) + colorize(msg[1:], 250, use_color)
                    lines.append(pad_box_line(styled, len(msg), inner_w, use_color))
                else:
                    for it in items:
                        got = it.current_bytes()
                        tot = it.total
                        frac = 1.0 if it.verified else (got / tot if tot > 0 else 0.0)
                        pct = int(round(frac * 100))
                        if it.verified:
                            icon_ch, icon_col = "✓", 82
                        elif it.failed:
                            icon_ch, icon_col = "✕", 196
                        else:
                            icon_ch, icon_col = spin, 51

                        right_plain = f" {pct:3d}%  {fmt_mb(got):>4s}/{fmt_mb(tot):>4s} MB" if tot > 0 else f" {fmt_mb(got):>4s} MB"
                        lbl_plain = f"{it.label:<7s}"
                        bar_w = max(8, inner_w - 2 - len(lbl_plain) - 1 - len(right_plain))
                        bar_str = fmt_bar(frac, bar_w, use_color, done=it.verified)
                        row_styled = (
                            f"{colorize(icon_ch, icon_col, use_color)} "
                            f"{colorize(lbl_plain, 252, use_color)} "
                            f"{bar_str}"
                            f"{colorize(right_plain, 247 if not it.verified else 82, use_color)}"
                        )
                        vis_len = 2 + len(lbl_plain) + 1 + bar_w + len(right_plain)
                        lines.append(pad_box_line(row_styled, vis_len, inner_w, use_color))

                # Footer HUD: speed + ETA + game score/controls
                elapsed = now - t_start
                if final and not state["fatal"]:
                    avg_mb = (tot_bytes / max(0.05, elapsed)) / (1024 * 1024)
                    left_p = f"✓ Installed {ver_tag} in {elapsed:.1f}s ({avg_mb:.1f} MB/s)"
                    right_p = f"BEST {runner.best:04d}" if runner.ever_played else "SHA-256 OK"
                    gap = max(1, inner_w - len(left_p) - len(right_p))
                    if len(left_p) + len(right_p) + 1 > inner_w:
                        left_p = left_p[: max(0, inner_w - len(right_p) - 1)]
                        gap = max(1, inner_w - len(left_p) - len(right_p))
                    hud_styled = (
                        colorize(left_p, 82, use_color)
                        + (" " * gap)
                        + colorize(right_p, 220 if runner.ever_played else 82, use_color)
                    )
                    lines.append(pad_box_line(hud_styled, len(left_p) + gap + len(right_p), inner_w, use_color))
                else:
                    spd_mb = speed_ewma / (1024 * 1024)
                    rem_b = max(0, tot_bytes - cur_bytes)
                    eta_s = (rem_b / speed_ewma) if speed_ewma > 1024 and tot_bytes > 0 else 0.0
                    eta_txt = f"ETA {eta_s:.0f}s" if eta_s >= 1.0 else ("ETA <1s" if spd_mb > 0.1 else "...")
                    left_p = f"» {spd_mb:4.1f} MB/s · {eta_txt}" if spd_mb > 0.05 else f"» {phase}..."
                    if runner.auto_mode:
                        right_p = "AUTO [Space] Play · [q] Hide" if show_game else "[q] Show game"
                    else:
                        sc = int(runner.score)
                        right_p = f"[Space/↓] {sc:04d} · HI {runner.best:04d}"
                    if len(left_p) + len(right_p) + 1 > inner_w:
                        right_p = right_p[: max(0, inner_w - len(left_p) - 1)]
                    gap = max(1, inner_w - len(left_p) - len(right_p))
                    hud_styled = (
                        colorize(left_p, 45, use_color)
                        + (" " * gap)
                        + colorize(right_p, 220 if not runner.auto_mode else 245, use_color)
                    )
                    lines.append(pad_box_line(hud_styled, len(left_p) + gap + len(right_p), inner_w, use_color))

                lines.append(bot_line)

                buf = ["\x1b[?2026h"]
                if drawn_lines > 0:
                    buf.append(f"\x1b[{drawn_lines}A\r")
                for ln in lines:
                    buf.append(ln + "\x1b[K\n")
                # Clear leftover lines if user toggled game off
                if len(lines) < drawn_lines:
                    extra = drawn_lines - len(lines)
                    for _ in range(extra):
                        buf.append("\x1b[K\n")
                    buf.append(f"\x1b[{extra}A")
                buf.append("\x1b[?2026l")
                write_tty("".join(buf))
                drawn_lines = len(lines)

            frame_dt = 1.0 / 30.0
            while not state["done"] and not interrupted[0]:
                t0 = time.monotonic()
                dt = t0 - last_t
                last_t = t0
                if show_game:
                    runner.step(dt)
                render_frame(final=False)
                rem = frame_dt - (time.monotonic() - t0)
                read_keys(max(0.005, rem))

            if not interrupted[0] and not state["fatal"]:
                render_frame(final=True)
        finally:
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
        if state["fatal"]:
            sys.stderr.write("\n" + state["fatal"] + "\n")
            sys.exit(1)

    with open(STATE_FILE, "w", encoding="utf-8") as sf:
        sf.write(f"release={state['release_base']}\n")
        sf.write(f"desktop_installed={'true' if state['desktop_installed'] else 'false'}\n")
        sf.write(f"icons_fetched={'true' if state['icons_fetched'] else 'false'}\n")


if __name__ == "__main__":
    main()
PY_SRV_INSTALLER

    while IFS='=' read -r k v; do
        case "$k" in
            release) release="$v" ;;
            desktop_installed) desktop_installed="$v" ;;
            icons_fetched) icons_fetched="$v" ;;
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

    printf 'Downloading %s...\n' "$asset"
    verify_and_install "$asset" "$dest" "$manifest"

    if [ -n "$desktop_asset" ]; then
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

if [ -n "${SRV_JOIN_URL:-}" ]; then
    printf '\nsrv installed at %s\n' "$dest"
    "$dest" join "$SRV_JOIN_URL"
    if "$interactive"; then
        exec "$dest" </dev/tty >/dev/tty
    fi
    exit 0
fi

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
if "$interactive" && [ ! -e "$cfg" ] && [ ! -L "$cfg" ] && ! "$desktop_installed"; then
    "$dest" init </dev/tty >/dev/tty || true
fi

printf '\nSRV CLI installed:     %s\n' "$dest"
if "$desktop_installed"; then
    printf 'SRV Desktop installed: %s\n' "$bin/srv-desktop"
    if [ "$os" = "linux" ]; then
        printf 'Application shortcut and icon installed in menu and Desktop.\n'
    elif [ "$os" = "darwin" ]; then
        printf 'For /Applications installation, SRV-Desktop-macos-arm64.dmg is also available in Releases.\n'
    fi
fi
printf 'Launch: srv-desktop (GUI) or srv (CLI/TUI)\n'
