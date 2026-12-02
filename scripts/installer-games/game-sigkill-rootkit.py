import math
import random
import time

_SENTINEL = object()
_SPARK_BARS = "▁▂▃▄▅▆▇█"

_DEFAULT_THEME = {
    "key": "blackice",
    "name": "BLACK-ICE MAINFRAME",
    "bg": (6, 10, 14),
    "bg2": (10, 16, 22),
    "panel": (12, 20, 28),
    "border": (44, 96, 114),
    "text": (226, 244, 242),
    "muted": (108, 142, 152),
    "accent": (72, 236, 248),
    "accent2": (196, 118, 255),
    "good": (78, 248, 152),
    "warn": (252, 206, 72),
    "bad": (252, 68, 98),
    "gold": (255, 226, 98),
}

# Dynamic topologies per sector: (name, rel_x, rel_y) and edges
_TOPOLOGIES = (
    # Sector 1: 6-node classic diamond
    (
        (
            ("GW", 0.09, 0.50),
            ("WEB", 0.34, 0.24),
            ("DB", 0.34, 0.76),
            ("AUTH", 0.64, 0.24),
            ("CRON", 0.64, 0.76),
            ("VAULT", 0.90, 0.50),
        ),
        ((0, 1), (0, 2), (1, 3), (2, 4), (1, 4), (2, 3), (3, 5), (4, 5)),
    ),
    # Sector 2: 8-node dual-ring mainframe
    (
        (
            ("GW", 0.08, 0.50),
            ("DMZ", 0.27, 0.50),
            ("WEB", 0.45, 0.20),
            ("DB", 0.45, 0.80),
            ("API", 0.65, 0.50),
            ("AUTH", 0.74, 0.20),
            ("CACHE", 0.74, 0.80),
            ("VAULT", 0.92, 0.50),
        ),
        ((0, 1), (1, 2), (1, 3), (2, 4), (3, 4), (2, 5), (3, 6), (4, 5), (4, 6), (5, 7), (6, 7)),
    ),
    # Sector 3+: 9-node Black-Ice Citadel
    (
        (
            ("GW", 0.08, 0.50),
            ("DMZ", 0.26, 0.24),
            ("PROXY", 0.26, 0.76),
            ("WEB", 0.48, 0.20),
            ("API", 0.48, 0.50),
            ("DB", 0.48, 0.80),
            ("AUTH", 0.71, 0.24),
            ("HSM", 0.71, 0.76),
            ("VAULT", 0.92, 0.50),
        ),
        ((0, 1), (0, 2), (1, 3), (1, 4), (2, 4), (2, 5), (3, 6), (4, 6), (4, 7), (5, 7), (6, 8), (7, 8)),
    ),
)

_HEX_TOKENS = (
    "0x7f45", "0x4c46", "ptrace", "0x9090", "sys_io", "0xdead", "chmod0",
    "0xbabe", "fork()", "mmap()", "0xc0de", "setuid", "0xfeed", "pipe2 ",
)


def _clamp(v):
    return 0 if v < 0 else (255 if v > 255 else int(v))


def _rgb(c):
    return (_clamp(c[0]), _clamp(c[1]), _clamp(c[2]))


def _lerp_rgb(c1, c2, t):
    if t <= 0.0:
        return c1
    if t >= 1.0:
        return c2
    return (
        _clamp(c1[0] + (c2[0] - c1[0]) * t),
        _clamp(c1[1] + (c2[1] - c1[1]) * t),
        _clamp(c1[2] + (c2[2] - c1[2]) * t),
    )


def _add_rgb(base, glow, f):
    return (
        _clamp(base[0] + glow[0] * f),
        _clamp(base[1] + glow[1] * f),
        _clamp(base[2] + glow[2] * f),
    )


