import math
import random
import time

_SENTINEL = object()

_CYAN = (45, 240, 255)
_CYAN_HI = (195, 255, 255)
_CYAN_LO = (18, 92, 128)
_CRIM = (255, 58, 108)
_CRIM_HI = (255, 200, 218)
_CRIM_LO = (128, 22, 52)

_DEFAULT_THEME = {
    "key": "ikaruga",
    "name": "POLARITY MATRIX",
    "bg": (7, 9, 18),
    "bg2": (12, 16, 30),
    "panel": (15, 20, 36),
    "border": (54, 84, 128),
    "text": (236, 244, 255),
    "muted": (124, 146, 182),
    "accent": (45, 240, 255),
    "accent2": (255, 58, 108),
    "good": (108, 248, 158),
    "warn": (255, 212, 78),
    "bad": (255, 68, 108),
    "gold": (255, 226, 98),
}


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
    TITLE = "POLARITY MATRIX // KINETIC"
    CONTROLS = "[←→↑↓/WASD] Полет · [Space] Смена CYAN/CRIM · [1/2] Выбор · [Enter/x] Разряд · [r] Рестарт · [?] Легенда"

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
        self.bpm = 128.0
        self.beat_period = 60.0 / self.bpm
        self.beat_phase = 0.0
        self.beat_idx = 0
        self.beat_flash = 0.0
        self.hitstop_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0

        self._compute_layout()
        self._rebuild_bg()
        self._reset_run(initial=True)

    def _compute_layout(self):
        self.wide = self.w >= 110
        if self.wide:
            self.side_w = max(32, min(46, int(self.w * 0.26)))
            self.ax0 = 1
            self.ax1 = self.w - self.side_w - 2
            self.ay0 = 2
            self.ay1 = self.h - 3
            self.sx0 = self.ax1 + 2
        else:
            self.side_w = 0
            self.ax0 = 1
            self.ax1 = self.w - 2
            self.ay0 = 2
            self.ay1 = self.h - 4
            self.sx0 = self.w
        self.aw = max(24, self.ax1 - self.ax0 + 1)
        self.ah = max(8, self.ay1 - self.ay0 + 1)
        self.front_x = self.ax0 + int(self.aw * 0.62)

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
        old_ax0, old_aw = self.ax0, max(1, self.aw)
        old_ay0, old_ah = self.ay0, max(1, self.ah)
        self.w = max(40, int(width))
        self.h = max(14, int(height))
        self._compute_layout()
        self._ansi_cache.clear()
        self._rebuild_bg()

        def rx(x):
            rel = (x - old_ax0) / float(old_aw)
            return max(self.ax0 + 2.0, min(self.ax1 - 2.0, self.ax0 + rel * self.aw))

        def ry(y):
            rel = (y - old_ay0) / float(old_ah)
            return max(self.ay0 + 1.0, min(self.ay1 - 1.0, self.ay0 + rel * self.ah))

        self.px = min(float(self.front_x - 2), rx(self.px))
        self.py = ry(self.py)
        for e in self.enemies:
            e[0] = rx(e[0])
            e[1] = ry(e[1])
        for b in self.bullets:
            b[0] = rx(b[0])
            b[1] = ry(b[1])
        for s in self.shots:
            s[0] = rx(s[0])
            s[1] = ry(s[1])
        for sw in self.sweeps:
            sw[0] = max(self.ay0 + 1, min(self.ay1 - 1, int(round(ry(sw[0])))))

    def _rebuild_bg(self):
        w, h = self.w, self.h
        th = self.theme
        bg = th["bg"]
        bg2 = th["bg2"]
        panel = th["panel"]
        border = th["border"]
        muted = th["muted"]
        front_fg = _lerp_rgb(bg, border, 0.42)

        ch_rows = [[" "] * w for _ in range(h)]
        fg_rows = [[None] * w for _ in range(h)]
        bg_rows = [[bg] * w for _ in range(h)]

        # Row 0 & Bottom beat rail
        for c in range(w):
            bg_rows[0][c] = panel
            bg_rows[h - 1][c] = panel
        if not self.wide and h - 2 >= 1:
            for c in range(w):
                bg_rows[h - 2][c] = bg2

        # Clean smooth arena rows (NO alternating per-column bg breaks -> silky RLE!)
        ax0, ax1, ay0, ay1 = self.ax0, self.ax1, self.ay0, self.ay1
        for r in range(ay0, ay1 + 1):
            frac = abs((r - ay0) / float(max(1, ay1 - ay0)) - 0.5) * 2.0
            row_col = _lerp_rgb(bg, bg2, 0.12 + 0.25 * frac)
            br = bg_rows[r]
            for c in range(ax0, ax1 + 1):
                br[c] = row_col
            # Subtle frontline divider between player & enemy sector
            if r % 2 == 0 and ax0 < self.front_x < ax1:
                ch_rows[r][self.front_x] = "┆"
                fg_rows[r][self.front_x] = front_fg

        # Matrix outer frame with subtle column ruler ticks on top/bottom border
        top_r = ay0 - 1
        bot_r = ay1 + 1
        l_c = ax0 - 1
        r_c = ax1 + 1
        for c in range(l_c, r_c + 1):
            if 0 <= top_r < h:
                ch = "╭" if c == l_c else ("╮" if c == r_c else ("┬" if c == self.front_x else ("┴" if (c - l_c) % 12 == 0 else "─")))
                ch_rows[top_r][c] = ch
                fg_rows[top_r][c] = border
                bg_rows[top_r][c] = bg2
            if 0 <= bot_r < h:
                ch = "╰" if c == l_c else ("╯" if c == r_c else ("┴" if c == self.front_x else ("┬" if (c - l_c) % 12 == 0 else "─")))
                ch_rows[bot_r][c] = ch
                fg_rows[bot_r][c] = border
                bg_rows[bot_r][c] = bg2
        for r in range(ay0, ay1 + 1):
            ch_rows[r][l_c] = "├" if (r - ay0) % 6 == 3 else "│"
            fg_rows[r][l_c] = border
            bg_rows[r][l_c] = bg2
            ch_rows[r][r_c] = "┤" if (r - ay0) % 6 == 3 else "│"
            fg_rows[r][r_c] = border
            bg_rows[r][r_c] = bg2

        # Frontline label embedded cleanly in top border
        if self.aw >= 48 and 0 <= top_r < h:
            lbl = " FRONTLINE "
            lx = max(ax0 + 2, min(ax1 - len(lbl) - 1, self.front_x - len(lbl) // 2))
            for i, ch in enumerate(lbl):
                ch_rows[top_r][lx + i] = ch
                fg_rows[top_r][lx + i] = muted

        # Right Telemetry Panel (wide screens)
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
            title = " IKARUGA TELEMETRY "
            tx = sx0 + max(2, (sw - len(title)) // 2)
            for i, ch in enumerate(title):
                if sx0 < tx + i < w - 1:
                    ch_rows[1][tx + i] = ch
                    fg_rows[1][tx + i] = th["gold"]
            div_rows = [10, 19, 25] if h >= 32 else ([9, 16] if h >= 22 else [])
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
        if len(self.log_lines) > 10:
            del self.log_lines[10:]

    def _set_delta(self, key, txt, col):
        self.deltas[key] = [txt, col, 1.3]

    def _reset_run(self, initial=False):
        mid_y = self.ay0 + self.ah * 0.5
        span_y = max(2.0, self.ah * 0.28)
        self.state = "PLAYING"  # PLAYING | GAMEOVER
        self.px = self.ax0 + max(6.0, self.aw * 0.16)
        self.py = mid_y
        self.vx = 0.0
        self.vy = 0.0
        self.dir_x = 0.0
        self.dir_y = 0.0
        self.hold_x = 0.0
        self.hold_y = 0.0

        self.polarity = 0  # 0 = CYAN, 1 = CRIMSON
        self.hp = 4
        self.max_hp = 4
        self.invuln_t = 1.0
        self.score = 0.0
        self.chain = 0
        self.max_chain = 0
        self.triple_unlocked = False
        self.wave = 1
        self.kills = 0
        self.burst_charge = 0.48
        self.burst_deny_t = 0.0
        self.spawn_t = 0.55
        self.boss_warn_t = 0.0
        self.cause_of_death = ""

        self.sync_flips = 0
        self.sync_hits = 0
        self.last_sync_grade = "READY"
        self.deltas = {}

        # enemies: [x, y, hp, max_hp, pol, kind, fire_cd, phase, flash]
        self.enemies = [
            [self.ax1 - 6.0, max(self.ay0 + 2.0, mid_y - span_y), 3, 3, 0, "drone", 0.4, 0.0, 0.0],
            [self.ax1 - 9.0, min(self.ay1 - 2.0, mid_y + span_y), 3, 3, 1, "drone", 0.7, 1.8, 0.0],
            [self.ax1 - 14.0, mid_y, 5, 5, 0, "weaver", 0.6, 3.1, 0.0],
        ]
        # bullets: [x, y, vx, vy, pol, grazed]
        self.bullets = []
        # sweeps: [center_row, pol, warn_t, fire_t]
        self.sweeps = []
        # shots: [x, y, vx, pol, power]
        self.shots = []
        # beams: [pts, pol, ttl, max_ttl]
        self.beams = []
        # rings: [ox, oy, r, pol, ttl, max_ttl]
        self.rings = []
        self.particles = []
        self.popups = []
        self.crash_timer = 0.0

        self.log_lines = []
        self._log("MATCH color to ABSORB · OPPOSITE deals x2!", _CYAN)
        self._log("Flip [Space] on 128 BPM beat -> BEAT SYNC!", self.theme["gold"])
        if not initial:
            self._log("Matrix reset — Wave 1 engaged!", self.theme["good"])

    def _sparks(self, x, y, count, rgb0, rgb1=(45, 25, 75)):
        if len(self.particles) > 120:
            count = max(1, count // 2)
        for _ in range(count):
            ttl = random.uniform(0.16, 0.40)
            self.particles.append([
                x + random.uniform(-0.8, 0.8),
                y + random.uniform(-0.4, 0.4),
                random.uniform(-18.0, 18.0),
                random.uniform(-7.0, 7.0),
                random.choice(("✦", "✧", "*", "·", "+")),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _popup(self, x, y, txt, rgb):
        px = max(float(self.ax0 + 1), min(float(self.ax1 - len(txt) - 1), float(x)))
        py = max(float(self.ay0 + 1), min(float(self.ay1 - 1), float(y)))
        self.popups.append([px, py, txt, 0.80, rgb])

    def _shake(self, dur, mag=1.0):
        self.shake_t = max(self.shake_t, dur)
        self.shake_mag = max(self.shake_mag, mag)

    @staticmethod
    def _bresenham(x0, y0, x1, y1, max_steps=340):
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

    def _beat_dist(self):
        return min(self.beat_phase, 1.0 - self.beat_phase)

    def _set_polarity(self, new_pol):
        if new_pol == self.polarity:
            return
        self.polarity = new_pol
        col = _CYAN if self.polarity == 0 else _CRIM
        hi = _CYAN_HI if self.polarity == 0 else _CRIM_HI
        bd = self._beat_dist()
        self.sync_flips += 1
        self.rings.append([self.px, self.py, 1.5, self.polarity, 0.26, 0.26])
        self.border_flash = 0.14 if bd <= 0.26 else 0.08
        self.border_flash_col = 51 if self.polarity == 0 else 197
        pname = "CYAN" if self.polarity == 0 else "CRIMSON"
        if bd <= 0.13:
            self.sync_hits += 1
            self.last_sync_grade = "PERFECT"
            self.burst_charge = min(1.0, self.burst_charge + 0.22)
            pts = 60 + min(15, self.chain) * 6
            self.score += pts
            self._set_delta("score", f"+{pts}", self.theme["gold"])
            self._sparks(self.px, self.py, 10, hi, col)
            self.sfx.play("deflect")
            self._log(f"PERFECT BEAT SYNC -> {pname}! +{pts} & +22% PWR", self.theme["gold"])
            self._popup(self.px + 2, self.py - 1.2, "PERFECT SYNC!", self.theme["gold"])
        elif bd <= 0.26:
            self.sync_hits += 1
            self.last_sync_grade = "GOOD"
            self.burst_charge = min(1.0, self.burst_charge + 0.14)
            pts = 35 + min(12, self.chain) * 4
            self.score += pts
            self._set_delta("score", f"+{pts}", hi)
            self._sparks(self.px, self.py, 7, hi, col)
            self.sfx.play("deflect")
            self._log(f"GOOD BEAT SYNC -> {pname}! +{pts}", col)
            self._popup(self.px + 2, self.py - 1.2, "BEAT SYNC!", hi)
        else:
            self.last_sync_grade = "OFF-BEAT"
            self._sparks(self.px, self.py, 4, hi, col)
            self.sfx.play("select")
            self._log(f"Switched core -> {pname}", col)

    def _fire_counter_burst(self):
        if self.burst_charge < 0.45:
            self.burst_deny_t = 0.45
            self.sfx.play("select")
            pct = int(self.burst_charge * 100)
            self._log(f"Counter-Burst needs 45% PWR (now {pct}%)", "muted")
            self._popup(self.px + 2, self.py - 1.2, f"NEED 45% ({pct}%)", self.theme["muted"])
            return
        spent = self.burst_charge
        self.burst_charge = 0.0
        pol = self.polarity
        col = _CYAN if pol == 0 else _CRIM
        hi = _CYAN_HI if pol == 0 else _CRIM_HI

        absorbed = 0
        kept_b = []
        for b in self.bullets:
            if b[4] == pol:
                absorbed += 1
                self._sparks(b[0], b[1], 3, hi, col)
            else:
                kept_b.append(b)
        self.bullets = kept_b

        targets = sorted(
            [e for e in self.enemies if e[2] > 0],
            key=lambda e: (0 if e[4] != pol else 1, abs(e[0] - self.px) + abs(e[1] - self.py) * 2.0),
        )[:6]

        cx, cy = self.px, self.py
        beam_pts = []
        max_steps = self.w + self.h + 32
        dmg = 5 if spent >= 0.90 else 3
        for t in targets:
            bonus = 2 if t[4] != pol else 1
            t[2] -= dmg * bonus
            t[8] = 0.16
            beam_pts.extend(self._bresenham(int(round(cx)), int(round(cy)), int(round(t[0])), int(round(t[1])), max_steps))
            self._sparks(t[0], t[1], 8, hi, col)
            cx, cy = t[0], t[1]

        if not beam_pts:
            beam_pts = self._bresenham(int(round(self.px)), int(round(self.py)), self.ax1 - 1, int(round(self.py)), max_steps)

        self.beams.append([beam_pts, pol, 0.26, 0.26])
        self.rings.append([self.px, self.py, 1.8, pol, 0.36, 0.36])
        self.hitstop_t = 0.045
        self._shake(0.24, 1.35)
        self.border_flash = 0.22
        self.border_flash_col = 51 if pol == 0 else 197
        bonus_pts = absorbed * 30 + len(targets) * 75
        self.score += bonus_pts
        self._set_delta("score", f"+{bonus_pts}", self.theme["gold"])
        self._add_chain(absorbed)
        self.sfx.play("laser")
        mode = "OVERDRIVE" if spent >= 0.90 else "PULSE"
        self._log(f"{mode} BURST! {absorbed} absorbed, {len(targets)} hit (+{bonus_pts})", hi)
        self._popup(self.px + 2, self.py - 1.2, f"{mode} +{bonus_pts}!", hi)

    def _add_chain(self, n):
        if n <= 0:
            return
        prev = self.chain
        self.chain += n
        self.max_chain = max(self.max_chain, self.chain)
        if prev < 10 <= self.chain:
            self.triple_unlocked = True
            self.sfx.play("win")
            self._log("CHAIN x10! TRIPLE STREAM cannons UNLOCKED!", self.theme["gold"])
            self._popup(self.px + 2, self.py - 1.5, "TRIPLE STREAM!", self.theme["gold"])
        elif (self.chain // 5) > (prev // 5):
            self._set_delta("chain", f"x{self.chain}!", self.theme["gold"])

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

        spd_x = max(34.0, self.aw * 0.44)
        spd_y = max(16.0, self.ah * 0.62)
        if action == "left":
            self.dir_x = -1.0
            self.hold_x = 0.22
            self.vx = -spd_x
        elif action == "right":
            self.dir_x = 1.0
            self.hold_x = 0.22
            self.vx = spd_x
        elif action in ("up", "jump"):
            self.dir_y = -1.0
            self.hold_y = 0.22
            self.vy = -spd_y
        elif action == "down":
            self.dir_y = 1.0
            self.hold_y = 0.22
            self.vy = spd_y
        elif action == "space":
            self._set_polarity(1 - self.polarity)
        elif action == "1":
            self._set_polarity(0)
        elif action == "2":
            self._set_polarity(1)
        elif action in ("enter", "action", "slow"):
            self._fire_counter_burst()

    def _on_beat(self):
        self.beat_idx += 1
        self.beat_flash = 1.0

        # Player kinetic beat shots (speed scaled to arena width so shots always feel snappy!)
        shot_vx = max(64.0, self.aw * 0.88)
        self.shots.append([self.px + 2.0, self.py, shot_vx, self.polarity, 1])
        if self.chain >= 10:
            self.shots.append([self.px + 1.0, max(self.ay0 + 1.0, self.py - 1.2), shot_vx * 0.96, self.polarity, 1])
            self.shots.append([self.px + 1.0, min(self.ay1 - 1.0, self.py + 1.2), shot_vx * 0.96, self.polarity, 1])

        fan = (-0.48, -0.24, 0.0, 0.24, 0.48) if self.ah >= 14 else (-0.32, 0.0, 0.32)
        b_base_spd = max(18.0, self.aw * 0.22) + self.wave * 1.1
        for e in self.enemies:
            if e[2] <= 0:
                continue
            kind = e[5]
            if kind == "boss":
                b_pol = self.beat_idx % 2
                for ang in fan:
                    self.bullets.append([e[0] - 3.5, e[1], -b_base_spd * math.cos(ang), b_base_spd * 0.42 * math.sin(ang), b_pol, False])
                e[4] = 1 - b_pol
                if self.beat_idx % 4 == 0 and len(self.sweeps) < 2:
                    sr = max(self.ay0 + 1, min(self.ay1 - 1, int(round(self.py))))
                    self.sweeps.append([sr, b_pol, 0.85, 0.26])
                    p_lbl = "CYAN" if b_pol == 0 else "CRIMSON"
                    self._log(f"TELEGRAPH: {p_lbl} Laser Lane incoming!", _CYAN if b_pol == 0 else _CRIM)
            elif kind == "weaver" and (self.beat_idx % 2 == 0):
                dx = self.px - e[0]
                dy = self.py - e[1]
                d = math.hypot(dx * 0.5, dy) + 0.01
                self.bullets.append([e[0] - 2.0, e[1], (dx / d) * b_base_spd * 0.72, (dy / d) * b_base_spd * 0.38, e[4], False])
                self.bullets.append([e[0] - 2.0, e[1], -b_base_spd * 0.85, -2.2, 1 - e[4], False])
                self.bullets.append([e[0] - 2.0, e[1], -b_base_spd * 0.85, 2.2, 1 - e[4], False])
            elif kind == "drone" and ((self.beat_idx + int(e[7])) % 2 == 0):
                vy = max(-4.5, min(4.5, (self.py - e[1]) * 0.45))
                self.bullets.append([e[0] - 1.5, e[1], -b_base_spd * 0.88, vy, e[4], False])

    def _kill_enemy(self, e):
        self.kills += 1
        is_boss = e[5] == "boss"
        pts = 400 if is_boss else (110 if e[5] == "weaver" else 60)
        pts = int(pts * (1.0 + min(2.0, self.chain * 0.05)))
        self.score += pts
        self._set_delta("score", f"+{pts}", self.theme["gold"])
        col = _CYAN if e[4] == 0 else _CRIM
        hi = _CYAN_HI if e[4] == 0 else _CRIM_HI
        if is_boss:
            self.wave += 1
            self.hitstop_t = 0.058
            self._shake(0.30, 1.5)
            self.border_flash = 0.28
            self.border_flash_col = 226
            self._sparks(e[0], e[1], 24, self.theme["gold"], col)
            self.rings.append([e[0], e[1], 1.8, e[4], 0.42, 0.42])
            self.sfx.play("win")
            self._log(f"POLARITY BOSS DESTROYED! +{pts} -> WAVE {self.wave}", self.theme["gold"])
            self._popup(e[0] - 6, e[1] - 2.0, f"BOSS +{pts}!", self.theme["gold"])
        else:
            self.hitstop_t = max(self.hitstop_t, 0.020)
            self._shake(0.09, 0.55)
            self._sparks(e[0], e[1], 8, hi, col)
            self.sfx.play("slash")
            self._log(f"{e[5].upper()} shattered +{pts}", col)
        if int(self.score) > self.best:
            self.best = int(self.score)

    def _take_hit(self, source):
        if self.invuln_t > 0.0 or self.state != "PLAYING":
            return
        self.hp -= 1
        self.chain = 0
        self.triple_unlocked = False
        self.invuln_t = 1.15
        self.hitstop_t = 0.050
        self._shake(0.26, 1.45)
        self.border_flash = 0.26
        self.border_flash_col = 196
        self._set_delta("hp", "-1 HP", self.theme["bad"])
        self._sparks(self.px, self.py, 16, self.theme["gold"], _CRIM)
        if self.hp <= 0:
            self.best = max(self.best, int(self.score))
            self.state = "GAMEOVER"
            self.cause_of_death = source
            self.crash_timer = 0.50
            self.sfx.play("crash")
            self._log(f"HULL BREACHED by {source}! Chain lost.", "bad")
        else:
            self.sfx.play("deflect")
            self._log(f"{source}! -1 HP ({self.hp}/{self.max_hp}) · Chain reset", "bad")
            self._popup(self.px + 2, self.py - 1.2, f"{source} HP {self.hp}", _CRIM)

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, float(dt)))
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.burst_deny_t = max(0.0, self.burst_deny_t - dt)
        self.boss_warn_t = max(0.0, self.boss_warn_t - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.beat_flash = max(0.0, self.beat_flash - dt * 4.2)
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

        self.invuln_t = max(0.0, self.invuln_t - dt)

        # Advance 128 BPM beat clock
        prev_phase = self.beat_phase
        self.beat_phase = (self.beat_phase + dt / self.beat_period) % 1.0
        if self.beat_phase < prev_phase:
            self._on_beat()

        self.beams = [[b[0], b[1], b[2] - dt, b[3]] for b in self.beams if b[2] - dt > 0.0]
        self.rings = [[r[0], r[1], r[2] + dt * 26.0, r[3], r[4] - dt, r[5]] for r in self.rings if r[4] - dt > 0.0]
        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0.0 and self.ax0 <= p[0] <= self.ax1 and self.ay0 <= p[1] <= self.ay1
        ]
        self.popups = [[p[0], p[1] - dt * 1.3, p[2], p[3] - dt, p[4]] for p in self.popups if p[3] - dt > 0.0]

        # Smooth dt-normalized movement
        spd_x = max(34.0, self.aw * 0.44)
        spd_y = max(16.0, self.ah * 0.62)
        if self.hold_x > 0.0:
            self.hold_x = max(0.0, self.hold_x - dt)
            self.vx = self.dir_x * spd_x
        else:
            self.vx *= math.exp(-dt * 11.5)
        if self.hold_y > 0.0:
            self.hold_y = max(0.0, self.hold_y - dt)
            self.vy = self.dir_y * spd_y
        else:
            self.vy *= math.exp(-dt * 11.5)

        self.px = max(float(self.ax0 + 3), min(float(self.front_x - 2), self.px + self.vx * dt))
        self.py = max(float(self.ay0 + 1), min(float(self.ay1 - 1), self.py + self.vy * dt))

        # 3-row Polarity Sweep Laser Lanes
        lane_half = 1.35 if self.ah >= 14 else 0.85
        kept_sw = []
        for sw in self.sweeps:
            if sw[2] > 0.0:
                sw[2] -= dt
                kept_sw.append(sw)
            else:
                sw[3] -= dt
                if abs(self.py - sw[0]) <= lane_half:
                    if sw[1] == self.polarity:
                        self.score += 180
                        self._set_delta("score", "+180", self.theme["gold"])
                        self._add_chain(4)
                        self.burst_charge = 1.0
                        col = _CYAN if sw[1] == 0 else _CRIM
                        hi = _CYAN_HI if sw[1] == 0 else _CRIM_HI
                        self._sparks(self.px, self.py, 12, hi, col)
                        self.sfx.play("boost")
                        self._log("BEAM ABSORBED! +180 pts & 100% OVERDRIVE!", self.theme["gold"])
                        self._popup(self.px + 2, self.py - 1.2, "BEAM ABSORB +180!", self.theme["gold"])
                        continue
                    else:
                        self._take_hit("POLARITY LASER BEAM")
                        if self.state != "PLAYING":
                            return
                if sw[3] > 0.0:
                    kept_sw.append(sw)
        self.sweeps = kept_sw

        # Player shots
        kept_shots = []
        for s in self.shots:
            s[0] += s[2] * dt
            if s[0] >= self.ax1:
                continue
            hit = False
            for e in self.enemies:
                if e[2] <= 0:
                    continue
                rx = 4.2 if e[5] == "boss" else (2.5 if e[5] == "weaver" else 1.8)
                ry = 2.4 if e[5] == "boss" else (1.4 if e[5] == "weaver" else 0.95)
                if abs(e[0] - s[0]) <= rx and abs(e[1] - s[1]) <= ry:
                    weak = (e[4] != s[3])
                    e[2] -= 2 if weak else 1
                    e[8] = 0.14
                    col = _CYAN if s[3] == 0 else _CRIM
                    self._sparks(s[0], s[1], 6 if weak else 3, self.theme["gold"] if weak else (255, 255, 255), col)
                    if weak and random.random() < 0.35:
                        self._popup(e[0] - 2, e[1] - 1.3, "x2!", self.theme["gold"])
                    hit = True
                    break
            if not hit:
                kept_shots.append(s)
        self.shots = kept_shots

        # Enemy movement & deaths
        mid_y = self.ay0 + self.ah * 0.5
        amp_y = max(2.0, self.ah * 0.38)
        alive_e = []
        for e in self.enemies:
            if e[2] <= 0:
                self._kill_enemy(e)
                continue
            e[8] = max(0.0, e[8] - dt)
            e[7] += dt * (1.85 if e[5] == "weaver" else 1.35)
            if e[5] == "boss":
                target_x = self.ax1 - 10.0
                e[0] += (target_x - e[0]) * dt * 2.2
                e[1] = mid_y + amp_y * 0.85 * math.sin(e[7] * 0.72)
            else:
                e[0] = max(float(self.front_x + 3), min(float(self.ax1 - 4), e[0] - dt * 1.4 + math.sin(e[7]) * dt * 3.2))
                v_spd = min(5.4, 2.6 + self.ah * 0.08)
                e[1] = max(float(self.ay0 + 2), min(float(self.ay1 - 2), e[1] + math.cos(e[7] * 1.1) * dt * v_spd))
            alive_e.append(e)
        self.enemies = alive_e

        # Wave spawning (depends ONLY on wave, NOT broken on h=56!)
        max_e = min(9, 4 + self.wave)
        self.spawn_t -= dt
        if self.spawn_t <= 0.0 and len(self.enemies) < max_e:
            has_boss = any(e[5] == "boss" for e in self.enemies)
            if self.kills > 0 and self.kills % 7 == 0 and not has_boss:
                bhp = 18 + self.wave * 5
                self.enemies.append([float(self.ax1 - 5), mid_y, bhp, bhp, 0, "boss", 0.6, 0.0, 0.0])
                self.boss_warn_t = 1.6
                self.border_flash = 0.25
                self.border_flash_col = 197
                self.sfx.play("crash")
                self._log(f"WARNING: WAVE {self.wave} POLARITY CORE APPROACHING!", "bad")
            else:
                pol = random.randint(0, 1)
                kind = "weaver" if random.random() < 0.40 else "drone"
                hp = 5 if kind == "weaver" else 3
                sy = random.uniform(self.ay0 + 2.0, self.ay1 - 2.0)
                self.enemies.append([float(self.ax1 - 3), sy, hp, hp, pol, kind, 0.5, random.uniform(0.0, 6.28), 0.0])
            self.spawn_t = max(0.68, 1.55 - self.wave * 0.08)

        # Bullets: Absorb same polarity, Graze or Hit opposite polarity!
        kept_b = []
        for b in self.bullets:
            b[0] += b[2] * dt
            b[1] += b[3] * dt
            if not (self.ax0 <= b[0] <= self.ax1 and self.ay0 <= b[1] <= self.ay1):
                continue
            dx = abs(b[0] - self.px)
            dy = abs(b[1] - self.py)
            if b[4] == self.polarity and dx <= 2.8 and dy <= 1.25:
                self._add_chain(1)
                gain = 15 + min(15, self.chain) * 5
                self.score += gain
                self.burst_charge = min(1.0, self.burst_charge + 0.14)
                col = _CYAN if self.polarity == 0 else _CRIM
                hi = _CYAN_HI if self.polarity == 0 else _CRIM_HI
                self._sparks(b[0], b[1], 4, hi, col)
                if self.chain % 5 == 0:
                    self.hitstop_t = max(self.hitstop_t, 0.020)
                    self._shake(0.09, 0.6)
                    self._popup(self.px + 2, self.py - 1.2, f"CHAIN x{self.chain}!", hi)
                    self._log(f"Absorb Chain x{self.chain}! PWR {int(self.burst_charge * 100)}%", hi)
                self.sfx.play("coin")
                continue

            if b[4] != self.polarity:
                if dx <= 1.4 and dy <= 0.72 and self.invuln_t <= 0.0:
                    self._take_hit("OPPOSITE POLARITY")
                    if self.state != "PLAYING":
                        return
                    continue
                if not b[5] and dx <= 3.3 and dy <= 1.65:
                    b[5] = True
                    self.score += 15
                    self.burst_charge = min(1.0, self.burst_charge + 0.05)
                    self._sparks(self.px, self.py, 3, self.theme["gold"], self.theme["warn"])
                    self.sfx.play("select")
                    self._popup(self.px + 2, self.py + 1.2, "GRAZE +15", self.theme["gold"])
            kept_b.append(b)
        self.bullets = kept_b

        if int(self.score) > self.best:
            self.best = int(self.score)

    def render(self, use_color):
        w, h = self.w, self.h
        th = self.theme
        ch_rows = [r[:] for r in self._bg_ch]
        fg_rows = [r[:] for r in self._bg_fg]
        bg_rows = [r[:] for r in self._bg_bg]

        ax0, ax1, ay0, ay1 = self.ax0, self.ax1, self.ay0, self.ay1
        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0.0 else 0
        sh_y = int(round(random.uniform(-0.5 * self.shake_mag, 0.5 * self.shake_mag))) if self.shake_t > 0.0 else 0

        def put_arena(r, c, ch, fg, bg_ov=None):
            rr = r + sh_y
            cc = c + sh_x
            if ay0 <= rr <= ay1 and ax0 <= cc <= ax1:
                ch_rows[rr][cc] = ch
                fg_rows[rr][cc] = fg
                if bg_ov is not None:
                    bg_rows[rr][cc] = bg_ov

        def put_arena_str(r, c, s, fg, bg_ov=None):
            rr = r + sh_y
            if not (ay0 <= rr <= ay1):
                return
            cr = ch_rows[rr]
            fr = fg_rows[rr]
            br = bg_rows[rr]
            base_c = c + sh_x
            for i, ch in enumerate(s):
                cc = base_c + i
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

        def stamp_glow(r0, c0, rgb, rad_r, rad_c, strength=0.34):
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

        pulse = 0.5 + 0.5 * math.sin(self.t * 10.0)
        pcol = _CYAN if self.polarity == 0 else _CRIM
        phi = _CYAN_HI if self.polarity == 0 else _CRIM_HI
        plo = _CYAN_LO if self.polarity == 0 else _CRIM_LO

        # 3-Row Telegraphed Polarity Sweep Laser Lanes
        lane_rows = (-1, 0, 1) if self.ah >= 14 else (0,)
        for sr, pol, warn_t, fire_t in self.sweeps:
            col = _CYAN if pol == 0 else _CRIM
            hi = _CYAN_HI if pol == 0 else _CRIM_HI
            matched = (pol == self.polarity)
            if warn_t > 0.0:
                blink = int(self.t * 16) % 2 == 0
                for dr in lane_rows:
                    rr = sr + dr
                    if ay0 <= rr <= ay1:
                        ch_l = "─" if (dr != 0 or blink) else "═"
                        put_arena_str(rr, ax0, (ch_l + "  ") * ((self.aw // 3) + 1), col)
                hint = " « ABSORB! MATCHED » " if matched else (" « DODGE OR FLIP TO CYAN! » " if pol == 0 else " « DODGE OR FLIP TO CRIM! » ")
                put_arena_str(sr, max(ax0 + 2, ax1 - len(hint) - 2), hint, th["gold"] if matched else hi)
            else:
                l_bg = _lerp_rgb(th["bg"], col, 0.35)
                for dr in lane_rows:
                    rr = sr + dr
                    if ay0 <= rr <= ay1:
                        beam_ch = "█" if dr == 0 else "═"
                        put_arena_str(rr, ax0, beam_ch * self.aw, hi if dr == 0 else col, bg_ov=l_bg)

        # Boss Arrival Warning Banner
        if self.boss_warn_t > 0.0 and int(self.t * 10) % 2 == 0:
            wtxt = f" ⚠ WARNING // WAVE {self.wave} POLARITY CORE APPROACHING ⚠ ".replace("⚠", "!")
            put_arena_str(ay0 + 1, ax0 + max(1, (self.aw - len(wtxt)) // 2), wtxt, th["gold"], bg_ov=_CRIM_LO)

        # Polarity shock rings
        for ox, oy, rad, pol, ttl, mttl in self.rings:
            sf = ttl / max(0.01, mttl)
            col = _lerp_rgb(_CYAN_LO if pol == 0 else _CRIM_LO, _CYAN_HI if pol == 0 else _CRIM_HI, sf)
            for ai in range(24):
                a = 2.0 * math.pi * ai / 24.0
                put_arena(int(round(oy + rad * 0.46 * math.sin(a))), int(round(ox + rad * math.cos(a))), "○" if sf > 0.45 else "·", col)

        # Counter-Laser Homing Beams
        for pts, pol, ttl, mttl in self.beams:
            af = ttl / max(0.01, mttl)
            col = _lerp_rgb(_CYAN if pol == 0 else _CRIM, (255, 255, 255), af)
            for idx, (lx, ly) in enumerate(pts):
                put_arena(ly, lx, ("═", "╱", "╲")[idx % 3], col)

        # Player Beat Shots
        for sx, sy, _, pol, _ in self.shots:
            r, c = int(round(sy)), int(round(sx))
            put_arena_str(r, c - 1, "──" if pol == 0 else "══", _CYAN_HI if pol == 0 else _CRIM_HI)

        # High-Contrast Bullets (hollow = safe absorb, solid bold = lethal opposite!)
        for bx, by, vx, _, pol, _ in self.bullets:
            r, c = int(round(by)), int(round(bx))
            if pol == 0:
                if self.polarity == 0:
                    put_arena(r, c, "○", _CYAN_HI)
                else:
                    put_arena(r, c, "●", _CYAN)
                    put_arena(r, c + (1 if vx < 0 else -1), "·", _CYAN_LO)
            else:
                if self.polarity == 1:
                    put_arena(r, c, "◇", _CRIM_HI)
                else:
                    put_arena(r, c, "◆", _CRIM)
                    put_arena(r, c + (1 if vx < 0 else -1), "·", _CRIM_LO)

        # Multi-Row Enemy Hulls
        active_boss = None
        for e in self.enemies:
            ex, ey, hp, mhp, pol, kind, _, _, fl = e
            r, c = int(round(ey)), int(round(ex))
            col = (255, 255, 255) if fl > 0.0 else (_CYAN if pol == 0 else _CRIM)
            hi = (255, 255, 255) if fl > 0.0 else (_CYAN_HI if pol == 0 else _CRIM_HI)
            if kind == "boss":
                active_boss = e
                stamp_glow(r, c, _CYAN if pol == 0 else _CRIM, 3, 7, 0.34 + 0.1 * pulse)
                put_arena_str(r - 2, c - 4, "╭═◢▀◈▀◣═╮", col)
                put_arena_str(r - 1, c - 4, "◄═╬▓█▓╬═╣", hi)
                put_arena_str(r, c - 4, "◀╬═◉═◉═╬╣", th["gold"])
                put_arena_str(r + 1, c - 4, "◄═╬▓█▓╬═╣", hi)
                put_arena_str(r + 2, c - 4, "╰═◥▄◈▄◤═╯", col)
                hp_n = max(0, min(7, int(round((hp / float(max(1, mhp))) * 7))))
                put_arena_str(r - 3, c - 4, f"[{'█' * hp_n}{'░' * (7 - hp_n)}]", th["gold"])
            elif kind == "weaver":
                stamp_glow(r, c, _CYAN if pol == 0 else _CRIM, 1, 3, 0.22)
                if self.ah >= 12:
                    put_arena_str(r - 1, c - 2, "╭─◈─╮" if pol == 0 else "╭─◆─╮", col)
                    put_arena_str(r, c - 2, "◂▟█▙▸", hi)
                    put_arena_str(r + 1, c - 2, "╰─◈─╯" if pol == 0 else "╰─◆─╯", col)
                else:
                    put_arena_str(r, c - 2, "◂▟◈▙▸", col)
            else:
                put_arena_str(r, c - 1, "◢◁◣" if pol == 0 else "◤◀◥", hi)

        # Particles
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            frac = 1.0 - ttl / max(0.01, mttl)
            put_arena(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, frac))

        # Rhythmic 128 BPM Contracting Beat Ring around Player Ship!
        pr, pc = int(round(self.py)), int(round(self.px))
        if self.state == "PLAYING":
            ring_r = 2.2 + (1.0 - self.beat_phase) * 3.8
            r_col = th["gold"] if self._beat_dist() <= 0.16 else plo
            for ai in range(8):
                a = 2.0 * math.pi * ai / 8.0
                put_arena(int(round(self.py + ring_r * 0.45 * math.sin(a))), int(round(self.px + ring_r * math.cos(a))), "·" if self._beat_dist() > 0.18 else "✧", r_col)

        # Player Ship with Polarity-Distinct Silhouette (CYAN Diamond vs CRIMSON Wedge!)
        stamp_glow(pr, pc, pcol, 2, 5, 0.34 + 0.12 * self.beat_flash)
        if self.state == "GAMEOVER":
            put_arena_str(pr, pc - 2, "✦✕@✕✦", _CRIM)
        else:
            blink = self.invuln_t > 0.0 and int(self.t * 16) % 2 == 1
            if self.polarity == 0:
                put_arena_str(pr, pc - 2, "◢<◈>◣", (255, 255, 255) if blink else _CYAN_HI)
                if self.ah >= 12:
                    put_arena(pr - 1, pc, "▀", (255, 255, 255) if blink else _CYAN)
                    put_arena(pr + 1, pc, "▄", (255, 255, 255) if blink else _CYAN)
            else:
                put_arena_str(pr, pc - 2, "◤[◉]◥", (255, 255, 255) if blink else _CRIM_HI)
                if self.ah >= 12:
                    put_arena(pr - 1, pc, "▲", (255, 255, 255) if blink else _CRIM)
                    put_arena(pr + 1, pc, "▼", (255, 255, 255) if blink else _CRIM)

        # Popups
        for px, py, txt, ttl, rgb in self.popups:
            ri = max(ay0, min(ay1, int(round(py))))
            ci = max(ax0, min(ax1 - len(txt), int(round(px))))
            put_arena_str(ri, ci, txt, _lerp_rgb(th["muted"], rgb, min(1.0, ttl * 2.0)))

        # Row 0 HUD
        hearts = ("♥" * self.hp) + ("·" * max(0, self.max_hp - self.hp))
        pol_badge = " [CYAN ◢◈◣] " if self.polarity == 0 else " [CRIM ◤◉◥] "
        put_ui(0, 1, hearts, _CRIM)
        c_pos = 1 + len(hearts) + 2
        put_ui(0, c_pos, pol_badge, (255, 255, 255), bg_ov=plo)
        c_pos += len(pol_badge) + 2
        ch_s = f"CHAIN x{self.chain}" + (" [TRIPLE]" if self.chain >= 10 else "")
        put_ui(0, c_pos, ch_s, th["gold"] if self.chain >= 5 else th["text"])
        c_pos += len(ch_s) + 2
        pwr_pct = int(self.burst_charge * 100)
        pwr_c = th["bad"] if self.burst_deny_t > 0.0 else (th["gold"] if pwr_pct >= 90 else (phi if pwr_pct >= 45 else th["muted"]))
        put_ui(0, c_pos, f"PWR {pwr_pct:3d}%", pwr_c)

        right_h = f"WAVE {self.wave}  ·  SCORE {int(self.score):06d}  ·  BEST {self.best:06d}"
        put_ui(0, max(c_pos + 10, w - len(right_h) - 1), right_h, th["gold"])

        # Right Telemetry Panel (wide screens)
        if self.wide:
            sx = self.sx0 + 2
            sw = w - sx - 2
            put_ui(2, sx, "POLARITY CORE", th["gold"])
            if self.polarity == 0:
                put_ui(3, sx, "  ◢══◈══◣   CYAN SHIELD"[:sw], _CYAN_HI)
                put_ui(4, sx, "  ABSORB ○  │  x2 DMG ◆"[:sw], _CYAN)
            else:
                put_ui(3, sx, "  ◤══◉══◥   CRIMSON EDGE"[:sw], _CRIM_HI)
                put_ui(4, sx, "  ABSORB ◇  │  x2 DMG ●"[:sw], _CRIM)
            hp_d = self.deltas.get("hp")
            put_ui(6, sx, (f"HULL  : {hearts}" + (f" {hp_d[0]}" if hp_d else ""))[:sw], _CRIM if self.hp <= 1 else th["text"])
            sc_d = self.deltas.get("score")
            put_ui(7, sx, (f"SCORE : {int(self.score):06d}" + (f" {sc_d[0]}" if sc_d else ""))[:sw], th["gold"])
            acc = int(round(100.0 * self.sync_hits / max(1, self.sync_flips))) if self.sync_flips else 100
            put_ui(8, sx, f"SYNC  : {acc:3d}% ({self.last_sync_grade})"[:sw], th["good"] if acc >= 60 else th["warn"])
            put_ui(9, sx, f"BPM   : {int(self.bpm)} · BEAT #{self.beat_idx}"[:sw], th["muted"])

            # Chain Multiplier & PWR Gauge
            sec2 = 11 if h >= 32 else 10
            if sec2 + 6 < h - 3:
                put_ui(sec2, sx, "CHAIN MULTIPLIER GAUGE", th["gold"])
                gw = max(10, min(20, sw - 12))
                cf = min(gw, int(round((min(20, self.chain) / 20.0) * gw)))
                put_ui(sec2 + 1, sx, f"x{self.chain:<2d} [{'█' * cf}{'░' * (gw - cf)}] MAX20"[:sw], th["gold"] if self.chain >= 10 else phi)
                put_ui(sec2 + 2, sx, ("✓ x10 TRIPLE STREAM ACTIVE!" if self.chain >= 10 else f"  Need {10 - self.chain} more -> TRIPLE STREAM")[:sw], th["good"] if self.chain >= 10 else th["muted"])

                put_ui(sec2 + 4, sx, "COUNTER-BURST PWR [Enter/x]", pwr_c)
                pf = min(gw, int(round(self.burst_charge * gw)))
                p_lbl = "OVERDR!" if pwr_pct >= 90 else ("PULSE! " if pwr_pct >= 45 else "CHARGE ")
                put_ui(sec2 + 5, sx, f"{pwr_pct:3d}% [{'█' * pf}{'░' * (gw - pf)}] {p_lbl}"[:sw], pwr_c)
                put_ui(sec2 + 6, sx, "  45%=PULSE  │  90%=OVERDRIVE"[:sw], th["muted"])

            log_top = 18
            if h >= 32:
                put_ui(20, sx, "SECTOR RADAR", th["gold"])
                if active_boss is not None:
                    bf = int(round((active_boss[2] / float(max(1, active_boss[3]))) * 12))
                    bpol = "CYAN" if active_boss[4] == 0 else "CRIM"
                    put_ui(21, sx, f"BOSS [{bpol}]: {'█' * bf}{'░' * (12 - bf)}"[:sw], _CYAN if active_boss[4] == 0 else _CRIM)
                    put_ui(22, sx, f"HP: {active_boss[2]}/{active_boss[3]} · Sweep lanes!"[:sw], th["warn"])
                else:
                    put_ui(21, sx, f"HOSTILES: {len(self.enemies):2d} · BULLETS: {len(self.bullets):2d}"[:sw], th["text"])
                    put_ui(22, sx, f"NEXT BOSS: in {7 - (self.kills % 7)} kills"[:sw], th["muted"])
                put_ui(23, sx, "KEYS: [Space]Flip [1/2]Core"[:sw], th["muted"])
                log_top = 26

            if log_top < h - 3:
                put_ui(log_top, sx, "COMBAT LOG", th["gold"])
                avail = max(1, (h - 2) - (log_top + 1))
                for li, (ltxt, lcol) in enumerate(self.log_lines[:avail]):
                    col = lcol if li == 0 else _lerp_rgb(th["muted"], lcol, max(0.35, 1.0 - li * 0.14))
                    put_ui(log_top + 1 + li, sx, (("▸ " if li == 0 else "  ") + ltxt)[:sw], col)
        else:
            if self.log_lines:
                ltxt, lcol = self.log_lines[0]
                put_ui(h - 2, 1, f"▸ {ltxt}"[: w - 2], lcol)

        # Row h-1: VISIBLE Kinetic 128 BPM Beat Pulse Rail (never cut off!)
        mid = w // 2
        span = max(6, mid - 12)
        travel = int(round((1.0 - self.beat_phase) * span))
        lc = max(1, mid - travel)
        rc = min(w - 2, mid + travel)
        chg_half = int(round(self.burst_charge * span))
        rail_bg = th["panel"]
        cr_b = ch_rows[h - 1]
        fr_b = fg_rows[h - 1]
        br_b = bg_rows[h - 1]
        for c in range(w):
            d_mid = abs(c - mid)
            if d_mid <= chg_half:
                cr_b[c] = "━"
                fr_b[c] = pcol
                br_b[c] = _lerp_rgb(rail_bg, pcol, 0.14)
            else:
                cr_b[c] = "─"
                fr_b[c] = th["muted"]
                br_b[c] = rail_bg
        # Mark 45% PULSE & 90% OVERDRIVE notches symmetrically on the rail
        for frac, ch_m in ((0.45, "┆"), (0.90, "║")):
            off = int(round(frac * span))
            for mc in (mid - off, mid + off):
                if 1 <= mc < w - 1:
                    cr_b[mc] = ch_m
                    fr_b[mc] = th["gold"]
        cr_b[lc] = "▸"
        fr_b[lc] = (255, 255, 255)
        br_b[lc] = plo
        cr_b[rc] = "◂"
        fr_b[rc] = (255, 255, 255)
        br_b[rc] = plo
        if mid - 1 >= 0 and lc != mid - 1:
            cr_b[mid - 1] = "┤"
            fr_b[mid - 1] = phi
        if mid + 1 < w and rc != mid + 1:
            cr_b[mid + 1] = "├"
            fr_b[mid + 1] = phi
        cr_b[mid] = "◆" if self.beat_flash > 0.3 else "◇"
        fr_b[mid] = th["gold"] if self.beat_flash > 0.3 else phi
        br_b[mid] = _lerp_rgb(rail_bg, pcol, 0.35 + 0.3 * self.beat_flash)
        put_ui(h - 1, 1, " 128 BPM ", th["gold"])
        rtag = " PULSE 45% · OD 90% "
        put_ui(h - 1, w - len(rtag) - 1, rtag, th["muted"])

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
        bw = min(self.w - 4, 56)
        bh = min(self.h - 4, 12)
        c0 = max(1, (self.w - bw) // 2)
        r0 = max(1, (self.h - bh) // 2)
        acc = int(round(100.0 * self.sync_hits / max(1, self.sync_flips))) if self.sync_flips else 100
        self._draw_box(ch_rows, fg_rows, bg_rows, r0, c0, bh, bw, "MATRIX TERMINATED // GAME OVER", _CRIM, th["panel"])
        lines = [
            (f"Cause      : {self.cause_of_death}", _CRIM_HI),
            (f"Final Score: {int(self.score):06d}   (Best: {self.best:06d})", th["gold"]),
            (f"Wave       : {self.wave}   Kills: {self.kills}   Max Chain: x{self.max_chain}", th["text"]),
            (f"Beat Sync  : {acc}% ({self.sync_hits}/{self.sync_flips} flips on beat)", _CYAN_HI),
            ("", th["text"]),
            ("Press [r] or [Space] to re-enter the Polarity Matrix!", th["good"]),
        ]
        for i, (txt, col) in enumerate(lines):
            if r0 + 2 + i < r0 + bh - 1:
                self._put_box_line(ch_rows, fg_rows, r0 + 2 + i, c0 + 3, txt[: bw - 6], col)

    def _draw_help_overlay(self, ch_rows, fg_rows, bg_rows):
        th = self.theme
        bw = min(self.w - 4, 70)
        bh = min(self.h - 2, 17)
        c0 = max(1, (self.w - bw) // 2)
        r0 = max(1, (self.h - bh) // 2)
        self._draw_box(ch_rows, fg_rows, bg_rows, r0, c0, bh, bw, "IKARUGA POLARITY MATRIX // LEGEND", _CYAN, th["panel"])
        lines = [
            ("CORE RULE: ABSORB bullets of YOUR color · Deal x2 DMG to OPPOSITE!", th["gold"]),
            ("CONTROLS:", _CYAN),
            ("  [Arrows/WASD/hjkl] Fly   [Space] Flip CYAN <-> CRIMSON", th["text"]),
            ("  [1] CYAN  [2] CRIMSON   [Enter/x/z] Homing Counter-Burst", th["text"]),
            ("  [r] Instant Restart     [?] Toggle Legend", th["text"]),
            ("VISUAL SIGNALS:", _CYAN),
            ("  ◢<◈>◣ CYAN Core (absorbs ○)    ◤[◉]◥ CRIMSON Core (absorbs ◇)", th["text"]),
            ("  ● / ◆ Bold opposite bullets = LETHAL! Near-miss = GRAZE +15", _CRIM_HI),
            ("  Bottom 128 BPM Rail: flip when ▸ ◂ hit ┤◆├ for BEAT SYNC!", th["gold"]),
            ("  Chain x10 -> Triple Stream!  PWR 45%=Pulse, 90%=Overdrive!", th["good"]),
            ("Press [?], [Esc], or [Space] to resume flight.", th["muted"]),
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
