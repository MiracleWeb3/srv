import random
import time


class Game:
    TITLE = "CYBER RUNNER"
    CONTROLS = "[Space/↑] Прыжок×2 · [↓] Слайд · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # 7 rows (0=sky HUD, 1..6=clean dark gameplay lane)
        self.sfx = sfx
        self.ground = height - 1
        self.player_x = 9
        self.y = 0.0
        self.vy = 0.0
        self.jumps_used = 0
        self.duck_timer = 0.0
        self.boost_flash = 0.0
        self.crash_timer = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 220
        self.auto_mode = True
        self.ever_played = False
        self.last_input_t = 0.0
        self.crashed_after_done = False
        self.score = 0.0
        self.best = 0
        self.combo = 1
        self.combo_timer = 0.0
        self.speed = 25.0
        self.stride_t = 0.0
        self.track_phase = 0.0
        self.next_spawn = 18.0

        # Pre-seed clear, generous-spacing opening pattern
        self.obstacles = [
            [float(max(26, min(width - 28, 34))), "spike"],
            [float(max(50, min(width - 6, 62))), "pad"],
        ]
        self.gems = [
            [float(max(27, min(width - 27, 35))), self.ground - 3],
            [float(max(54, min(width - 4, 67))), self.ground - 4],
            [float(max(57, min(width - 2, 70))), self.ground - 4],
        ]
        self.particles = []  # [x, y, vx, vy, ch, ttl, col]
        self.popups = []     # [x, row, txt, ttl, col]
        self.trail = []      # [x, row, ttl]
        # Sparse upper-sky stars ONLY (rows 0..1) so gameplay rows stay 100% readable!
        self.stars = [
            (random.uniform(0, width), random.choice([0, 0, 1]), random.choice(["·", "·", "∙", "✦"]))
            for _ in range(max(8, width // 8))
        ]

    def _sparks(self, x, y, count, col):
        for _ in range(count):
            self.particles.append([
                x + random.uniform(-1.0, 1.0),
                y + random.uniform(-0.2, 0.5),
                random.uniform(-12.0, 5.0),
                random.uniform(1.0, 8.0),
                random.choice(["✦", "✧", "*", "·", "°"]),
                random.uniform(0.18, 0.46),
                col,
            ])

    def _popup(self, x, row, txt, col):
        self.popups.append([float(x), float(row), txt, 0.72, col])

    def _take_control(self):
        self.last_input_t = time.monotonic()
        if self.auto_mode:
            self.auto_mode = False
            self.ever_played = True
            self.score = 0.0
            self.combo = 1
            self.crash_timer = 0.0

    def on_key(self, action):
        if action in ("jump", "action"):
            self._take_control()
            self._jump(from_user=True)
        elif action in ("down", "slow"):
            self._take_control()
            self._duck(from_user=True)

    def _jump(self, from_user=False):
        if self.crash_timer > 0:
            return
        self.duck_timer = 0.0
        if self.y <= 0.08:
            self.vy = 16.5
            self.jumps_used = 1
            self._sparks(self.player_x - 1, 0.2, 4, 51)
            if from_user:
                self.sfx.play("jump")
        elif self.jumps_used < 2:
            self.vy = 14.2
            self.jumps_used = 2
            self.boost_flash = 0.24
            self._sparks(self.player_x - 1, self.y, 7, 220)
            if from_user:
                self.sfx.play("boost")
                self._popup(self.player_x + 2, max(1, self.ground - int(round(self.y)) - 1), "BOOST!", 220)

    def _duck(self, from_user=False):
        if self.y > 0.15:
            self.vy = min(self.vy, -21.0)
        else:
            self.duck_timer = 0.42
            self._sparks(self.player_x - 1.5, 0.1, 3, 220)
            if from_user:
                self.sfx.play("jump")

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.stride_t += dt
        self.track_phase += dt * self.speed
        self.boost_flash = max(0.0, self.boost_flash - dt)
        self.duck_timer = max(0.0, self.duck_timer - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.border_flash = max(0.0, self.border_flash - dt)
        if self.combo_timer > 0:
            self.combo_timer = max(0.0, self.combo_timer - dt)
            if self.combo_timer == 0:
                self.combo = 1

        self.stars = [
            ((sx - dt * (2.5 if sr == 0 else 4.5)) % self.w, sr, ch)
            for sx, sr, ch in self.stars
        ]
        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] + p[2] * dt < self.w
        ]
        self.popups = [
            [p[0], p[1] - dt * 2.0, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]
        self.trail = [
            (tx - self.speed * dt * 0.5, tr, ttl - dt)
            for tx, tr, ttl in self.trail if ttl - dt > 0 and tx >= 0
        ]

        if self.crash_timer > 0:
            return

        # Clean autopilot preview
        if self.auto_mode:
            for ox, kind in self.obstacles:
                dx = ox - self.player_x
                if kind == "pad":
                    continue
                if 2.0 <= dx <= 8.5:
                    if kind == "drone":
                        self._duck(False)
                    elif self.y <= 0.08:
                        self._jump(False)
                    break

        # Physics (y=0 ground -> row `self.ground`, max y=4.6 -> row 1)
        self.vy -= 42.0 * dt
        self.y += self.vy * dt
        if self.y <= 0.0:
            self.y = 0.0
            self.vy = 0.0
            self.jumps_used = 0
        elif self.y > self.ground - 1.2:
            self.y = self.ground - 1.2
            self.vy = min(self.vy, 0.0)

        if self.y > 0.3 or self.speed > 28.0:
            cur_r = max(1, self.ground - int(round(self.y)))
            if len(self.trail) < 5 and (not self.trail or abs(self.trail[-1][0] - (self.player_x - 2)) > 1.3):
                self.trail.append((float(self.player_x - 2.0), cur_r, 0.14))

        move = self.speed * dt
        self.score += dt * 22.0 * (1.0 + 0.15 * (self.combo - 1))
        self.speed = min(40.0, 25.0 + self.score * 0.022)
        if not self.auto_mode and int(self.score) > self.best:
            self.best = int(self.score)

        self.obstacles = [[ox - move, k] for ox, k in self.obstacles if ox - move > -5]
        self.gems = [[gx - move, gr] for gx, gr in self.gems if gx - move > -2]

        self.next_spawn -= move
        if self.next_spawn <= 0:
            kind = random.choices(["spike", "wall", "drone", "pad"], weights=[36, 24, 22, 18])[0]
            sx = float(self.w + 3)
            self.obstacles.append([sx, kind])
            if kind == "pad":
                # Arc of 3 golden shards after a green launch pad!
                for k_i in range(3):
                    self.gems.append([sx + 6 + k_i * 3.5, max(1, self.ground - 4)])
                min_gap = max(24.0, self.speed * 0.85)
            else:
                if random.random() < 0.72:
                    grow = self.ground - 3 if kind != "drone" else self.ground - 4
                    self.gems.append([sx + 1.0, max(1, grow)])
                min_gap = max(18.0, self.speed * 0.68)
            self.next_spawn = random.uniform(min_gap, min_gap + 10.0)

        py_row = self.ground - int(round(self.y))
        ducking = self.duck_timer > 0 and self.y <= 0.08
        p_rows = {self.ground} if ducking else {max(1, py_row - 1), min(self.ground, py_row)}
        p_cols = {self.player_x - 1, self.player_x, self.player_x + 1}

        # Collect shards
        kept = []
        for gx, grow in self.gems:
            gc = int(round(gx))
            if (self.player_x - 2 <= gc <= self.player_x + 2) and (grow in p_rows or (grow - 1) in p_rows):
                pts = 25 * self.combo
                self.score += pts
                self.combo = min(5, self.combo + 1)
                self.combo_timer = 3.5
                if not self.auto_mode:
                    self.best = max(self.best, int(self.score))
                    self.border_flash = 0.16
                    self.border_flash_col = 220
                    self.sfx.play("coin")
                    tag = f"+{pts}" if self.combo <= 2 else f"+{pts} x{self.combo}!"
                    self._popup(gx, max(1, grow - 1), tag, 226)
                self._sparks(gx, self.ground - grow, 6, 220)
            else:
                kept.append([gx, grow])
        self.gems = kept

        # Obstacles & launch pads
        hit = False
        for ox, kind in self.obstacles:
            oc = int(round(ox))
            if kind == "pad":
                if self.y <= 0.25 and (p_cols & {oc - 1, oc, oc + 1}):
                    self.vy = 20.5
                    self.jumps_used = 1
                    self.boost_flash = 0.30
                    self._sparks(self.player_x, 0.2, 8, 82)
                    if not self.auto_mode:
                        self.sfx.play("boost")
                        self._popup(self.player_x + 2, self.ground - 2, "LAUNCH!", 82)
                continue
            if kind == "spike":
                o_cols, o_rows = {oc - 1, oc, oc + 1}, {self.ground}
            elif kind == "wall":
                o_cols, o_rows = {oc, oc + 1}, {self.ground - 1, self.ground}
            else:  # drone at row ground-1 (slide under or jump over!)
                o_cols, o_rows = {oc - 1, oc, oc + 1}, {self.ground - 1}
            if (o_cols & p_cols) and (o_rows & p_rows):
                hit = True
                break

        if hit:
            if self.auto_mode:
                self._jump(False)
            else:
                self.best = max(self.best, int(self.score))
                self.score = 0.0
                self.combo = 1
                self.combo_timer = 0.0
                self.speed = 25.0
                self.crash_timer = 0.38
                self.border_flash = 0.28
                self.border_flash_col = 196
                self.sfx.play("crash")
                if download_done:
                    self.crashed_after_done = True
                self.obstacles = [o for o in self.obstacles if o[0] > self.player_x + 14]
                self._sparks(self.player_x, self.y + 0.6, 14, 196)

    def render(self, use_color):
        w, h = self.w, self.h
        grid = [[(" ", None) for _ in range(w)] for _ in range(h)]

        def put(r, c, ch, col):
            if 0 <= r < h and 0 <= c < w:
                grid[r][c] = (ch, col)

        # Clean upper-sky stars ONLY
        for sx, sr, ch in self.stars:
            put(sr, int(sx), ch, 240 if ch in ("·", "∙") else 246)

        # Subtle afterimage trail
        for tx, tr, ttl in self.trail:
            put(tr, int(round(tx)), "▒" if ttl > 0.07 else "░", 31 if ttl > 0.07 else 24)

        # Spinning golden shards
        g_ch = "◆" if int(self.stride_t * 6) % 2 == 0 else "◇"
        g_col = 220 if g_ch == "◆" else 226
        for gx, grow in self.gems:
            put(grow, int(round(gx)), g_ch, g_col)

        # High-contrast, unmistakable obstacles & launch pads
        bases = {}
        pulse = int(self.stride_t * 8) % 2
        for ox, kind in self.obstacles:
            c = int(round(ox))
            if kind == "spike":
                put(self.ground, c - 1, "◢", 196)
                put(self.ground, c, "▲", 203 if pulse else 196)
                put(self.ground, c + 1, "◣", 196)
                for dc in (-1, 0, 1):
                    bases[c + dc] = 196
                # Helpful subtle jump-cue marker 4 cells ahead on ground!
                if c - 4 > self.player_x + 2:
                    bases.setdefault(c - 4, 220)
            elif kind == "wall":
                put(self.ground - 1, c, "▐", 208)
                put(self.ground - 1, c + 1, "▓", 196 if pulse else 203)
                put(self.ground, c, "▐", 196)
                put(self.ground, c + 1, "█", 196)
                bases[c] = 196
                bases[c + 1] = 196
            elif kind == "drone":
                put(self.ground - 1, c - 1, "◄", 207)
                put(self.ground - 1, c, "◉" if pulse else "◈", 201)
                put(self.ground - 1, c + 1, "►", 207)
                # Faint red sightline ahead so player instantly sees head-height threat!
                for k_i in range(2, 6):
                    if c - k_i > self.player_x + 2 and grid[self.ground - 1][max(0, min(w - 1, c - k_i))][0] == " ":
                        put(self.ground - 1, c - k_i, "·", 161)
            elif kind == "pad":
                put(self.ground, c - 1, "═", 82)
                put(self.ground, c, "▲", 118 if pulse else 82)
                put(self.ground, c + 1, "═", 82)
                for dc in (-1, 0, 1):
                    bases[c + dc] = 82

        # Sparks
        for px, py, _, _, ch, _, col in self.particles:
            put(self.ground - int(round(py)), int(round(px)), ch, col)

        # Bright White + Cyan Runner (pops cleanly against void!)
        px = self.player_x
        if self.crash_timer > 0:
            for i, ch in enumerate("✦✕✦"):
                put(self.ground, px - 1 + i, ch, 196)
        elif self.duck_timer > 0 and self.y <= 0.08:
            for i, ch in enumerate("▄██"):
                put(self.ground, px - 1 + i, ch, 231 if i == 2 else 51)
            put(self.ground, px - 2, "·", 220)
        elif self.y > 0.15:
            r_low = max(1, self.ground - int(round(self.y)))
            r_top = max(0, r_low - 1)
            for i, ch in enumerate("◢█◣"):
                put(r_top, px - 1 + i, ch, 231 if i == 1 else 51)
            low_sp = "✦▀✦" if self.boost_flash > 0 else " ▀ "
            for i, ch in enumerate(low_sp):
                if ch != " ":
                    put(r_low, px - 1 + i, ch, 220 if ch == "✦" else 51)
            if self.vy > 1.0 and r_low + 1 < h:
                put(r_low + 1, px, "▼" if self.boost_flash > 0 else "▾", 208 if self.boost_flash > 0 else 220)
        else:
            stride = int(self.stride_t * 14) % 4
            low_sp = ("▀▛▘", "▀▚▖", "▀▜▖", "▀▞▘")[stride]
            for i, ch in enumerate("▄█▄"):
                put(self.ground - 1, px - 1 + i, ch, 231 if i == 1 else 51)
            for i, ch in enumerate(low_sp):
                put(self.ground, px - 1 + i, ch, 51)

        # Floating popups
        for pop_x, pop_r, txt, _, col in self.popups:
            ri = max(0, min(h - 1, int(round(pop_r))))
            ci = int(round(pop_x))
            for i, ch in enumerate(txt):
                put(ri, ci + i, ch, col)

        # Top HUD (row 0)
        spd_x = self.speed / 25.0
        hud = f"AUTO DEMO · {int(self.score):04d}" if self.auto_mode else (
            f"{'x' + str(self.combo) + ' · ' if self.combo > 1 else ''}{spd_x:.1f}x · SCORE {int(self.score):05d}"
        )
        hud_col = 45 if self.auto_mode else (226 if self.combo > 1 else 220)
        hx = max(1, w - len(hud) - 1)
        for i, ch in enumerate(hud):
            put(0, hx + i, ch, hud_col)

        rows = []
        for r in range(h):
            out = []
            cur = None
            for ch, col in grid[r]:
                if use_color and col != cur:
                    out.append("\x1b[0m" if col is None else f"\x1b[38;5;{col}m")
                    cur = col
                out.append(ch)
            if use_color and cur is not None:
                out.append("\x1b[0m")
            rows.append("".join(out))

        # Ground rail
        shift = int(self.track_phase)
        track = []
        cur = None
        for c in range(w):
            if c in bases:
                bc = bases[c]
                ch, col = ("·", 220) if bc == 220 else ("╩", bc)
            elif (c + shift) % 10 == 0:
                ch, col = "━", 51
            else:
                ch, col = "═", 238
            if use_color and col != cur:
                track.append(f"\x1b[38;5;{col}m")
                cur = col
            track.append(ch)
        if use_color:
            track.append("\x1b[0m")
        rows.append("".join(track))
        return rows