class Game:
    V2_KEYS = True
    TITLE = "SIGKILL // BLACK-ICE INTRUSION"
    CONTROLS = "[←→↑↓/WASD/1-9] Узел · [Space/Enter] Эксплойт · [z/e] Nice · [x/c] DD-Trap · [r] Рестарт · [?] Легенда"

    def __init__(self, width, height, sfx):
        self.w = max(40, int(width))
        self.h = max(14, int(height))
        self.sfx = sfx

        self.best = 0
        self.score = 0.0
        self.ever_played = False
        self.auto_mode = False
        self.last_input_t = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 51
        self.crashed_after_done = False
        self.crash_timer = 0.0
        self.show_help = False
        self.log_lines = []

        self.theme = {k: (_rgb(v) if isinstance(v, (tuple, list)) and len(v) == 3 else v) for k, v in _DEFAULT_THEME.items()}
        self._ansi_cache = {}
        self._bg_ch = []
        self._bg_fg = []
        self._bg_bg = []

        self.t = 0.0
        self.hitstop_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0

        self.nodes = []
        self.edges = []
        self.adj = {}
        self._edge_pts = {}

        self._compute_layout()
        self._rebuild_bg()
        self._reset_run(initial=True)

    def _compute_layout(self):
        self.wide = self.w >= 110
        self.has_pipe_panel = self.wide and self.h >= 28
        if self.wide:
            self.side_w = max(36, min(56, int(self.w * 0.30)))
            self.ax0 = 1
            self.ax1 = self.w - self.side_w - 2
            self.ay0 = 2
            self.ay1 = (self.h - 10) if self.has_pipe_panel else (self.h - 3)
            self.sx0 = self.ax1 + 2
        else:
            self.side_w = 0
            self.ax0 = 1
            self.ax1 = self.w - 2
            self.ay0 = 2
            self.ay1 = self.h - 4
            self.sx0 = self.w
        self.aw = max(32, self.ax1 - self.ax0 + 1)
        self.ah = max(9, self.ay1 - self.ay0 + 1)
        self.big_cards = self.aw >= 78 and self.ah >= 17

    def set_theme(self, theme):
        if isinstance(theme, dict):
            merged = dict(_DEFAULT_THEME)
            merged.update(theme)
            self.theme = {
                k: (_rgb(v) if isinstance(v, (tuple, list)) and len(v) == 3 else v)
                for k, v in merged.items()
            }
            self._ansi_cache.clear()
            self._rebuild_bg()

    def resize(self, width, height):
        self.w = max(40, int(width))
        self.h = max(14, int(height))
        self._compute_layout()
        self._ansi_cache.clear()
        self._rebuild_bg()
        # Reposition existing nodes cleanly WITHOUT losing sector, ownership, or progress!
        self._layout_nodes()
        self._rebuild_edge_cache()
        if self.nodes:
            nf = self.nodes[self.wd_from]
            nt = self.nodes[self.wd_to]
            self.wd_x = nf["c"] + (nt["c"] - nf["c"]) * self.wd_prog
            self.wd_y = nf["r"] + (nt["r"] - nf["r"]) * self.wd_prog

    def _rebuild_bg(self):
        w, h = self.w, self.h
        th = self.theme
        bg = th["bg"]
        bg2 = th["bg2"]
        panel = th["panel"]
        border = th["border"]
        muted = th["muted"]
        grid_fg = _lerp_rgb(bg, border, 0.25)

        ch_rows = [[" "] * w for _ in range(h)]
        fg_rows = [[None] * w for _ in range(h)]
        bg_rows = [[bg] * w for _ in range(h)]

        # Row 0 & Row h-1 (CPU Sparkline + CRON Countdown)
        for c in range(w):
            bg_rows[0][c] = panel
            bg_rows[h - 1][c] = panel
        if not self.wide and h - 2 >= 1:
            for c in range(w):
                bg_rows[h - 2][c] = bg2

        # Mainframe Topology Map interior & subtle radar ticks
        ax0, ax1, ay0, ay1 = self.ax0, self.ax1, self.ay0, self.ay1
        for r in range(ay0, ay1 + 1):
            frac = abs((r - ay0) / float(max(1, ay1 - ay0)) - 0.5) * 2.0
            row_col = _lerp_rgb(bg, bg2, 0.14 + 0.24 * frac)
            br = bg_rows[r]
            for c in range(ax0, ax1 + 1):
                br[c] = row_col
            if (r - ay0) % 6 == 3:
                for c in range(ax0 + 8, ax1 - 6, 16):
                    ch_rows[r][c] = "┼"
                    fg_rows[r][c] = grid_fg

        # Topology Map Frame
        top_r = ay0 - 1
        bot_r = ay1 + 1
        l_c = ax0 - 1
        r_c = ax1 + 1
        for c in range(l_c, r_c + 1):
            if 0 <= top_r < h:
                ch_rows[top_r][c] = "╭" if c == l_c else ("╮" if c == r_c else "─")
                fg_rows[top_r][c] = border
                bg_rows[top_r][c] = bg2
            if 0 <= bot_r < h:
                ch_rows[bot_r][c] = "╰" if c == l_c else ("╯" if c == r_c else "─")
                fg_rows[bot_r][c] = border
                bg_rows[bot_r][c] = bg2
        for r in range(ay0, ay1 + 1):
            ch_rows[r][l_c] = "│"
            fg_rows[r][l_c] = border
            bg_rows[r][l_c] = bg2
            ch_rows[r][r_c] = "│"
            fg_rows[r][r_c] = border
            bg_rows[r][r_c] = bg2
        map_t = " BLACK-ICE MAINFRAME TOPOLOGY "
        if 0 <= top_r < h and len(map_t) + 4 < self.aw:
            tx = ax0 + 2
            for i, ch in enumerate(map_t):
                ch_rows[top_r][tx + i] = ch
                fg_rows[top_r][tx + i] = th["accent"]

        # Bottom-Left Exploit Pipe Visualizer Panel (wide & tall)
        if self.has_pipe_panel:
            pr0 = ay1 + 2
            pr1 = h - 2
            for r in range(pr0, pr1 + 1):
                for c in range(l_c, r_c + 1):
                    bg_rows[r][c] = panel
                ch_rows[r][l_c] = "│"
                fg_rows[r][l_c] = border
                ch_rows[r][r_c] = "│"
                fg_rows[r][r_c] = border
            for c in range(l_c, r_c + 1):
                ch_rows[pr0][c] = "╭" if c == l_c else ("╮" if c == r_c else "─")
                fg_rows[pr0][c] = border
                ch_rows[pr1][c] = "╰" if c == l_c else ("╯" if c == r_c else "─")
                fg_rows[pr1][c] = border
            pt = " EXPLOIT PIPE & HEX STREAM "
            for i, ch in enumerate(pt):
                if l_c + 2 + i < r_c:
                    ch_rows[pr0][l_c + 2 + i] = ch
                    fg_rows[pr0][l_c + 2 + i] = th["gold"]

        # Right Live Process Tree & Intrusion Log Panel (wide)
        if self.wide:
            sx0 = self.sx0
            sw = w - sx0
            for r in range(1, h - 1):
                for c in range(sx0, w):
                    bg_rows[r][c] = panel
                ch_rows[r][sx0] = "│"
                fg_rows[r][sx0] = border
                ch_rows[r][w - 1] = "│"
                fg_rows[r][w - 1] = border
            for c in range(sx0, w):
                ch_rows[1][c] = "╭" if c == sx0 else ("╮" if c == w - 1 else "─")
                fg_rows[1][c] = border
                ch_rows[h - 2][c] = "╰" if c == sx0 else ("╯" if c == w - 1 else "─")
                fg_rows[h - 2][c] = border
            rt = " KERNEL PSTREE & TELEMETRY "
            tx = sx0 + max(2, (sw - len(rt)) // 2)
            for i, ch in enumerate(rt):
                if sx0 < tx + i < w - 1:
                    ch_rows[1][tx + i] = ch
                    fg_rows[1][tx + i] = th["gold"]
            div_rows = [12, 20] if h >= 30 else ([10, 16] if h >= 22 else [])
            for dr in div_rows:
                if 3 < dr < h - 4:
                    ch_rows[dr][sx0] = "├"
                    fg_rows[dr][sx0] = border
                    ch_rows[dr][w - 1] = "┤"
                    fg_rows[dr][w - 1] = border
                    for c in range(sx0 + 1, w - 1):
                        ch_rows[dr][c] = "─"
                        fg_rows[dr][c] = _lerp_rgb(panel, muted, 0.45)

        self._bg_ch = ch_rows
        self._bg_fg = fg_rows
        self._bg_bg = bg_rows

    def _log(self, txt, col):
        c = self.theme.get(col, self.theme["text"]) if isinstance(col, str) else _rgb(col)
        self.log_lines.insert(0, (txt, c))
        if len(self.log_lines) > 12:
            del self.log_lines[12:]

    def _set_delta(self, key, txt, col):
        self.deltas[key] = [txt, col, 1.35]

    @staticmethod
    def _bresenham(x0, y0, x1, y1, max_steps=320):
        pts = []
        dx = abs(x1 - x0)
        dy = -abs(y1 - y0)
        sx = 1 if x0 < x1 else -1
        sy = 1 if y0 < y1 else -1
        err = dx + dy
        x, y = x0, y0
        for _ in range(max_steps):
            pts.append((x, y))
            if x == x1 and y == y1:
                break
            e2 = 2 * err
            if e2 >= dy:
                err += dy
                x += sx
            if e2 <= dx:
                err += dx
                y += sy
        return pts

    def _layout_nodes(self):
        pad_x = 9 if self.big_cards else 6
        pad_y = 3 if self.big_cards else 2
        x_lo = self.ax0 + pad_x
        x_hi = max(x_lo + 4, self.ax1 - pad_x)
        y_lo = self.ay0 + pad_y
        y_hi = max(y_lo + 2, self.ay1 - pad_y)
        for nd in self.nodes:
            nd["c"] = int(round(x_lo + nd["rx"] * (x_hi - x_lo)))
            nd["r"] = int(round(y_lo + nd["ry"] * (y_hi - y_lo)))

    def _rebuild_edge_cache(self):
        self._edge_pts = {}
        max_steps = self.w + self.h + 32
        for u, v in self.edges:
            nu, nv = self.nodes[u], self.nodes[v]
            pts = self._bresenham(nu["c"], nu["r"], nv["c"], nv["r"], max_steps)
            self._edge_pts[(u, v)] = pts

    def _build_network(self):
        topo_idx = min(len(_TOPOLOGIES) - 1, max(0, self.sector - 1))
        node_specs, edge_specs = _TOPOLOGIES[topo_idx]
        self.nodes = []
        for idx, (nm, rx, ry) in enumerate(node_specs):
            self.nodes.append({
                "idx": idx,
                "name": nm,
                "rx": rx,
                "ry": ry,
                "r": self.ay0 + 2,
                "c": self.ax0 + 6,
                "prog": 1.0 if idx == 0 else 0.0,
                "owned": (idx == 0),
                "oom_t": 0.0,
                "noise": 0.0,
            })
        self.edges = list(edge_specs)
        self.adj = {i: [] for i in range(len(self.nodes))}
        for u, v in self.edges:
            self.adj[u].append(v)
            self.adj[v].append(u)
        self._layout_nodes()
        self._rebuild_edge_cache()

        self.vault_idx = len(self.nodes) - 1
        self.selected = 1
        self.active_node = None
        self.nice_mode = False
        self.dd_cd = 0.0
        self.dd_deny_t = 0.0

        self.wd_from = self.vault_idx
        self.wd_to = self.adj[self.vault_idx][0]
        self.wd_prog = 0.0
        self.wd_stun = 0.0
        self.wd_x = float(self.nodes[self.wd_from]["c"])
        self.wd_y = float(self.nodes[self.wd_from]["r"])
        self.radar_ang = 0.0

        self.cron_node = 1
        self.cron_t = 5.2
        self.cron_wait = 0.0

    def _reset_run(self, initial=False):
        self.state = "PLAYING"  # PLAYING | GAMEOVER
        self.score = 0.0
        self.sector = 1
        self.vaults = 0
        self.ghost_streak = 0
        self.max_ghost = 0
        self.alert = 6.0
        self.trace_rate = 0.0
        self.cpu_hist = [0.14] * max(260, self.w)
        self.hist_t = 0.0
        self.particles = []
        self.popups = []
        self.deltas = {}
        self.crash_timer = 0.0
        self._build_network()
        self.log_lines = []
        self._log("Connected to GW [1] — Breach VAULT to advance!", "accent")
        self._log("Exploit CRON green nodes for 0% TRACE stealth!", "good")
        if not initial:
            self._log("Session reset — Black-Ice Sector 1 live", "gold")

    def _sparks(self, x, y, count, rgb0, rgb1=(40, 20, 65)):
        if len(self.particles) > 90:
            count = max(1, count // 2)
        for _ in range(count):
            ttl = random.uniform(0.18, 0.44)
            self.particles.append([
                x + random.uniform(-0.8, 0.8),
                y + random.uniform(-0.4, 0.4),
                random.uniform(-16.0, 16.0),
                random.uniform(-6.0, 6.0),
                random.choice(("✦", "✧", "*", "·", "+")),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _popup(self, x, y, txt, rgb):
        # Always push popups clear of node card top borders!
        px = max(float(self.ax0 + 1), min(float(self.ax1 - len(txt) - 1), float(x)))
        py = max(float(self.ay0), min(float(self.ay1 - 1), float(y)))
        self.popups.append([px, py, txt, 0.90, rgb])

    def _shake(self, dur, mag=1.0):
        self.shake_t = max(self.shake_t, dur)
        self.shake_mag = max(self.shake_mag, mag)

    def _is_reachable(self, idx):
        if not (0 <= idx < len(self.nodes)):
            return False
        if self.nodes[idx]["owned"]:
            return False
        return any(self.nodes[nb]["owned"] for nb in self.adj[idx])

    def _first_reachable(self):
        for i in range(1, len(self.nodes)):
            if self._is_reachable(i):
                return i
        return None

    def _move_spatial(self, dx, dy):
        cur = self.nodes[self.selected]
        best_i = None
        best_score = 1e9
        for i, nd in enumerate(self.nodes):
            if i == self.selected or i == 0:
                continue
            vx = float(nd["c"] - cur["c"])
            vy = float(nd["r"] - cur["r"]) * 2.2
            dot = vx * dx + vy * dy
            if dot <= 1.0:
                continue
            dist = math.hypot(vx, vy)
            # Penalize nodes off-axis from desired direction
            perp = abs(vx * dy - vy * dx)
            sc = dist + perp * 1.45
            if sc < best_score:
                best_score = sc
                best_i = i
        if best_i is not None:
            self.selected = best_i
            self.sfx.play("select")
        else:
            # Wrap smoothly among non-GW nodes if at edge
            step = 1 if (dx > 0 or dy > 0) else -1
            n_inner = len(self.nodes) - 1
            if n_inner > 0:
                self.selected = 1 + ((self.selected - 1 + step) % n_inner)
                self.sfx.play("select")

    def _trigger_exploit(self):
        idx = self.selected
        n = self.nodes[idx]
        if self.active_node == idx:
            self.active_node = None
            self.sfx.play("select")
            self._log(f"Pipe detached from [{n['name']}] — TRACE cooling down", "accent")
            return
        if n["owned"]:
            self.sfx.play("select")
            self._log(f"[{n['name']}] is already ROOTED — pick an OPEN node!", "muted")
            self._popup(n["c"] - 5, n["r"] - 3, "ALREADY ROOT", self.theme["muted"])
            return
        if not self._is_reachable(idx):
            self.sfx.play("select")
            self._log(f"ROUTE BLOCKED: Root a node adjacent to [{n['name']}] first!", "warn")
            self._popup(n["c"] - 6, n["r"] - 3, "ROUTE BLOCKED!", self.theme["warn"])
            return
        self.active_node = idx
        if self.cron_node == idx:
            self.sfx.play("laser")
            self._log(f"CRON MASK active on [{n['name']}] ({self.cron_t:.1f}s) — 0% TRACE!", "good")
            self._popup(n["c"] - 5, n["r"] - 3, "CRON MASK!", self.theme["good"])
        else:
            self.sfx.play("select")
            m = "NICE -n 19" if self.nice_mode else "RAW BRUTE"
            self._log(f"Piping exploit -> [{n['name']}] ({m})", "accent" if self.nice_mode else "warn")
            self._popup(n["c"] - 5, n["r"] - 3, f"EXEC {n['name']}", self.theme["warn"])

    def _deploy_dd(self):
        if self.dd_cd > 0.0:
            self.dd_deny_t = 0.45
            self.sfx.play("select")
            self._log(f"DD OOM-Trap cooling down ({self.dd_cd:.1f}s left)", "muted")
            return
        idx = self.selected
        if idx == 0:
            self.dd_deny_t = 0.45
            self.sfx.play("select")
            self._log("Cannot trap [GW] — WATCHDOG never enters gateway!", "warn")
            return
        self.dd_cd = 5.5
        n = self.nodes[idx]
        n["oom_t"] = 5.0
        self._sparks(n["c"], n["r"], 14, self.theme["accent2"], self.theme["accent"])
        self.border_flash = 0.16
        self.border_flash_col = 135
        if math.hypot((self.wd_x - n["c"]) * 0.5, self.wd_y - n["r"]) <= 6.5 or self.wd_to == idx:
            self.wd_stun = max(self.wd_stun, 4.0)
            self.hitstop_t = 0.042
            self._shake(0.20, 1.1)
            self.sfx.play("boost")
            self._log(f"dd if=/dev/zero -> WATCHDOG OOM-STUNNED at [{n['name']}]!", "accent2")
            self._popup(n["c"] - 5, n["r"] - 3, "OOM STUN 4s!", self.theme["accent2"])
        else:
            self.sfx.play("deflect")
            self._log(f"dd OOM decoy armed on [{n['name']}] (5.0s)", "accent2")
            self._popup(n["c"] - 4, n["r"] - 3, "DD ARMED!", self.theme["accent2"])

    def on_key(self, action):
        self.last_input_t = time.monotonic()
        if action == "help":
            self.show_help = not self.show_help
            self.sfx.play("select")
            return
        if self.show_help:
            if action in ("esc", "space", "enter"):
                self.show_help = False
                self.sfx.play("select")
            return
        if action == "restart":
            self.ever_played = True
            self.sfx.play("select")
            self._reset_run(initial=False)
            return

        self.ever_played = True
        if self.state == "GAMEOVER":
            if action in ("space", "enter", "action"):
                self.sfx.play("select")
                self._reset_run(initial=False)
            return

        if action == "left":
            self._move_spatial(-1.0, 0.0)
        elif action == "right":
            self._move_spatial(1.0, 0.0)
        elif action in ("up", "jump"):
            self._move_spatial(0.0, -1.0)
        elif action == "down":
            self._move_spatial(0.0, 1.0)
        elif action in ("1", "2", "3", "4", "5", "6", "7", "8", "9"):
            ni = int(action) - 1
            if 0 <= ni < len(self.nodes):
                self.selected = ni
                self.sfx.play("select")
        elif action in ("space", "enter"):
            self._trigger_exploit()
        elif action == "action":
            self.nice_mode = not self.nice_mode
            self.sfx.play("slowmo")
            lbl = "NICE -n 19 (STEALTH)" if self.nice_mode else "RAW BRUTE (FAST)"
            self._log(f"Exploit priority -> {lbl}", "accent" if self.nice_mode else "warn")
            n = self.nodes[self.selected]
            self._popup(n["c"] - 5, n["r"] - 3, "NICE -n 19" if self.nice_mode else "RAW BRUTE", self.theme["accent"] if self.nice_mode else self.theme["warn"])
        elif action == "slow":
            self._deploy_dd()

    def _pick_wd_target(self, cur):
        target = None
        if self.active_node is not None and self.active_node != self.cron_node:
            target = self.active_node
        else:
            best_n = 0.20
            for i, nd in enumerate(self.nodes):
                if nd["noise"] > best_n:
                    best_n = nd["noise"]
                    target = i
        if target is not None and target != cur:
            q = [(cur, None)]
            seen = {cur}
            head = 0
            while head < len(q):
                u, first_hop = q[head]
                head += 1
                for v in self.adj[u]:
                    if v in seen:
                        continue
                    hop = v if first_hop is None else first_hop
                    if v == target:
                        return hop
                    seen.add(v)
                    q.append((v, hop))
        cands = [v for v in self.adj[cur] if v != 0] or self.adj[cur]
        return random.choice(cands)

    def _crack_node(self, idx):
        nd = self.nodes[idx]
        masked = (self.cron_node == idx)
        nd["owned"] = True
        nd["prog"] = 1.0
        nd["noise"] = 0.0
        self.active_node = None
        if masked or self.alert < 35.0:
            self.ghost_streak += 1
            self.max_ghost = max(self.max_ghost, self.ghost_streak)

        if idx == self.vault_idx:
            self.vaults += 1
            stealth_bonus = int(max(0.0, 100.0 - self.alert) * 2.8)
            mult = 1.0 + min(1.5, self.ghost_streak * 0.15)
            pts = int((500 + self.sector * 160 + stealth_bonus) * mult)
            self.score += pts
            self.best = max(self.best, int(self.score))
            self._set_delta("score", f"+{pts}", self.theme["gold"])
            self.sector += 1
            self.alert = max(5.0, self.alert * 0.35)
            self.hitstop_t = 0.062
            self._shake(0.30, 1.5)
            self.border_flash = 0.28
            self.border_flash_col = 82
            self._sparks(nd["c"], nd["r"], 24, self.theme["good"], self.theme["accent"])
            self.sfx.play("win")
            self._log(f"VAULT BREACHED! +{pts} (GHOST x{max(1, self.ghost_streak)}) -> SECTOR {self.sector}", "good")
            self._popup(nd["c"] - 8, nd["r"] - 3, f"VAULT +{pts}!", self.theme["good"])
            self._build_network()
        else:
            pts = int((120 + self.sector * 30) * (1.35 if masked else 1.0))
            self.score += pts
            self.best = max(self.best, int(self.score))
            self._set_delta("score", f"+{pts}", self.theme["good"])
            self.hitstop_t = 0.028
            self._shake(0.12, 0.7)
            self.border_flash = 0.14
            self.border_flash_col = 51
            self._sparks(nd["c"], nd["r"], 12, self.theme["good"], self.theme["accent"])
            self.sfx.play("coin")
            self._log(f"ROOTED [{nd['name']}] +{pts}" + (" (CRON STEALTH!)" if masked else ""), "good")
            self._popup(nd["c"] - 5, nd["r"] - 3, f"ROOT +{pts}", self.theme["good"])
            nxt = self._first_reachable()
            if nxt is not None:
                self.selected = nxt

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, float(dt)))
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.dd_deny_t = max(0.0, self.dd_deny_t - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t <= 0.0:
            self.shake_mag = 0.0

        for k in list(self.deltas.keys()):
            self.deltas[k][2] -= dt
            if self.deltas[k][2] <= 0.0:
                del self.deltas[k]

        if self.show_help or self.state == "GAMEOVER":
            return

        if self.hitstop_t > 0.0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        self.dd_cd = max(0.0, self.dd_cd - dt)
        self.wd_stun = max(0.0, self.wd_stun - dt)
        self.radar_ang = (self.radar_ang + dt * 4.4) % (2.0 * math.pi)

        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0.0 and self.ax0 <= p[0] <= self.ax1 and self.ay0 <= p[1] <= self.ay1
        ]
        self.popups = [[p[0], p[1] - dt * 1.1, p[2], p[3] - dt, p[4]] for p in self.popups if p[3] - dt > 0.0]

        # CRON Mask rotation with explicit expiry warning!
        if self.cron_node is not None:
            prev_t = self.cron_t
            self.cron_t -= dt
            if prev_t > 1.2 >= self.cron_t and self.active_node == self.cron_node:
                self._log(f"WARN: CRON mask on [{self.nodes[self.cron_node]['name']}] ending in 1.2s!", "warn")
            if self.cron_t <= 0.0 or self.nodes[self.cron_node]["owned"]:
                old_n = self.nodes[self.cron_node]["name"]
                if self.active_node == self.cron_node and not self.nodes[self.cron_node]["owned"]:
                    self._log(f"CRON expired on [{old_n}] — pipe now noisy!", "bad")
                self.cron_node = None
                self.cron_wait = 1.0
        else:
            self.cron_wait -= dt
            if self.cron_wait <= 0.0:
                unowned = [i for i in range(1, len(self.nodes)) if not self.nodes[i]["owned"]]
                if unowned:
                    reach = [i for i in unowned if self._is_reachable(i)]
                    self.cron_node = random.choice(reach if reach else unowned)
                    self.cron_t = 5.2
                    self._log(f"CRON window opened on [{self.nodes[self.cron_node]['name']}] (5.2s)", "good")

        for nd in self.nodes:
            nd["oom_t"] = max(0.0, nd["oom_t"] - dt)
            nd["noise"] = max(0.0, nd["noise"] - dt * 0.25)

        # Active exploit pipe progression
        cur_load = 0.14
        if self.active_node is not None:
            nd = self.nodes[self.active_node]
            if nd["owned"]:
                self.active_node = None
                self.trace_rate = -11.5
            else:
                masked = (self.cron_node == self.active_node)
                diff = 1.65 if self.active_node == self.vault_idx else (1.15 if self.active_node >= len(self.nodes) - 3 else 0.88)
                spd = 0.45 / diff
                if masked:
                    spd *= 1.75
                elif self.nice_mode:
                    spd *= 0.64
                nd["prog"] = min(1.0, nd["prog"] + spd * dt)
                if masked:
                    cur_load = 0.28
                    self.trace_rate = 0.0
                    nd["noise"] = max(0.0, nd["noise"] - dt * 0.4)
                else:
                    noise_rate = 0.22 if self.nice_mode else 0.72
                    alert_rate = 4.0 if self.nice_mode else 12.5
                    self.trace_rate = alert_rate
                    nd["noise"] = min(1.0, nd["noise"] + noise_rate * dt)
                    self.alert = min(100.0, self.alert + alert_rate * dt)
                    cur_load = 0.46 if self.nice_mode else 0.92
                if random.random() < 0.24:
                    col = self.theme["good"] if masked else (self.theme["accent"] if self.nice_mode else self.theme["warn"])
                    self._sparks(nd["c"], nd["r"], 1, col, self.theme["border"])
                if nd["prog"] >= 1.0:
                    self._crack_node(self.active_node)
        else:
            if self.alert < 99.9:
                self.trace_rate = -11.5 if self.alert > 0.1 else 0.0
                self.alert = max(0.0, self.alert - dt * 11.5)

        # WATCHDOG Daemon patrolling edges
        if self.wd_stun <= 0.0:
            wd_spd = 0.48 + self.sector * 0.07 + (self.alert * 0.0035)
            self.wd_prog += dt * wd_spd
            if self.wd_prog >= 1.0:
                self.wd_prog = 0.0
                arrived = self.wd_to
                self.wd_from = arrived
                if self.nodes[arrived]["oom_t"] > 0.0:
                    self.wd_stun = 4.0
                    self.nodes[arrived]["oom_t"] = 0.0
                    self.score += 100
                    self.best = max(self.best, int(self.score))
                    self._set_delta("score", "+100", self.theme["accent2"])
                    self.hitstop_t = 0.042
                    self._shake(0.18, 1.0)
                    self.border_flash = 0.18
                    self.border_flash_col = 135
                    self._sparks(self.nodes[arrived]["c"], self.nodes[arrived]["r"], 14, self.theme["accent2"], self.theme["accent"])
                    self.sfx.play("boost")
                    self._log(f"WATCHDOG caught in OOM trap at [{self.nodes[arrived]['name']}] +100!", "accent2")
                    self._popup(self.nodes[arrived]["c"] - 5, self.nodes[arrived]["r"] - 3, "WD OOM +100!", self.theme["accent2"])
                elif self.active_node == arrived and self.cron_node != arrived:
                    self.active_node = None
                    self.ghost_streak = 0
                    self.nodes[arrived]["prog"] = max(0.0, self.nodes[arrived]["prog"] - 0.35)
                    self.alert = min(100.0, self.alert + 32.0)
                    self.hitstop_t = 0.048
                    self._shake(0.24, 1.35)
                    self.border_flash = 0.24
                    self.border_flash_col = 196
                    self._sparks(self.nodes[arrived]["c"], self.nodes[arrived]["r"], 14, self.theme["gold"], self.theme["bad"])
                    self.sfx.play("deflect")
                    self._set_delta("trace", "+32%", self.theme["bad"])
                    self._log(f"SIGKILL INTERCEPT at [{self.nodes[arrived]['name']}]! TRACE +32%!", "bad")
                    self._popup(self.nodes[arrived]["c"] - 6, self.nodes[arrived]["r"] - 3, "SIGKILL +32%!", self.theme["bad"])
                self.wd_to = self._pick_wd_target(arrived)

        nf = self.nodes[self.wd_from]
        nt = self.nodes[self.wd_to]
        self.wd_x = nf["c"] + (nt["c"] - nf["c"]) * self.wd_prog
        self.wd_y = nf["r"] + (nt["r"] - nf["r"]) * self.wd_prog

        # Full-width CPU Sparkline history (never truncated at 64!)
        self.hist_t += dt
        if self.hist_t >= 0.08:
            self.hist_t = 0.0
            val = max(0.05, min(1.0, cur_load + self.alert * 0.004 + random.uniform(-0.07, 0.07)))
            self.cpu_hist.append(val)
            max_len = max(260, self.w)
            if len(self.cpu_hist) > max_len:
                del self.cpu_hist[: len(self.cpu_hist) - max_len]

        if self.alert >= 99.9:
            self.best = max(self.best, int(self.score))
            self.state = "GAMEOVER"
            self.crash_timer = 0.55
            self.border_flash = 0.30
            self.border_flash_col = 196
            self.sfx.play("crash")
            self._log("TRACE HIT 100% — SIGKILL: CONNECTION TERMINATED!", "bad")

    def render(self, use_color):
        w, h = self.w, self.h
        th = self.theme
        ch_rows = [r[:] for r in self._bg_ch]
        fg_rows = [r[:] for r in self._bg_fg]
        bg_rows = [r[:] for r in self._bg_bg]

        ax0, ax1, ay0, ay1 = self.ax0, self.ax1, self.ay0, self.ay1
        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0.0 else 0
        sh_y = int(round(random.uniform(-0.5 * self.shake_mag, 0.5 * self.shake_mag))) if self.shake_t > 0.0 else 0

        def put_map(r, c, ch, fg, bg_ov=None):
            rr = r + sh_y
            cc = c + sh_x
            if ay0 <= rr <= ay1 and ax0 <= cc <= ax1:
                ch_rows[rr][cc] = ch
                fg_rows[rr][cc] = fg
                if bg_ov is not None:
                    bg_rows[rr][cc] = bg_ov

        def put_map_str(r, c, s, fg, bg_ov=None):
            rr = r + sh_y
            if not (ay0 <= rr <= ay1):
                return
            cr = ch_rows[rr]
            fr = fg_rows[rr]
            br = bg_rows[rr]
            bc = c + sh_x
            for i, ch in enumerate(s):
                cc = bc + i
                if ax0 <= cc <= ax1:
                    cr[cc] = ch
                    fr[cc] = fg
                    if bg_ov is not None:
                        br[cc] = bg_ov

        def put_ui(r, c, s, fg, bg_ov=None):
            if not (0 <= r < h):
                return
            cr = ch_rows[r]
            fr = fg_rows[r]
            br = bg_rows[r]
            for i, ch in enumerate(s):
                cc = c + i
                if 0 <= cc < w:
                    cr[cc] = ch
                    fr[cc] = fg
                    if bg_ov is not None:
                        br[cc] = bg_ov

        def stamp_glow(r0, c0, rgb, rad_r, rad_c, strength=0.28):
            if not use_color:
                return
            rr0 = r0 + sh_y
            cc0 = c0 + sh_x
            r_min = max(ay0, rr0 - rad_r)
            r_max = min(ay1, rr0 + rad_r)
            c_min = max(ax0, cc0 - rad_c)
            c_max = min(ax1, cc0 + rad_c)
            inv_r2 = 1.0 / max(1.0, float(rad_r * rad_r))
            inv_c2 = 1.0 / max(1.0, float(rad_c * rad_c))
            for rr in range(r_min, r_max + 1):
                dr2 = (rr - rr0) * (rr - rr0) * inv_r2
                br = bg_rows[rr]
                for cc in range(c_min, c_max + 1):
                    d2 = dr2 + (cc - cc0) * (cc - cc0) * inv_c2
                    if d2 < 1.0:
                        br[cc] = _add_rgb(br[cc], rgb, (1.0 - d2) * strength)

        pulse = 0.5 + 0.5 * math.sin(self.t * 9.0)

        # 1. Cached Network Edges with Live Packet Streams!
        for (u, v), pts in self._edge_pts.items():
            nu, nv = self.nodes[u], self.nodes[v]
            both_owned = nu["owned"] and nv["owned"]
            is_pipe = (self.active_node is not None and ((u == self.active_node and nv["owned"]) or (v == self.active_node and nu["owned"])))
            is_wd_wire = (self.wd_stun <= 0.0 and ((u == self.wd_from and v == self.wd_to) or (v == self.wd_from and u == self.wd_to)))
            if is_pipe:
                masked = (self.cron_node == self.active_node)
                ecol = th["good"] if masked else (th["accent"] if self.nice_mode else th["warn"])
            elif is_wd_wire:
                ecol = th["bad"]
            elif both_owned:
                ecol = _lerp_rgb(th["border"], th["good"], 0.65)
            else:
                ecol = _lerp_rgb(th["bg2"], th["border"], 0.72)

            n_pts = max(1, len(pts))
            p0 = int((self.t * 18.0) % n_pts)
            p1 = (p0 + n_pts // 2) % n_pts
            for i, (lx, ly) in enumerate(pts):
                if i > 0:
                    dx = lx - pts[i - 1][0]
                    dy = ly - pts[i - 1][1]
                    ch = "─" if dy == 0 else ("│" if dx == 0 else ("╲" if (dx * dy > 0) else "╱"))
                else:
                    ch = "─"
                if is_pipe and (i == p0 or i == p1):
                    put_map(ly, lx, "●", (255, 255, 255))
                elif is_wd_wire and i == p0:
                    put_map(ly, lx, "▸", th["gold"])
                else:
                    put_map(ly, lx, ch, ecol)

        # 2. Rotating WATCHDOG Sweep Radar Beam (drawn under cards so cards stay crisp!)
        wdr, wdc = int(round(self.wd_y)), int(round(self.wd_x))
        if self.wd_stun <= 0.0:
            radar_col = _lerp_rgb(th["bg2"], th["bad"], 0.55)
            for step_r in range(2, 7):
                rx = int(round(self.wd_x + math.cos(self.radar_ang) * step_r * 1.9))
                ry = int(round(self.wd_y + math.sin(self.radar_ang) * step_r * 0.85))
                put_map(ry, rx, "·" if step_r > 4 else "∘", radar_col)
            for ai in range(12):
                a = 2.0 * math.pi * ai / 12.0
                put_map(int(round(self.wd_y + 2.8 * math.sin(a))), int(round(self.wd_x + 5.8 * math.cos(a))), "·", radar_col)

        # 3. Sparks
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            put_map(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))

        # 4. Crisp Host Node Cards (PROGRESS ALWAYS VISIBLE even during CRON & OOM!)
        for i, nd in enumerate(self.nodes):
            r, c = nd["r"], nd["c"]
            is_sel = (i == self.selected)
            is_act = (i == self.active_node)
            is_cron = (i == self.cron_node)
            is_oom = (nd["oom_t"] > 0.0)
            is_wd_tgt = (i == self.wd_to and self.wd_stun <= 0.0)
            reach = self._is_reachable(i)

            if is_oom:
                col = th["accent2"]
            elif is_cron:
                col = th["good"]
            elif nd["owned"]:
                col = _lerp_rgb(th["good"], th["accent"], 0.35)
            elif is_act:
                col = th["accent"] if self.nice_mode else th["warn"]
            elif reach:
                col = th["accent"]
            else:
                col = th["muted"]

            card_bg = _lerp_rgb(th["bg"], th["panel"], 0.85 if is_sel else 0.55)
            if is_cron or is_act or is_sel:
                stamp_glow(r, c, col, 2, 7, 0.22 + (0.08 * pulse if is_sel else 0.0))

            tl, tr, bl, br, hz, vt = ("╔", "╗", "╚", "╝", "═", "║") if is_sel else ("┌", "┐", "└", "┘", "─", "│")
            bcol = th["gold"] if is_sel else col

            if self.big_cards:
                # 15x5 detailed node card: title, ALWAYS-VISIBLE progress bar, status/timer row!
                bw = 15
                x0 = max(ax0, min(ax1 - bw + 1, c - bw // 2))
                head = f"[{i + 1}] {nd['name']}"
                top_s = tl + hz + head[: bw - 4] + hz * max(0, bw - 3 - len(head[: bw - 4])) + tr
                put_map_str(r - 2, x0, top_s, bcol, bg_ov=card_bg)
                put_map_str(r - 2, x0 + 2, head[: bw - 4], (255, 255, 255) if is_sel else col, bg_ov=card_bg)

                # Line -1: Progress bar (NEVER hidden by CRON or OOM!)
                if nd["owned"]:
                    mid1 = " ROOT ACCESS "
                    m1c = th["good"]
                elif nd["prog"] > 0.005 or is_act:
                    pct = int(round(nd["prog"] * 100))
                    fl = int(round(nd["prog"] * 8))
                    mid1 = f" {'▓' * fl}{'░' * (8 - fl)} {pct:2d}%"
                    m1c = th["good"] if is_cron else (th["accent"] if self.nice_mode else th["warn"])
                elif reach:
                    mid1 = " [OPEN NODE] "
                    m1c = th["accent"]
                elif i == self.vault_idx:
                    mid1 = " LOCKED VAULT"
                    m1c = th["bad"]
                else:
                    mid1 = "   LOCKED    "
                    m1c = th["muted"]
                put_map_str(r - 1, x0, vt + mid1[: bw - 2].ljust(bw - 2) + vt, bcol, bg_ov=card_bg)
                put_map_str(r - 1, x0 + 1, mid1[: bw - 2].ljust(bw - 2), m1c, bg_ov=card_bg)

                # Line 0: Live countdown timers (CRON / OOM / NOISE)
                if is_cron:
                    mid2 = f" CRON {self.cron_t:3.1f}s !"
                    m2c = th["good"]
                elif is_oom:
                    mid2 = f" OOM  {nd['oom_t']:3.1f}s !"
                    m2c = th["accent2"]
                elif nd["noise"] > 0.05:
                    mid2 = f" NOISE {int(nd['noise'] * 100):3d}%  "
                    m2c = th["warn"]
                else:
                    mid2 = " IDLE · SAFE " if not nd["owned"] else " PIVOT READY "
                    m2c = th["muted"]
                put_map_str(r, x0, vt + mid2[: bw - 2].ljust(bw - 2) + vt, bcol, bg_ov=card_bg)
                put_map_str(r, x0 + 1, mid2[: bw - 2].ljust(bw - 2), m2c, bg_ov=card_bg)

                # Line +1: Action / Watchdog threat strip
                if is_wd_tgt:
                    mid3 = " ! WD TARGET "
                    m3c = th["bad"]
                elif is_act:
                    mid3 = " >> PIPING << "
                    m3c = th["gold"]
                elif is_sel:
                    mid3 = " [Space]PIPE "
                    m3c = th["gold"]
                else:
                    mid3 = "             "
                    m3c = th["muted"]
                put_map_str(r + 1, x0, vt + mid3[: bw - 2].ljust(bw - 2) + vt, bcol, bg_ov=card_bg)
                put_map_str(r + 1, x0 + 1, mid3[: bw - 2].ljust(bw - 2), m3c, bg_ov=card_bg)

                put_map_str(r + 2, x0, bl + hz * (bw - 2) + br, bcol, bg_ov=card_bg)
            else:
                # Compact 11x3 card (still shows progress + CRON/OOM countdown simultaneously!)
                bw = 11
                x0 = max(ax0, min(ax1 - bw + 1, c - bw // 2))
                head = f"{i + 1}:{nd['name'][:5]}"
                put_map_str(r - 1, x0, tl + head.center(bw - 2, hz) + tr, bcol, bg_ov=card_bg)
                if nd["owned"]:
                    m_s = "  ROOT   "
                    mc = th["good"]
                elif nd["prog"] > 0.005 or is_act:
                    fl = int(round(nd["prog"] * 5))
                    m_s = f"{'▓' * fl}{'░' * (5 - fl)} {int(nd['prog'] * 100):2d}%"
                    mc = th["good"] if is_cron else (th["accent"] if self.nice_mode else th["warn"])
                else:
                    m_s = "  OPEN   " if reach else "  LOCK   "
                    mc = th["accent"] if reach else th["muted"]
                put_map_str(r, x0, vt + m_s[: bw - 2].ljust(bw - 2) + vt, bcol, bg_ov=card_bg)
                put_map_str(r, x0 + 1, m_s[: bw - 2].ljust(bw - 2), mc, bg_ov=card_bg)
                ft = f"CRON{self.cron_t:.0f}s" if is_cron else (f"OOM{nd['oom_t']:.0f}s" if is_oom else ("!WD!" if is_wd_tgt else ""))
                put_map_str(r + 1, x0, bl + ft.center(bw - 2, hz) + br, th["bad"] if is_wd_tgt else bcol, bg_ov=card_bg)

        # 5. Roaming WATCHDOG Daemon (offset onto top-right rim if perched right on a node card!)
        wd_draw_r, wd_draw_c = wdr, wdc
        if self.wd_prog < 0.16 or self.wd_prog > 0.84:
            wd_draw_r = max(ay0, wdr - (2 if self.big_cards else 1))
            wd_draw_c = min(ax1 - 3, wdc + (6 if self.big_cards else 4))
        if self.wd_stun > 0.0:
            stamp_glow(wd_draw_r, wd_draw_c, th["accent2"], 2, 4, 0.34)
            put_map_str(wd_draw_r, wd_draw_c - 2, f"✕ZZ{self.wd_stun:.0f}", th["accent2"])
        else:
            stamp_glow(wd_draw_r, wd_draw_c, th["bad"], 2, 4, 0.40 + 0.12 * pulse)
            put_map_str(wd_draw_r, wd_draw_c - 2, "◈[WD]", th["bad"], bg_ov=_lerp_rgb(th["bg"], th["bad"], 0.25))

        # 6. Popups
        for px, py, txt, ttl, rgb in self.popups:
            ri = max(ay0, min(ay1, int(round(py))))
            ci = max(ax0, min(ax1 - len(txt), int(round(px))))
            put_map_str(ri, ci, txt, _lerp_rgb(th["muted"], rgb, min(1.0, ttl * 2.0)))

        # Row 0 Top HUD (with live TRACE trend rate!)
        al_i = int(round(self.alert))
        al_col = th["bad"] if al_i >= 70 else (th["warn"] if al_i >= 40 else th["good"])
        tr_arrow = f"▲+{self.trace_rate:.1f}/s" if self.trace_rate > 0.1 else (f"▼{self.trace_rate:.1f}/s" if self.trace_rate < -0.1 else "─0.0/s")
        tr_d = self.deltas.get("trace")
        mode_s = "NICE -n 19" if self.nice_mode else "RAW BRUTE"
        dd_s = "DD:READY" if self.dd_cd <= 0.05 else f"DD:{self.dd_cd:.1f}s"
        left_h = f"TRACE {al_i:3d}% {tr_arrow}" + (f" {tr_d[0]}" if tr_d else "")
        put_ui(0, 1, left_h, al_col)
        c_pos = 1 + len(left_h) + 2
        put_ui(0, c_pos, f"[{mode_s}]", th["accent"] if self.nice_mode else th["warn"])
        c_pos += len(mode_s) + 4
        put_ui(0, c_pos, f"[{dd_s}]", th["bad"] if self.dd_deny_t > 0.0 else (th["accent2"] if self.dd_cd <= 0.05 else th["muted"]))
        c_pos += len(dd_s) + 4
        put_ui(0, c_pos, f"GHOST x{max(1, self.ghost_streak)}", th["good"] if self.ghost_streak >= 2 else th["muted"])

        right_h = f"SECTOR {self.sector} ({len(self.nodes)} NODES) · SCORE {int(self.score):06d} · BEST {self.best:06d}"
        put_ui(0, max(c_pos + 12, w - len(right_h) - 1), right_h, th["gold"])

        # Bottom-Left Exploit Pipe Visualizer (wide & tall)
        if self.has_pipe_panel:
            pr = ay1 + 3
            pw = self.aw - 2
            if self.active_node is not None:
                an = self.nodes[self.active_node]
                masked = (self.cron_node == self.active_node)
                filt = "cron-mask (0% TRACE)" if masked else ("nice -n 19 (+4%/s)" if self.nice_mode else "raw-brute (+12.5%/s)")
                bw = max(12, min(28, pw - 42))
                fl = int(round(an["prog"] * bw))
                pcol = th["good"] if masked else (th["accent"] if self.nice_mode else th["warn"])
                put_ui(pr, ax0 + 1, f"$ ssh-pivot [GW] ══▸ [{an['name']}]  │  {filt}"[:pw], pcol)
                put_ui(pr + 1, ax0 + 1, f"  PAYLOAD [{'█' * fl}{'░' * (bw - fl)}] {int(an['prog']*100):3d}%  │  NOISE {int(an['noise']*100):3d}%"[:pw], pcol)
                # Animated hex stream
                off = int(self.t * 10) % len(_HEX_TOKENS)
                hx = " ".join(_HEX_TOKENS[(off + k) % len(_HEX_TOKENS)] for k in range(14))
                put_ui(pr + 3, ax0 + 1, f"  STREAM  > {hx}"[:pw], th["muted"])
                put_ui(pr + 4, ax0 + 1, "  [Space] Detach to cool TRACE  ·  [z/e] Toggle NICE  ·  [x/c] DD-Trap"[:pw], th["accent"])
            else:
                sn = self.nodes[self.selected]
                st_str = "OWNED (ROOT)" if sn["owned"] else ("OPEN — READY TO PIPE" if self._is_reachable(self.selected) else "LOCKED — ROOT ADJACENT FIRST")
                put_ui(pr, ax0 + 1, f"$ idle · cursor=[{self.selected + 1}] {sn['name']} ({st_str})"[:pw], th["accent"])
                put_ui(pr + 1, ax0 + 1, f"  TRACE COOLING: {al_i:3d}% ({tr_arrow})  ·  VAULT: [{self.vault_idx + 1}] {self.nodes[self.vault_idx]['name']}"[:pw], th["good"] if al_i < 40 else th["warn"])
                route_s = " ──▸ ".join(f"[{nd['idx'] + 1}]{nd['name']}" for nd in self.nodes[:6])
                put_ui(pr + 2, ax0 + 1, f"  TOPOLOGY: {route_s}"[:pw], th["border"])
                put_ui(pr + 3, ax0 + 1, "  [↑↓←→/1-9] Select Node  ·  [Space] Pipe Exploit  ·  [x/c] Arm DD OOM-Trap"[:pw], th["muted"])

        # Right Live Process Tree & Intrusion Log (wide)
        if self.wide:
            sx = self.sx0 + 2
            sw = w - sx - 2
            put_ui(2, sx, "PID   PROCESS        STATE", th["gold"])
            put_ui(3, sx, "1     systemd        [BLACK-ICE ONLINE]"[:sw], th["muted"])
            wd_st = f"OOM STUN {self.wd_stun:.1f}s" if self.wd_stun > 0.0 else f"HUNT -> {self.nodes[self.wd_to]['name']}"
            put_ui(4, sx, f"├─42  watchdogd      [{wd_st}]"[:sw], th["accent2"] if self.wd_stun > 0.0 else th["bad"])
            cr_st = f"MASK {self.nodes[self.cron_node]['name']} {self.cron_t:.1f}s" if self.cron_node is not None else f"ROTATING {self.cron_wait:.1f}s"
            put_ui(5, sx, f"├─88  crond          [{cr_st}]"[:sw], th["good"] if self.cron_node is not None else th["muted"])
            if self.active_node is not None:
                an = self.nodes[self.active_node]
                ep_st = f"{an['name']} {int(an['prog']*100)}% {'NICE' if self.nice_mode else 'RAW'}"
                ep_c = th["accent"] if self.nice_mode else th["warn"]
            else:
                ep_st = "IDLE (COOLING)"
                ep_c = th["muted"]
            put_ui(6, sx, f"├─199 exploit_pipe   [{ep_st}]"[:sw], ep_c)
            armed = [nd for nd in self.nodes if nd["oom_t"] > 0.0]
            dd_st = f"{armed[0]['name']} {armed[0]['oom_t']:.1f}s" if armed else ("READY [x/c]" if self.dd_cd <= 0.05 else f"CD {self.dd_cd:.1f}s")
            put_ui(7, sx, f"├─214 dd_oom_trap    [{dd_st}]"[:sw], th["accent2"] if armed or self.dd_cd <= 0.05 else th["muted"])
            owned_cnt = sum(1 for nd in self.nodes if nd["owned"])
            put_ui(8, sx, f"└─307 rootkit_pivot  [{owned_cnt}/{len(self.nodes)} NODES]"[:sw], th["good"])

            # Trace Gauge
            tw = max(8, min(18, sw - 15))
            tf = min(tw, int(round((self.alert / 100.0) * tw)))
            put_ui(10, sx, f"TRACE [{'█' * tf}{'░' * (tw - tf)}] {al_i:3d}%"[:sw], al_col)

            sec2 = 13 if h >= 30 else 11
            if sec2 + 6 < h - 3:
                put_ui(sec2, sx, "INTRUSION TELEMETRY", th["gold"])
                put_ui(sec2 + 1, sx, f"SECTOR : {self.sector}  ·  VAULTS: {self.vaults}"[:sw], th["text"])
                put_ui(sec2 + 2, sx, f"GHOST  : x{max(1, self.ghost_streak)} (MAX x{max(1, self.max_ghost)})"[:sw], th["good"])
                sc_d = self.deltas.get("score")
                put_ui(sec2 + 3, sx, (f"SCORE  : {int(self.score):06d}" + (f" {sc_d[0]}" if sc_d else ""))[:sw], th["gold"])
                put_ui(sec2 + 4, sx, f"RATE   : TRACE {tr_arrow} · {mode_s}"[:sw], al_col)
                put_ui(sec2 + 5, sx, "KEYS: [1-9]Node [Space]Pipe [z]Nice"[:sw], th["muted"])

            log_top = 21 if h >= 30 else 17
            if log_top < h - 3:
                put_ui(log_top, sx, "INTRUSION LOG", th["gold"])
                avail = max(1, (h - 2) - (log_top + 1))
                for li, (ltxt, lcol) in enumerate(self.log_lines[:avail]):
                    col = lcol if li == 0 else _lerp_rgb(th["muted"], lcol, max(0.35, 1.0 - li * 0.13))
                    put_ui(log_top + 1 + li, sx, (("▸ " if li == 0 else "  ") + ltxt)[:sw], col)
        else:
            if self.log_lines:
                ltxt, lcol = self.log_lines[0]
                put_ui(h - 2, 1, f"▸ {ltxt}"[: w - 2], lcol)

        # Row h-1: VISIBLE Full-Width CPU Sparkline + CRON Countdown Rail!
        cron_tag = f" CRON:{self.nodes[self.cron_node]['name']} {self.cron_t:3.1f}s " if self.cron_node is not None else f" CRON:WAIT {self.cron_wait:3.1f}s "
        prefix = " CPU:"
        spark_w = max(8, w - len(prefix) - len(cron_tag))
        hist_slice = self.cpu_hist[-spark_w:]
        if len(hist_slice) < spark_w:
            hist_slice = [0.12] * (spark_w - len(hist_slice)) + hist_slice
        put_ui(h - 1, 0, prefix, th["accent"])
        cr_b = ch_rows[h - 1]
        fr_b = fg_rows[h - 1]
        for i, v in enumerate(hist_slice[:spark_w]):
            c = len(prefix) + i
            if c < w:
                cr_b[c] = _SPARK_BARS[min(7, max(0, int(v * 7.99)))]
                fr_b[c] = th["bad"] if v > 0.72 else (th["warn"] if v > 0.45 else th["good"])
        cron_bg = _lerp_rgb(th["panel"], th["good"], 0.25) if self.cron_node is not None else th["panel"]
        put_ui(h - 1, w - len(cron_tag), cron_tag, th["good"] if self.cron_node is not None else th["muted"], bg_ov=cron_bg)

        # Overlays
        if self.state == "GAMEOVER":
            self._draw_gameover_overlay(ch_rows, fg_rows, bg_rows)
        if self.show_help:
            self._draw_help_overlay(ch_rows, fg_rows, bg_rows)

        return self._encode_rows(ch_rows, fg_rows, bg_rows, use_color)

    def _draw_box(self, ch_rows, fg_rows, bg_rows, r0, c0, bh, bw, title, border_col, fill_bg):
        h, w = self.h, self.w
        for r in range(r0, min(h, r0 + bh)):
            for c in range(c0, min(w, c0 + bw)):
                bg_rows[r][c] = fill_bg
                ch_rows[r][c] = " "
                fg_rows[r][c] = self.theme["text"]
        for c in range(c0, min(w, c0 + bw)):
            if 0 <= r0 < h:
                ch_rows[r0][c] = "╔" if c == c0 else ("╗" if c == c0 + bw - 1 else "═")
                fg_rows[r0][c] = border_col
            rb = r0 + bh - 1
            if 0 <= rb < h:
                ch_rows[rb][c] = "╚" if c == c0 else ("╝" if c == c0 + bw - 1 else "═")
                fg_rows[rb][c] = border_col
        for r in range(r0 + 1, min(h, r0 + bh - 1)):
            if 0 <= c0 < w:
                ch_rows[r][c0] = "║"
                fg_rows[r][c0] = border_col
            if 0 <= c0 + bw - 1 < w:
                ch_rows[r][c0 + bw - 1] = "║"
                fg_rows[r][c0 + bw - 1] = border_col
        if title:
            t = f" {title} "
            tc = c0 + max(1, (bw - len(t)) // 2)
            for i, ch in enumerate(t):
                if c0 < tc + i < c0 + bw - 1 and 0 <= r0 < h:
                    ch_rows[r0][tc + i] = ch
                    fg_rows[r0][tc + i] = self.theme["gold"]

    def _put_box_line(self, ch_rows, fg_rows, r, c, txt, fg):
        if not (0 <= r < self.h):
            return
        for i, ch in enumerate(txt):
            cc = c + i
            if 0 <= cc < self.w:
                ch_rows[r][cc] = ch
                fg_rows[r][cc] = fg

    def _draw_gameover_overlay(self, ch_rows, fg_rows, bg_rows):
        th = self.theme
        bw = min(self.w - 4, 58)
        bh = min(self.h - 4, 12)
        c0 = max(1, (self.w - bw) // 2)
        r0 = max(1, (self.h - bh) // 2)
        self._draw_box(ch_rows, fg_rows, bg_rows, r0, c0, bh, bw, "SIGKILL // CONNECTION TERMINATED", th["bad"], th["panel"])
        lines = [
            ("Black-Ice TRACE reached 100% — rootkit session purged.", th["bad"]),
            (f"Final Score : {int(self.score):06d}   (Best: {self.best:06d})", th["gold"]),
            (f"Sector      : {self.sector}   Vaults Breached: {self.vaults}", th["text"]),
            (f"Max Ghost   : x{max(1, self.max_ghost)} stealth multiplier", th["good"]),
            ("", th["text"]),
            ("Press [r] or [Space] to open a fresh intrusion tunnel!", th["accent"]),
        ]
        for i, (txt, col) in enumerate(lines):
            if r0 + 2 + i < r0 + bh - 1:
                self._put_box_line(ch_rows, fg_rows, r0 + 2 + i, c0 + 3, txt[: bw - 6], col)

    def _draw_help_overlay(self, ch_rows, fg_rows, bg_rows):
        th = self.theme
        bw = min(self.w - 4, 72)
        bh = min(self.h - 2, 17)
        c0 = max(1, (self.w - bw) // 2)
        r0 = max(1, (self.h - bh) // 2)
        self._draw_box(ch_rows, fg_rows, bg_rows, r0, c0, bh, bw, "SIGKILL // BLACK-ICE INTRUSION LEGEND", th["accent"], th["panel"])
        lines = [
            ("GOAL: Pivot from [1] GW across OPEN nodes and breach VAULT!", th["gold"]),
            ("CONTROLS:", th["accent"]),
            ("  [Arrows/WASD/hjkl] 2D Node Select   [1-9] Direct Node Jump", th["text"]),
            ("  [Space/Enter] Attach / Detach Exploit Pipe (Idle cools TRACE!)", th["text"]),
            ("  [z/e/f] Toggle NICE -n 19 (quiet) vs RAW BRUTE (fast/loud)", th["text"]),
            ("  [x/c] Deploy dd OOM-Trap (stuns WATCHDOG 4s)   [r] Restart", th["text"]),
            ("TACTICS & SYMBOLS:", th["accent"]),
            ("  CRON (Green) : 0% TRACE & 1.75x speed while countdown lasts!", th["good"]),
            ("  ◈[WD]        : Crimson WATCHDOG hunts noisy pipes (+32% TRACE!)", th["bad"]),
            ("  OOM (Violet) : Armed dd trap freezes WATCHDOG on arrival (+100)", th["accent2"]),
            ("Press [?], [Esc], or [Space] to return to the mainframe.", th["muted"]),
        ]
        for i, (txt, col) in enumerate(lines):
            if r0 + 2 + i < r0 + bh - 1:
                self._put_box_line(ch_rows, fg_rows, r0 + 2 + i, c0 + 3, txt[: bw - 6], col)

    def _encode_rows(self, ch_rows, fg_rows, bg_rows, use_color):
        if not use_color:
            return ["".join(r) for r in ch_rows]
        w, h = self.w, self.h
        cache = self._ansi_cache
        if len(cache) > 8192:
            cache.clear()
        out_rows = []
        for r in range(h):
            cr = ch_rows[r]
            fr = fg_rows[r]
            br = bg_rows[r]
            out = []
            app = out.append
            cur_fg = _SENTINEL
            cur_bg = _SENTINEL
            run_start = 0
            for c in range(w):
                fg = fr[c]
                bg = br[c]
                if fg is not cur_fg or bg is not cur_bg:
                    if fg != cur_fg or bg != cur_bg:
                        if c > run_start:
                            app("".join(cr[run_start:c]))
                        run_start = c
                        key = (fg, bg)
                        esc = cache.get(key)
                        if esc is None:
                            b0, b1, b2 = bg
                            if fg is None:
                                esc = f"\x1b[39;48;2;{b0};{b1};{b2}m"
                            else:
                                esc = f"\x1b[38;2;{fg[0]};{fg[1]};{fg[2]};48;2;{b0};{b1};{b2}m"
                            cache[key] = esc
                        app(esc)
                        cur_fg = fg
                        cur_bg = bg
            if w > run_start:
                app("".join(cr[run_start:w]))
            app("\x1b[0m")
            out_rows.append("".join(out))
        return out_rows
