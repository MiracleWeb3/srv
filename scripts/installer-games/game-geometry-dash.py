import math
import random
import time


def _clamp(v):
    return 0 if v < 0 else (255 if v > 255 else int(v))


def _lerp_rgb(c1, c2, t):
    t = 0.0 if t < 0.0 else (1.0 if t > 1.0 else t)
    return (
        int(c1[0] + (c2[0] - c1[0]) * t),
        int(c1[1] + (c2[1] - c1[1]) * t),
        int(c1[2] + (c2[2] - c1[2]) * t),
    )


class Game:
    TITLE = "GEOMETRY DASH"
    CONTROLS = "[Space/↑] Прыжок / Орб ◎ · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # 7 rows
        self.sfx = sfx
        self.ground = height - 1
        self.px = 10
        self.y = 0.0
        self.vy = 0.0
        self.on_ground = True
        self.coyote_t = 0.0
        self.jump_buf_t = 0.0
        self.rot_phase = 0.0
        self.attempt = 1
        self.level = 1
        self.progress = 0.0
        self.score = 0.0
        self.best = 0
        self.speed = 27.0
        self.hitstop_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.orb_ring_t = 0.0
        self.orb_ring_pos = (0.0, 0.0)
        self.crash_timer = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 220
        self.auto_mode = True
        self.ever_played = False
        self.last_input_t = 0.0
        self.crashed_after_done = False
        self.track_phase = 0.0
        self.t = 0.0

        self.blocks = []
        self.spikes = []
        self.orbs = []
        self.pads = []
        # particles: [x, y, vx, vy, ch, ttl, max_ttl, rgb0, rgb1]
        self.particles = []
        self.popups = []
        # trail: [x, y, ttl, max_ttl]
        self.trail = []
        self.next_pattern = 0.0
        self._reset_course()

    def _reset_course(self):
        self.y = 0.0
        self.vy = 0.0
        self.on_ground = True
        self.coyote_t = 0.0
        self.jump_buf_t = 0.0
        self.rot_phase = 0.0
        self.progress = 0.0
        self.speed = 27.0
        self.trail = []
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

    def _sparks(self, x, y, count, rgb0, rgb1=(90, 20, 45), chs=("✦", "✧", "*", "▪", "▫")):
        for _ in range(count):
            ttl = random.uniform(0.22, 0.52)
            self.particles.append([
                x + random.uniform(-1.0, 1.0),
                y + random.uniform(0.0, 1.2),
                random.uniform(-15.0, 11.0),
                random.uniform(-3.0, 11.0),
                random.choice(chs),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _popup(self, x, row, txt, rgb):
        self.popups.append([float(x), float(row), txt, 0.70, rgb])

    def _shake(self, dur, mag=1.0):
        self.shake_t = max(self.shake_t, dur)
        self.shake_mag = max(self.shake_mag, mag)

    def on_key(self, action):
        if action in ("jump", "action"):
            self.last_input_t = time.monotonic()
            if self.auto_mode:
                self.auto_mode = False
                self.ever_played = True
                self.score = 0.0
                self.attempt = 1
                self.level = 1
                self.crash_timer = 0.0
            self.jump_buf_t = 0.13
            self._try_jump(from_user=True)

    def _try_jump(self, from_user=False):
        if self.crash_timer > 0:
            return False
        # 1. Check golden jump orbs ◎ first (generous rhythm window!)
        for orb in self.orbs:
            if not orb[2] and abs(orb[0] - self.px) <= 4.4 and abs(orb[1] - (self.y + 0.8)) <= 2.3:
                orb[2] = True
                self.vy = 18.4
                self.on_ground = False
                self.coyote_t = 0.0
                self.jump_buf_t = 0.0
                self.hitstop_t = 0.038
                self._shake(0.11, 0.9)
                self.orb_ring_t = 0.24
                self.orb_ring_pos = (orb[0], orb[1])
                self.border_flash = 0.16
                self.border_flash_col = 226
                self._sparks(orb[0], orb[1], 10, (255, 250, 165), (255, 130, 30))
                if from_user:
                    self.sfx.play("boost")
                    self._popup(self.px + 2, max(1, self.ground - int(round(self.y)) - 2), "ORB!", (255, 240, 105))
                return True
        # 2. Ground or Coyote-Time jump off floor / solid block
        if self.on_ground or self.coyote_t > 0.0:
            self.vy = 18.0
            self.on_ground = False
            self.coyote_t = 0.0
            self.jump_buf_t = 0.0
            self._sparks(self.px - 1, self.y, 5, (140, 255, 255), (30, 120, 220))
            if from_user:
                self.sfx.play("jump")
            return True
        return False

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
        self.blocks.append([start_x, 10, 2])
        self.spikes.append([start_x + 4.5, 2])
        self.pads.append([start_x - 3.5, 0])
        return 26.0

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.orb_ring_t = max(0.0, self.orb_ring_t - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0:
            self.shake_mag = 0.0

        if self.hitstop_t > 0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3] - 24.0 * dt, p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] + p[2] * dt < self.w
        ]
        self.popups = [
            [p[0], p[1] - dt * 2.0, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]
        self.trail = [
            (tx - self.speed * dt * 0.65, ty, ttl - dt, mttl)
            for tx, ty, ttl, mttl in self.trail if ttl - dt > 0 and tx >= 0
        ]

        if self.crash_timer > 0:
            self.crash_timer = max(0.0, self.crash_timer - dt)
            if self.crash_timer == 0 and not (download_done and self.crashed_after_done):
                self._reset_course()
            return

        # Autopilot preview
        if self.auto_mode:
            for orb in self.orbs:
                if not orb[2] and abs(orb[0] - self.px) <= 2.6 and abs(orb[1] - (self.y + 0.8)) <= 2.1:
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

        # Coyote time & buffered jump execution
        if self.on_ground:
            self.coyote_t = 0.09
        else:
            self.coyote_t = max(0.0, self.coyote_t - dt)
        if self.jump_buf_t > 0:
            self.jump_buf_t = max(0.0, self.jump_buf_t - dt)
            self._try_jump(from_user=not self.auto_mode)

        prev_y = self.y
        self.vy -= 52.0 * dt
        self.y += self.vy * dt
        self.on_ground = False

        if self.y <= 0.0:
            self.y = 0.0
            self.vy = 0.0
            self.on_ground = True

        if not self.on_ground:
            self.rot_phase += dt * 13.0
        else:
            self.rot_phase = 0.0

        move = self.speed * dt
        self.track_phase += move
        self.score += dt * 26.0
        self.progress += dt * 6.8
        if self.progress >= 100.0:
            self.progress = 0.0
            self.level += 1
            self.score += 500
            self.border_flash = 0.24
            self.border_flash_col = 82
            if not self.auto_mode:
                self.sfx.play("win")
                self._popup(self.px + 4, 2, f"STAGE {self.level}! +500", (120, 255, 150))
        self.speed = min(39.0, 27.0 + self.score * 0.015)
        if not self.auto_mode and int(self.score) > self.best:
            self.best = int(self.score)

        # Glowing ribbon trail behind cube
        if len(self.trail) < 8 and (not self.trail or abs(self.trail[-1][0] - (self.px - 1.5)) > 1.0):
            self.trail.append((float(self.px - 1.5), self.y, 0.22, 0.22))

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
                if prev_y >= bh - 0.38 and self.y <= bh and self.vy <= 0:
                    self.y = float(bh)
                    self.vy = 0.0
                    self.on_ground = True
                elif self.y < bh - 0.45 and self.y + 1.7 > 0:
                    hit = True
                    break

        # Launch pads
        for px_pad, py_pad in self.pads:
            if abs(px_pad - self.px) <= 2.2 and abs(self.y - py_pad) <= 0.6:
                self.vy = 22.2
                self.on_ground = False
                self.hitstop_t = 0.030
                self._shake(0.10, 0.8)
                self._sparks(self.px, self.y, 9, (135, 255, 165), (25, 155, 75))
                if not self.auto_mode:
                    self.sfx.play("boost")
                    self._popup(self.px + 2, max(1, self.ground - int(round(self.y)) - 2), "LAUNCH!", (120, 255, 145))

        # Spike collisions
        if not hit:
            for sx, sy in self.spikes:
                if abs(sx - self.px) <= 1.45 and self.y < sy + 0.85 and self.y + 1.6 > sy:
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
                self.crash_timer = 0.42
                self.hitstop_t = 0.048
                self._shake(0.25, 1.4)
                self.border_flash = 0.30
                self.border_flash_col = 196
                self.sfx.play("crash")
                if download_done:
                    self.crashed_after_done = True
                self._sparks(self.px, self.y + 0.8, 16, (125, 250, 255), (25, 90, 210), ("▪", "▫", "✦", "✧"))
                self._sparks(self.px, self.y + 0.8, 12, (255, 235, 160), (245, 35, 75), ("✦", "*", "·"))

    def render(self, use_color):
        w, h = self.w, self.h
        # Beat-synced subtle synthwave indigo pulse (clean & high-contrast!)
        beat = max(0.0, math.sin(self.t * 8.4)) ** 4
        b_add = int(beat * 7)
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [
            [[10 + r, 9 + r, 22 + r * 2 + b_add] if r > 0 else [11, 10, 24] for _ in range(w)]
            for r in range(h)
        ]

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0
        sh_y = int(round(random.uniform(-0.6 * self.shake_mag, 0.6 * self.shake_mag))) if self.shake_t > 0 else 0

        def add_glow(r0, c0, rgb, rad_r, rad_c, strength=1.0):
            if not use_color:
                return
            r0 += sh_y
            c0 += sh_x
            r_min, r_max = max(1, r0 - rad_r), min(h - 1, r0 + rad_r)
            c_min, c_max = max(0, c0 - rad_c), min(w - 1, c0 + rad_c)
            rr_s, rc_s = max(1.0, float(rad_r)), max(1.0, float(rad_c))
            for rr in range(r_min, r_max + 1):
                dr = (rr - r0) / rr_s
                for cc in range(c_min, c_max + 1):
                    dc = (cc - c0) / rc_s
                    d = math.sqrt(dr * dr + dc * dc)
                    if d < 1.0:
                        f = (1.0 - d) * (1.0 - d) * strength
                        bg = bgs[rr][cc]
                        bg[0] = _clamp(bg[0] + rgb[0] * f)
                        bg[1] = _clamp(bg[1] + rgb[1] * f)
                        bg[2] = _clamp(bg[2] + rgb[2] * f)

        def put(r, c, ch, fg, shake=True, bg_override=None):
            if shake:
                r += sh_y
                c += sh_x
            if 0 <= r < h and 0 <= c < w:
                chars[r][c] = ch
                fgs[r][c] = fg
                if bg_override is not None:
                    bgs[r][c] = list(bg_override)

        # Subtle cube motion ribbon
        for tx, ty, ttl, mttl in self.trail:
            frac = ttl / max(0.01, mttl)
            tr = max(1, min(self.ground, self.ground - int(round(ty))))
            tc = int(round(tx))
            col = _lerp_rgb((28, 36, 75), (65, 240, 255), frac)
            put(tr, tc, "═" if frac > 0.55 else ("─" if frac > 0.25 else "·"), col)
            add_glow(tr, tc, (45, 225, 255), 1, 2, 0.14 * frac)

        # 3D Beveled glowing neon platforms
        for bx, bw, bh in self.blocks:
            x0, x1 = int(round(bx)), int(round(bx + bw))
            top_r = self.ground - bh + 1
            add_glow(top_r, (x0 + x1) // 2, (45, 190, 255), 1, max(3, bw // 2 + 2), 0.18 + 0.08 * beat)
            for c in range(x0, x1):
                for r in range(top_r, self.ground + 1):
                    if r == top_r:
                        ch = "╔" if c == x0 else ("╗" if c == x1 - 1 else "═")
                        put(r, c, ch, (120, 245, 255), bg_override=(16, 42, 74))
                    else:
                        if c == x0 or c == x1 - 1:
                            put(r, c, "║", (65, 165, 245), bg_override=(14, 28, 56))
                        else:
                            grid_ch = "┼" if (c - x0) % 3 == 1 else "─"
                            put(r, c, grid_ch, (42, 95, 165), bg_override=(14, 24, 48))

        # Pulsing golden Jump Orbs ◎ with expanding activation ring!
        pulse_f = 0.5 + 0.5 * math.sin(self.t * 10.0)
        for ox, oy, used in self.orbs:
            if used:
                continue
            r = self.ground - int(round(oy))
            c = int(round(ox))
            add_glow(r, c, (255, 210, 45), 2, 4, 0.34 + 0.14 * pulse_f)
            orb_c = _lerp_rgb((255, 210, 45), (255, 255, 185), pulse_f)
            put(r, c, "◎" if pulse_f > 0.45 else "◉", orb_c)
            put(r, c - 1, "·", (255, 220, 85))
            put(r, c + 1, "·", (255, 220, 85))

        if self.orb_ring_t > 0:
            orx, ory = self.orb_ring_pos
            rr = self.ground - int(round(ory))
            rc = int(round(orx))
            add_glow(rr, rc, (255, 245, 130), 2, 5, 0.48 * (self.orb_ring_t / 0.24))

        # Emerald launch pads
        reflect = {}
        for px_pad, py_pad in self.pads:
            c = int(round(px_pad))
            r = self.ground - int(round(py_pad))
            add_glow(r, c, (55, 255, 125), 2, 4, 0.32 + 0.10 * pulse_f)
            pad_c = _lerp_rgb((55, 235, 115), (195, 255, 205), pulse_f)
            put(r, c - 1, "▲", (45, 220, 105))
            put(r, c, "▲", pad_c)
            put(r, c + 1, "▲", (45, 220, 105))
            if py_pad == 0:
                for dc in (-1, 0, 1):
                    reflect[c + dc] = ((65, 255, 130), "╩")

        # Crimson neon spikes with warning glow
        for sx, sy in self.spikes:
            c = int(round(sx))
            r = self.ground - int(round(sy))
            add_glow(r, c, (255, 38, 78), 2, 3, 0.28 + 0.08 * pulse_f)
            tip_c = _lerp_rgb((255, 45, 82), (255, 175, 160), pulse_f)
            put(r, c - 1, "◢", (235, 38, 70))
            put(r, c, "▲", tip_c)
            put(r, c + 1, "◣", (235, 38, 70))
            if sy == 0:
                for dc in (-1, 0, 1):
                    reflect[c + dc] = ((255, 45, 80), "╩")

        # RGB-fading shatter particles
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            frac = 1.0 - ttl / max(0.01, mttl)
            col = _lerp_rgb(rgb0, rgb1, frac)
            pr = self.ground - int(round(py))
            pc = int(round(px))
            put(pr, pc, ch, col)
            if ttl > mttl * 0.45:
                add_glow(pr, pc, rgb0, 1, 2, 0.22 * (1.0 - frac))

        # Iconic TrueColor Neon Cube (3×2 with glowing gold core & rotation)
        if self.crash_timer <= 0:
            r_bot = max(1, min(self.ground, self.ground - int(round(self.y))))
            r_top = max(0, r_bot - 1)
            c = self.px
            add_glow(r_bot, c, (55, 235, 255), 2, 4, 0.30)
            core = ("◉", "╱", "─", "╲")[int(self.rot_phase) % 4] if not self.on_ground else "◉"
            edge_c = (85, 245, 255)
            inner_bg = (16, 62, 92)
            put(r_top, c - 1, "┏", edge_c, bg_override=inner_bg)
            put(r_top, c, core, (255, 240, 105), bg_override=inner_bg)
            put(r_top, c + 1, "┓", edge_c, bg_override=inner_bg)
            put(r_bot, c - 1, "┗", edge_c, bg_override=inner_bg)
            put(r_bot, c, "▀", (255, 225, 85), bg_override=edge_c)
            put(r_bot, c + 1, "┛", edge_c, bg_override=inner_bg)
            if self.y <= 0.15:
                for dc in (-1, 0, 1):
                    reflect.setdefault(c + dc, ((75, 235, 255), None))

        # Floating popups
        for pop_x, pop_r, txt, ttl, rgb in self.popups:
            ri = max(0, min(h - 1, int(round(pop_r))))
            ci = int(round(pop_x))
            col = _lerp_rgb((35, 42, 75), rgb, min(1.0, ttl * 2.2))
            for i, ch in enumerate(txt):
                put(ri, ci + i, ch, col, shake=False)

        # Top HUD (Attempt + Live Progress Rail + Score)
        left_h = f"ATTEMPT #{self.attempt}" if not self.auto_mode else "AUTO DEMO"
        for i, ch in enumerate(left_h):
            put(0, 1 + i, ch, (145, 165, 205) if self.auto_mode else (95, 235, 255), shake=False)

        prog_w = 10 if w >= 62 else 6
        pfill = int(round((self.progress / 100.0) * prog_w))
        pbar = ("━" * pfill) + ("─" * (prog_w - pfill))
        mid_h = f"{pbar} {int(self.progress):2d}%"
        right_h = f"STG {self.level} · {int(self.score):05d}"
        rx = max(len(left_h) + 3, w - len(right_h) - 1)
        mx = len(left_h) + 3
        if mx + len(mid_h) + 2 < rx:
            for i, ch in enumerate(mid_h):
                col = (95, 250, 175) if i < pfill else ((195, 215, 240) if i > prog_w else (58, 72, 108))
                put(0, mx + i, ch, col, shake=False)
        for i, ch in enumerate(right_h):
            put(0, rx + i, ch, (255, 235, 105) if not self.auto_mode else (110, 205, 245), shake=False)

        # Emit optimal TrueColor ANSI rows
        rows = []
        for r in range(h):
            if not use_color:
                rows.append("".join(chars[r]))
                continue
            out = []
            cur_fg = None
            cur_bg = None
            for c in range(w):
                ch = chars[r][c]
                fg = fgs[r][c]
                bg = tuple(bgs[r][c])
                if fg != cur_fg or bg != cur_bg:
                    codes = []
                    if bg != cur_bg:
                        codes.append(f"48;2;{bg[0]};{bg[1]};{bg[2]}")
                        cur_bg = bg
                    if fg != cur_fg:
                        codes.append("39" if fg is None else f"38;2;{fg[0]};{fg[1]};{fg[2]}")
                        cur_fg = fg
                    out.append(f"\x1b[{';'.join(codes)}m")
                out.append(ch)
            out.append("\x1b[0m")
            rows.append("".join(out))

        # Beat-pulsing neon floor rail
        shift = int(self.track_phase)
        if not use_color:
            rows.append("".join((reflect[c][1] or "═") if c in reflect else ("━" if (c + shift) % 8 == 0 else "═") for c in range(w)))
            return rows

        track = []
        cur_fg = None
        cur_bg = None
        beat_c = _lerp_rgb((115, 75, 235), (215, 115, 255), beat)
        for c in range(w):
            if c in reflect:
                ref_rgb, ch_ov = reflect[c]
                ch = ch_ov if ch_ov else "▀"
                fg = ref_rgb
                bg = (ref_rgb[0] // 5, ref_rgb[1] // 5, ref_rgb[2] // 5)
            elif (c + shift) % 8 == 0:
                ch = "▀"
                fg = beat_c
                bg = (18, 14, 38)
            else:
                ch = "▀"
                fg = (54, 48, 92)
                bg = (12, 11, 26)
            if fg != cur_fg or bg != cur_bg:
                track.append(f"\x1b[38;2;{fg[0]};{fg[1]};{fg[2]};48;2;{bg[0]};{bg[1]};{bg[2]}m")
                cur_fg, cur_bg = fg, bg
            track.append(ch)
        track.append("\x1b[0m")
        rows.append("".join(track))
        return rows
