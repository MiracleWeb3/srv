import random
import time


class Game:
    TITLE = "GEOMETRY DASH"
    CONTROLS = "[Space/↑] Прыжок / Орб ◎ · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # 7 rows
        self.sfx = sfx
        self.ground = height - 1
        self.px = 10
        self.y = 0.0        # bottom of 2-row cube (0.0 = resting on floor)
        self.vy = 0.0
        self.on_ground = True
        self.rot_phase = 0.0
        self.attempt = 1
        self.progress = 0.0
        self.score = 0.0
        self.best = 0
        self.speed = 27.0
        self.crash_timer = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 220
        self.auto_mode = True
        self.ever_played = False
        self.last_input_t = 0.0
        self.crashed_after_done = False
        self.track_phase = 0.0
        self.t = 0.0

        # World geometry (all cleanly separated, 100% readable!):
        # blocks: [x, w, h_top] -> solid neon block spanning cols [x, x+w), height h_top rows above floor (1..3)
        # spikes: [x, y_base] -> crimson spike sitting at y_base (0=floor, or block top!)
        # orbs:   [x, y_center, used] -> golden mid-air jump orb ◎!
        # pads:   [x, y_base] -> emerald super-launch pad ▲▲!
        self.blocks = []
        self.spikes = []
        self.orbs = []
        self.pads = []
        self.particles = []
        self.popups = []
        self.next_pattern = 0.0
        self._reset_course()

    def _reset_course(self):
        self.y = 0.0
        self.vy = 0.0
        self.on_ground = True
        self.rot_phase = 0.0
        self.progress = 0.0
        self.speed = 27.0
        self.blocks = [
            [float(max(36, min(self.w - 30, 44))), 8, 2],
        ]
        self.spikes = [
            [float(max(24, min(self.w - 44, 28))), 0],
            [float(max(50, min(self.w - 14, 58))), 0],
        ]
        self.orbs = [
            [float(max(51, min(self.w - 12, 59))), 2.8, False],
        ]
        self.pads = [
            [float(max(32, min(self.w - 34, 40))), 0],
        ]
        self.next_pattern = float(max(64, self.w + 2))

    def _sparks(self, x, y, count, col):
        for _ in range(count):
            self.particles.append([
                x + random.uniform(-1.0, 1.0),
                y + random.uniform(0.0, 1.2),
                random.uniform(-14.0, 10.0),
                random.uniform(-3.0, 10.0),
                random.choice(["✦", "✧", "*", "▪", "·"]),
                random.uniform(0.22, 0.50),
                col,
            ])

    def _popup(self, x, row, txt, col):
        self.popups.append([float(x), float(row), txt, 0.65, col])

    def on_key(self, action):
        if action in ("jump", "action"):
            self.last_input_t = time.monotonic()
            if self.auto_mode:
                self.auto_mode = False
                self.ever_played = True
                self.score = 0.0
                self.attempt = 1
                self.crash_timer = 0.0
            self._try_jump(from_user=True)

    def _try_jump(self, from_user=False):
        if self.crash_timer > 0:
            return
        # 1. Check golden jump orbs ◎ first (even mid-air!)
        for orb in self.orbs:
            if not orb[2] and abs(orb[0] - self.px) <= 4.2 and abs(orb[1] - (self.y + 0.8)) <= 2.2:
                orb[2] = True
                self.vy = 18.0
                self.on_ground = False
                self.border_flash = 0.16
                self.border_flash_col = 226
                self._sparks(orb[0], orb[1], 8, 226)
                if from_user:
                    self.sfx.play("boost")
                    self._popup(self.px + 2, max(1, self.ground - int(round(self.y)) - 2), "ORB!", 226)
                return
        # 2. Normal jump off floor or top of solid block
        if self.on_ground:
            self.vy = 17.8
            self.on_ground = False
            self._sparks(self.px - 1, self.y, 4, 51)
            if from_user:
                self.sfx.play("jump")

    def _spawn_pattern(self, start_x):
        pat = random.choice(["spike_pair", "staircase", "orb_pit", "pad_vault", "platform_hop"])
        if pat == "spike_pair":
            self.spikes.append([start_x, 0])
            self.spikes.append([start_x + 2.5, 0])
            return 22.0
        if pat == "staircase":
            self.blocks.append([start_x, 7, 1])
            self.blocks.append([start_x + 11, 8, 2])
            self.spikes.append([start_x + 8.5, 0])
            self.blocks.append([start_x + 23, 7, 3])
            self.spikes.append([start_x + 20.5, 0])
            return 40.0
        if pat == "orb_pit":
            for i in range(4):
                self.spikes.append([start_x + i * 2.5, 0])
            self.orbs.append([start_x + 4.5, 2.7, False])
            self.blocks.append([start_x + 13, 7, 2])
            return 30.0
        if pat == "pad_vault":
            self.pads.append([start_x, 0])
            for i in range(3):
                self.spikes.append([start_x + 4.5 + i * 2.5, 0])
            self.blocks.append([start_x + 14, 9, 3])
            return 34.0
        # platform_hop
        self.blocks.append([start_x, 10, 2])
        self.spikes.append([start_x + 4.5, 2])
        self.pads.append([start_x - 3.5, 0])
        return 26.0

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.track_phase += dt * self.speed
        self.border_flash = max(0.0, self.border_flash - dt)
        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3] - 24.0 * dt, p[4], p[5] - dt, p[6]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] + p[2] * dt < self.w
        ]
        self.popups = [
            [p[0], p[1] - dt * 2.0, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]

        if self.crash_timer > 0:
            self.crash_timer = max(0.0, self.crash_timer - dt)
            if self.crash_timer == 0 and not (download_done and self.crashed_after_done):
                self._reset_course()
            return

        # Autopilot AI for Geometry Dash
        if self.auto_mode:
            for orb in self.orbs:
                if not orb[2] and abs(orb[0] - self.px) <= 2.5 and abs(orb[1] - (self.y + 0.8)) <= 2.0:
                    self._try_jump(False)
                    break
            if self.on_ground:
                for sx, sy in self.spikes:
                    if 2.0 <= sx - self.px <= 6.2 and abs(sy - self.y) <= 0.6:
                        self._try_jump(False)
                        break
                for bx, bw, bh in self.blocks:
                    if 2.0 <= bx - self.px <= 6.2 and self.y < bh - 0.1:
                        self._try_jump(False)
                        break

        prev_y = self.y
        self.vy -= 52.0 * dt
        self.y += self.vy * dt
        self.on_ground = False

        if self.y <= 0.0:
            self.y = 0.0
            self.vy = 0.0
            self.on_ground = True

        # Rotate cube smoothly while airborne
        if not self.on_ground:
            self.rot_phase += dt * 12.0
        else:
            self.rot_phase = 0.0

        move = self.speed * dt
        self.score += dt * 26.0
        self.progress = min(100.0, self.progress + dt * 6.5)
        if self.progress >= 100.0:
            self.progress = 0.0
        self.speed = min(38.0, 27.0 + self.score * 0.015)
        if not self.auto_mode and int(self.score) > self.best:
            self.best = int(self.score)

        # Scroll geometry
        self.blocks = [[b[0] - move, b[1], b[2]] for b in self.blocks if b[0] + b[1] - move > -4]
        self.spikes = [[s[0] - move, s[1]] for s in self.spikes if s[0] - move > -4]
        self.orbs = [[o[0] - move, o[1], o[2]] for o in self.orbs if o[0] - move > -4]
        self.pads = [[p[0] - move, p[1]] for p in self.pads if p[0] - move > -4]

        self.next_pattern -= move
        if self.next_pattern <= self.w + 4:
            adv = self._spawn_pattern(max(float(self.w + 3), self.next_pattern))
            self.next_pattern = max(float(self.w + 3), self.next_pattern) + adv

        # Solid platform landing vs front-wall collision
        hit = False
        cube_l, cube_r = self.px - 1.1, self.px + 1.1
        for bx, bw, bh in self.blocks:
            if cube_r >= bx and cube_l <= bx + bw:
                # Landed cleanly from above
                if prev_y >= bh - 0.35 and self.y <= bh and self.vy <= 0:
                    self.y = float(bh)
                    self.vy = 0.0
                    self.on_ground = True
                elif self.y < bh - 0.45 and self.y + 1.7 > 0:
                    hit = True
                    break

        # Launch pads
        for px_pad, py_pad in self.pads:
            if abs(px_pad - self.px) <= 2.2 and abs(self.y - py_pad) <= 0.6:
                self.vy = 22.0
                self.on_ground = False
                self._sparks(self.px, self.y, 7, 82)
                if not self.auto_mode:
                    self.sfx.play("boost")
                    self._popup(self.px + 2, max(1, self.ground - int(round(self.y)) - 2), "PAD!", 82)

        # Spike collisions
        if not hit:
            for sx, sy in self.spikes:
                if abs(sx - self.px) <= 1.5 and self.y < sy + 0.85 and self.y + 1.6 > sy:
                    hit = True
                    break

        if hit:
            if self.auto_mode:
                self.y = max(self.y, 2.5)
                self.vy = 14.0
            else:
                self.best = max(self.best, int(self.score))
                self.score = 0.0
                self.attempt += 1
                self.crash_timer = 0.40
                self.border_flash = 0.30
                self.border_flash_col = 196
                self.sfx.play("crash")
                if download_done:
                    self.crashed_after_done = True
                self._sparks(self.px, self.y + 0.8, 16, 51)
                self._sparks(self.px, self.y + 0.8, 10, 196)

    def render(self, use_color):
        w, h = self.w, self.h
        grid = [[(" ", None) for _ in range(w)] for _ in range(h)]

        def put(r, c, ch, col):
            if 0 <= r < h and 0 <= c < w:
                grid[r][c] = (ch, col)

        # Solid neon platforms
        for bx, bw, bh in self.blocks:
            x0, x1 = int(round(bx)), int(round(bx + bw))
            top_r = self.ground - bh + 1
            for c in range(x0, x1):
                for r in range(top_r, self.ground + 1):
                    if r == top_r:
                        ch = "╔" if c == x0 else ("╗" if c == x1 - 1 else "═")
                        put(r, c, ch, 51)
                    else:
                        ch = "║" if (c == x0 or c == x1 - 1) else "▒"
                        put(r, c, ch, 39 if ch == "║" else 24)

        # Golden jump orbs ◎
        pulse = int(self.t * 9) % 2
        for ox, oy, used in self.orbs:
            if used:
                continue
            r = self.ground - int(round(oy))
            c = int(round(ox))
            put(r, c, "◎" if pulse else "◉", 226)
            put(r, c - 1, "·", 220)
            put(r, c + 1, "·", 220)

        # Emerald launch pads
        bases = {}
        for px_pad, py_pad in self.pads:
            c = int(round(px_pad))
            r = self.ground - int(round(py_pad))
            put(r, c - 1, "▲", 82)
            put(r, c, "▲", 118 if pulse else 82)
            put(r, c + 1, "▲", 82)
            if py_pad == 0:
                for dc in (-1, 0, 1):
                    bases[c + dc] = 82

        # Crimson spikes
        for sx, sy in self.spikes:
            c = int(round(sx))
            r = self.ground - int(round(sy))
            put(r, c - 1, "◢", 196)
            put(r, c, "▲", 203 if pulse else 196)
            put(r, c + 1, "◣", 196)
            if sy == 0:
                for dc in (-1, 0, 1):
                    bases[c + dc] = 196

        # Particles
        for px, py, _, _, ch, _, col in self.particles:
            put(self.ground - int(round(py)), int(round(px)), ch, col)

        # Iconic Geometry Dash neon cube (3×2)
        if self.crash_timer <= 0:
            r_bot = max(1, min(self.ground, self.ground - int(round(self.y))))
            r_top = max(0, r_bot - 1)
            c = self.px
            core = ("◉", "╱", "─", "╲")[int(self.rot_phase) % 4] if not self.on_ground else "◉"
            put(r_top, c - 1, "┏", 51)
            put(r_top, c, core, 226)
            put(r_top, c + 1, "┓", 51)
            put(r_bot, c - 1, "┗", 51)
            put(r_bot, c, "━", 87)
            put(r_bot, c + 1, "┛", 51)

        # Popups
        for pop_x, pop_r, txt, _, col in self.popups:
            ri = max(0, min(h - 1, int(round(pop_r))))
            ci = int(round(pop_x))
            for i, ch in enumerate(txt):
                put(ri, ci + i, ch, col)

        # Top HUD (Attempt # + Level %)
        left_h = f"ATTEMPT #{self.attempt}" if not self.auto_mode else "AUTO DEMO"
        for i, ch in enumerate(left_h):
            put(0, 1 + i, ch, 245 if self.auto_mode else 51)
        right_h = f"{int(self.progress):3d}% · SCORE {int(self.score):05d}"
        hx = max(len(left_h) + 3, w - len(right_h) - 1)
        for i, ch in enumerate(right_h):
            put(0, hx + i, ch, 226 if not self.auto_mode else 45)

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

        shift = int(self.track_phase)
        track = []
        cur = None
        for c in range(w):
            if c in bases:
                ch, col = "╩", bases[c]
            elif (c + shift) % 8 == 0:
                ch, col = "━", 99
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
