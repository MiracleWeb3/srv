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
    TITLE = "CYBER RUNNER"
    CONTROLS = "[Space/↑] Прыжок×2 · [↓] Слайд/Слэм · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # 7 playfield rows (0=sky HUD, 1..6=gameplay lane)
        self.sfx = sfx
        self.ground = height - 1
        self.player_x = 10
        self.y = 0.0
        self.vy = 0.0
        self.jumps_used = 0
        self.coyote_t = 0.0
        self.jump_buf_t = 0.0
        self.duck_timer = 0.0
        self.slam_active = False
        self.boost_flash = 0.0
        self.hitstop_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0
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
        self.speed = 26.0
        self.stride_t = 0.0
        self.track_phase = 0.0
        self.next_spawn = 18.0

        self.obstacles = [
            [float(max(26, min(width - 28, 34))), "spike"],
            [float(max(50, min(width - 6, 62))), "pad"],
        ]
        self.gems = [
            [float(max(27, min(width - 27, 35))), self.ground - 3],
            [float(max(54, min(width - 4, 67))), self.ground - 4],
            [float(max(57, min(width - 2, 70))), self.ground - 4],
        ]
        # particles: [x, y, vx, vy, ch, ttl, max_ttl, rgb0, rgb1]
        self.particles = []
        # popups: [x, row, txt, ttl, rgb]
        self.popups = []
        # trail: [x, row, ttl, max_ttl, rgb]
        self.trail = []
        # Sparse upper-sky stars ONLY (rows 0..1) so gameplay stays crisp!
        self.stars = [
            (
                random.uniform(0, width),
                random.choice([0, 0, 1]),
                random.choice(["·", "·", "∙", "✦"]),
                random.choice([(95, 120, 175), (140, 115, 185), (110, 165, 195)]),
                random.uniform(0.0, 6.28),
            )
            for _ in range(max(10, width // 7))
        ]

    def _sparks(self, x, y, count, rgb0, rgb1=(95, 22, 42)):
        for _ in range(count):
            ttl = random.uniform(0.18, 0.48)
            self.particles.append([
                x + random.uniform(-0.8, 0.8),
                y + random.uniform(-0.2, 0.5),
                random.uniform(-14.0, 7.0),
                random.uniform(1.0, 9.5),
                random.choice(["✦", "✧", "*", "·", "°"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _popup(self, x, row, txt, rgb):
        self.popups.append([float(x), float(row), txt, 0.72, rgb])

    def _shake(self, dur, mag=1.0):
        self.shake_t = max(self.shake_t, dur)
        self.shake_mag = max(self.shake_mag, mag)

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
            self.jump_buf_t = 0.13
            self._try_jump(from_user=True)
        elif action in ("down", "slow"):
            self._take_control()
            self._duck(from_user=True)

    def _try_jump(self, from_user=False):
        if self.crash_timer > 0:
            return False
        self.duck_timer = 0.0
        self.slam_active = False
        if self.y <= 0.10 or self.coyote_t > 0.0:
            self.vy = 16.8
            self.jumps_used = 1
            self.coyote_t = 0.0
            self.jump_buf_t = 0.0
            self._sparks(self.player_x - 1, 0.15, 5, (140, 255, 255), (25, 110, 175))
            if from_user:
                self.sfx.play("jump")
            return True
        if self.jumps_used < 2:
            self.vy = 14.6
            self.jumps_used = 2
            self.jump_buf_t = 0.0
            self.boost_flash = 0.26
            self._sparks(self.player_x - 1, self.y, 8, (255, 245, 150), (255, 90, 35))
            if from_user:
                self.sfx.play("boost")
                self._popup(self.player_x + 2, max(1, self.ground - int(round(self.y)) - 1), "BOOST!", (255, 225, 85))
            return True
        return False

    def _duck(self, from_user=False):
        if self.crash_timer > 0:
            return
        if self.y > 0.18:
            self.vy = min(self.vy, -25.0)
            self.slam_active = True
            self._sparks(self.player_x, self.y, 4, (80, 235, 255), (25, 85, 165))
        else:
            self.duck_timer = 0.44
            self._sparks(self.player_x - 1.5, 0.1, 4, (255, 215, 80), (190, 75, 25))
            if from_user:
                self.sfx.play("jump")

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.stride_t += dt
        self.boost_flash = max(0.0, self.boost_flash - dt)
        self.duck_timer = max(0.0, self.duck_timer - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.border_flash = max(0.0, self.border_flash - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0:
            self.shake_mag = 0.0

        # Brief impact hitstop for crisp arcade punch
        if self.hitstop_t > 0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        if self.combo_timer > 0:
            self.combo_timer = max(0.0, self.combo_timer - dt)
            if self.combo_timer == 0:
                self.combo = 1

        self.stars = [
            ((sx - dt * (2.5 if sr == 0 else 5.2)) % self.w, sr, ch, rgb, ph)
            for sx, sr, ch, rgb, ph in self.stars
        ]
        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3] - 18.0 * dt, p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] + p[2] * dt < self.w
        ]
        self.popups = [
            [p[0], p[1] - dt * 2.1, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]
        self.trail = [
            (tx - self.speed * dt * 0.55, tr, ttl - dt, mttl, rgb)
            for tx, tr, ttl, mttl, rgb in self.trail if ttl - dt > 0 and tx >= 0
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
                    elif self.y <= 0.10:
                        self._try_jump(False)
                    break

        # Coyote time & jump buffer
        if self.y <= 0.08:
            self.coyote_t = 0.09
        else:
            self.coyote_t = max(0.0, self.coyote_t - dt)
        if self.jump_buf_t > 0:
            self.jump_buf_t = max(0.0, self.jump_buf_t - dt)
            if self.y <= 0.10:
                self._try_jump(from_user=not self.auto_mode)

        # Physics
        was_air = self.y > 0.15
        self.vy -= 43.0 * dt
        self.y += self.vy * dt
        if self.y <= 0.0:
            self.y = 0.0
            if was_air and self.slam_active:
                self.slam_active = False
                self._shake(0.10, 0.8)
                self._sparks(self.player_x, 0.15, 8, (150, 255, 255), (30, 120, 220))
            self.vy = 0.0
            self.jumps_used = 0
        elif self.y > self.ground - 1.2:
            self.y = self.ground - 1.2
            self.vy = min(self.vy, 0.0)

        # RGB fading speed afterimage
        fever = self.combo >= 4
        if self.y > 0.25 or self.speed > 28.0 or fever:
            cur_r = max(1, self.ground - int(round(self.y)))
            if len(self.trail) < 7 and (not self.trail or abs(self.trail[-1][0] - (self.player_x - 1.8)) > 1.0):
                tr_col = (255, 215, 80) if fever else ((255, 185, 65) if self.boost_flash > 0 else (45, 225, 255))
                self.trail.append((float(self.player_x - 1.8), cur_r, 0.18, 0.18, tr_col))

        move = self.speed * dt
        self.track_phase += move
        self.score += dt * 22.0 * (1.0 + 0.18 * (self.combo - 1))
        self.speed = min(41.0, 26.0 + self.score * 0.022)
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
                for k_i in range(3):
                    self.gems.append([sx + 6 + k_i * 3.5, max(1, self.ground - 4)])
                min_gap = max(24.0, self.speed * 0.85)
            else:
                if random.random() < 0.74:
                    grow = self.ground - 3 if kind != "drone" else self.ground - 4
                    self.gems.append([sx + 1.0, max(1, grow)])
                min_gap = max(18.0, self.speed * 0.68)
            self.next_spawn = random.uniform(min_gap, min_gap + 10.0)

        py_row = self.ground - int(round(self.y))
        ducking = self.duck_timer > 0 and self.y <= 0.08
        p_rows = {self.ground} if ducking else {max(1, py_row - 1), min(self.ground, py_row)}
        p_cols = {self.player_x - 1, self.player_x, self.player_x + 1}

        # Collect glowing golden shards
        kept = []
        for gx, grow in self.gems:
            gc = int(round(gx))
            if (self.player_x - 2 <= gc <= self.player_x + 2) and (grow in p_rows or (grow - 1) in p_rows):
                pts = 25 * self.combo
                self.score += pts
                self.combo = min(5, self.combo + 1)
                self.combo_timer = 3.6
                if not self.auto_mode:
                    self.best = max(self.best, int(self.score))
                    self.border_flash = 0.16
                    self.border_flash_col = 220
                    self.sfx.play("coin")
                    tag = f"+{pts}" if self.combo <= 2 else (f"FEVER +{pts}" if self.combo >= 4 else f"+{pts} x{self.combo}")
                    self._popup(gx, max(1, grow - 1), tag, (255, 240, 110))
                self._sparks(gx, self.ground - grow, 7, (255, 250, 160), (255, 130, 30))
            else:
                kept.append([gx, grow])
        self.gems = kept

        # Obstacles & launch pads
        hit = False
        for ox, kind in self.obstacles:
            oc = int(round(ox))
            if kind == "pad":
                if self.y <= 0.25 and (p_cols & {oc - 1, oc, oc + 1}):
                    self.vy = 20.8
                    self.jumps_used = 1
                    self.boost_flash = 0.34
                    self.hitstop_t = 0.032
                    self._shake(0.11, 0.9)
                    self._sparks(self.player_x, 0.2, 10, (140, 255, 165), (25, 150, 75))
                    if not self.auto_mode:
                        self.sfx.play("boost")
                        self._popup(self.player_x + 2, self.ground - 2, "LAUNCH!", (120, 255, 145))
                continue
            if kind == "spike":
                o_cols, o_rows = {oc - 1, oc, oc + 1}, {self.ground}
            elif kind == "wall":
                o_cols, o_rows = {oc, oc + 1}, {self.ground - 1, self.ground}
            else:
                o_cols, o_rows = {oc - 1, oc, oc + 1}, {self.ground - 1}
            if (o_cols & p_cols) and (o_rows & p_rows):
                hit = True
                break

        if hit:
            if self.auto_mode:
                self._try_jump(False)
            else:
                self.best = max(self.best, int(self.score))
                self.score = 0.0
                self.combo = 1
                self.combo_timer = 0.0
                self.speed = 26.0
                self.crash_timer = 0.40
                self.hitstop_t = 0.045
                self._shake(0.24, 1.4)
                self.border_flash = 0.28
                self.border_flash_col = 196
                self.sfx.play("crash")
                if download_done:
                    self.crashed_after_done = True
                self.obstacles = [o for o in self.obstacles if o[0] > self.player_x + 14]
                self._sparks(self.player_x, self.y + 0.6, 18, (255, 245, 200), (235, 35, 65))

    def render(self, use_color):
        w, h = self.w, self.h
        # Deep cyber-night OLED canvas gradient (clean & dark for max contrast!)
        base_bg = [
            [(9, 11, 21) if r == 0 else (8 + r, 10 + r, 19 + r * 2) for _ in range(w)]
            for r in range(h)
        ]
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [[list(base_bg[r][c]) for c in range(w)] for r in range(h)]

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0
        sh_y = int(round(random.uniform(-0.6 * self.shake_mag, 0.6 * self.shake_mag))) if self.shake_t > 0 else 0

        def add_glow(r0, c0, rgb, rad_r, rad_c, strength=1.0):
            if not use_color:
                return
            r0 += sh_y
            c0 += sh_x
            r_min = max(1, r0 - rad_r)
            r_max = min(h - 1, r0 + rad_r)
            c_min = max(0, c0 - rad_c)
            c_max = min(w - 1, c0 + rad_c)
            rr_s = max(1.0, float(rad_r))
            rc_s = max(1.0, float(rad_c))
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

        # Twinkling upper-sky stars ONLY
        for sx, sr, ch, rgb, ph in self.stars:
            tw = 0.55 + 0.45 * math.sin(self.stride_t * 4.5 + ph)
            put(sr, int(sx), ch, (int(rgb[0] * tw), int(rgb[1] * tw), int(rgb[2] * tw)), shake=False)

        # Smooth RGB-fading afterimage trail
        for tx, tr, ttl, mttl, rgb in self.trail:
            frac = ttl / max(0.01, mttl)
            col = _lerp_rgb((24, 34, 58), rgb, frac)
            put(tr, int(round(tx)), "▓" if frac > 0.6 else ("▒" if frac > 0.3 else "░"), col)
            add_glow(tr, int(round(tx)), rgb, 1, 2, 0.16 * frac)

        # Spinning golden shards with radial warm bloom
        pulse_f = 0.5 + 0.5 * math.sin(self.stride_t * 9.0)
        g_ch = "◆" if int(self.stride_t * 6) % 2 == 0 else "◇"
        g_col = _lerp_rgb((255, 200, 50), (255, 250, 175), pulse_f)
        for gx, grow in self.gems:
            gc = int(round(gx))
            add_glow(grow, gc, (255, 195, 40), 1, 3, 0.22 + 0.10 * pulse_f)
            put(grow, gc, g_ch, g_col)

        # High-contrast glowing obstacles & wet-pavement ground reflections
        reflect = {}  # col -> (rgb, ch_override)
        for ox, kind in self.obstacles:
            c = int(round(ox))
            if kind == "spike":
                add_glow(self.ground, c, (255, 38, 72), 2, 4, 0.28 + 0.08 * pulse_f)
                tip_col = _lerp_rgb((255, 45, 78), (255, 165, 150), pulse_f)
                put(self.ground, c - 1, "◢", (235, 38, 68))
                put(self.ground, c, "▲", tip_col)
                put(self.ground, c + 1, "◣", (235, 38, 68))
                for dc in (-2, -1, 0, 1, 2):
                    reflect[c + dc] = ((255, 45, 75) if abs(dc) <= 1 else (120, 24, 42), "╩" if abs(dc) <= 1 else None)
                if c - 4 > self.player_x + 2:
                    reflect.setdefault(c - 4, ((255, 215, 70), "▴"))
            elif kind == "wall":
                add_glow(self.ground - 1, c, (255, 75, 45), 2, 3, 0.28)
                top_c = _lerp_rgb((255, 130, 45), (255, 210, 95), pulse_f)
                put(self.ground - 1, c, "▐", top_c)
                put(self.ground - 1, c + 1, "▓", (255, 55, 70))
                put(self.ground, c, "▐", (240, 45, 65))
                put(self.ground, c + 1, "█", (215, 32, 58))
                reflect[c] = ((255, 65, 65), "╩")
                reflect[c + 1] = ((255, 65, 65), "╩")
            elif kind == "drone":
                add_glow(self.ground - 1, c, (255, 45, 215), 2, 4, 0.26)
                core_c = _lerp_rgb((255, 60, 225), (255, 220, 255), pulse_f)
                put(self.ground - 1, c - 1, "◄", (230, 85, 255))
                put(self.ground - 1, c, "◉" if pulse_f > 0.5 else "◈", core_c)
                put(self.ground - 1, c + 1, "►", (230, 85, 255))
                # Subtle crimson laser sightline ahead for unmistakable slide-or-jump cue
                for k_i in range(2, 6):
                    sc = c - k_i
                    if sc > self.player_x + 2 and 0 <= sc < w and chars[self.ground - 1][sc] == " ":
                        fade = 1.0 - (k_i - 2) / 4.5
                        put(self.ground - 1, sc, "·", (int(240 * fade), int(45 * fade), int(125 * fade)))
            elif kind == "pad":
                add_glow(self.ground, c, (45, 255, 120), 2, 4, 0.30 + 0.10 * pulse_f)
                pad_c = _lerp_rgb((55, 235, 115), (190, 255, 200), pulse_f)
                put(self.ground, c - 1, "▄", (45, 220, 105))
                put(self.ground, c, "▲", pad_c)
                put(self.ground, c + 1, "▄", (45, 220, 105))
                for dc in (-2, -1, 0, 1, 2):
                    reflect[c + dc] = ((65, 255, 130) if abs(dc) <= 1 else (28, 125, 65), "╩" if abs(dc) <= 1 else None)

        # RGB-fading sparks with subtle glow
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            frac = 1.0 - ttl / max(0.01, mttl)
            col = _lerp_rgb(rgb0, rgb1, frac)
            pr = self.ground - int(round(py))
            pc = int(round(px))
            put(pr, pc, ch, col)
            if ttl > mttl * 0.5:
                add_glow(pr, pc, rgb0, 1, 2, 0.18 * (1.0 - frac))

        # Half-block TrueColor Cyber-Runner with visor & neon aura
        px = self.player_x
        fever = self.combo >= 4
        aura = (255, 215, 75) if fever else ((255, 195, 70) if self.boost_flash > 0 else (45, 235, 255))
        body_c = (255, 245, 160) if fever else (65, 240, 255)
        visor_c = (255, 255, 255)
        if self.crash_timer > 0:
            add_glow(self.ground, px, (255, 50, 70), 2, 5, 0.55)
            for i, ch in enumerate("✦✕✦"):
                put(self.ground, px - 1 + i, ch, (255, 235, 180) if i == 1 else (255, 60, 85))
        elif self.duck_timer > 0 and self.y <= 0.08:
            add_glow(self.ground, px, (255, 195, 60), 1, 4, 0.30)
            put(self.ground, px - 2, "·", (255, 200, 65))
            put(self.ground, px - 1, "▄", body_c)
            put(self.ground, px, "▄", body_c)
            put(self.ground, px + 1, "▀", visor_c, bg_override=body_c)
            reflect.setdefault(px, (aura, None))
        elif self.y > 0.15:
            r_low = max(1, self.ground - int(round(self.y)))
            r_top = max(0, r_low - 1)
            add_glow(r_low, px, aura, 2, 4, 0.34 if self.boost_flash > 0 else 0.24)
            put(r_top, px - 1, "◢", body_c)
            put(r_top, px, "▀", visor_c, bg_override=body_c)
            put(r_top, px + 1, "◣", body_c)
            if self.boost_flash > 0:
                put(r_low, px - 1, "✦", (255, 225, 80))
                put(r_low, px, "▀", body_c)
                put(r_low, px + 1, "✦", (255, 225, 80))
            else:
                put(r_low, px, "▀", body_c)
            if self.vy > 1.0 and r_low + 1 < h:
                put(r_low + 1, px, "▼" if self.boost_flash > 0 else "▾", (255, 165, 55) if self.boost_flash > 0 else (255, 225, 90))
            reflect.setdefault(px, ((25, 110, 140), None))
        else:
            add_glow(self.ground, px, aura, 2, 4, 0.25)
            stride = int(self.stride_t * 14) % 4
            low_sp = ("▀▛▘", "▀▚▖", "▀▜▖", "▀▞▘")[stride]
            put(self.ground - 1, px - 1, "▄", body_c)
            put(self.ground - 1, px, "▀", visor_c, bg_override=body_c)
            put(self.ground - 1, px + 1, "▄", body_c)
            for i, ch in enumerate(low_sp):
                put(self.ground, px - 1 + i, ch, body_c)
            for dc in (-1, 0, 1):
                reflect.setdefault(px + dc, (aura, None))

        # Floating popups
        for pop_x, pop_r, txt, ttl, rgb in self.popups:
            ri = max(0, min(h - 1, int(round(pop_r))))
            ci = int(round(pop_x))
            fade = min(1.0, ttl * 2.2)
            col = _lerp_rgb((35, 42, 65), rgb, fade)
            for i, ch in enumerate(txt):
                put(ri, ci + i, ch, col, shake=False)

        # Clean unshaken Top HUD (row 0)
        spd_x = self.speed / 26.0
        left_tag = "FEVER OVERDRIVE" if fever else ("AUTO DEMO" if self.auto_mode else f"SPEED {spd_x:.1f}x")
        left_rgb = (255, 215, 75) if fever else ((90, 195, 235) if self.auto_mode else (115, 215, 245))
        for i, ch in enumerate(left_tag):
            put(0, 1 + i, ch, left_rgb, shake=False)

        hud = f"{'x' + str(self.combo) + ' · ' if self.combo > 1 else ''}SCORE {int(self.score):05d}"
        hud_rgb = (255, 235, 100) if self.combo > 1 else (235, 200, 95)
        hx = max(len(left_tag) + 3, w - len(hud) - 1)
        for i, ch in enumerate(hud):
            put(0, hx + i, ch, hud_rgb, shake=False)

        # Emit optimal 24-bit TrueColor ANSI rows (guaranteed exact width w + trailing reset)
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
                        if fg is None:
                            codes.append("39")
                        else:
                            codes.append(f"38;2;{fg[0]};{fg[1]};{fg[2]}")
                        cur_fg = fg
                    out.append(f"\x1b[{';'.join(codes)}m")
                out.append(ch)
            out.append("\x1b[0m")
            rows.append("".join(out))

        # Wet neon cyber-pavement ground rail (reflects entity colors directly!)
        shift = int(self.track_phase)
        if not use_color:
            track = "".join(
                (reflect[c][1] or "═") if c in reflect else ("━" if (c + shift) % 10 == 0 else "═")
                for c in range(w)
            )
            rows.append(track)
            return rows

        track = []
        cur_fg = None
        cur_bg = None
        for c in range(w):
            if c in reflect:
                ref_rgb, ch_ov = reflect[c]
                ch = ch_ov if ch_ov else ("━" if (c + shift) % 6 == 0 else "▀")
                fg = ref_rgb
                bg = (ref_rgb[0] // 5, ref_rgb[1] // 5, ref_rgb[2] // 5)
            elif (c + shift) % 10 == 0:
                ch = "▀"
                fg = (70, 230, 255) if not fever else (255, 215, 75)
                bg = (14, 24, 38)
            else:
                ch = "▀"
                fg = (42, 54, 82)
                bg = (11, 14, 24)
            if fg != cur_fg or bg != cur_bg:
                track.append(f"\x1b[38;2;{fg[0]};{fg[1]};{fg[2]};48;2;{bg[0]};{bg[1]};{bg[2]}m")
                cur_fg, cur_bg = fg, bg
            track.append(ch)
        track.append("\x1b[0m")
        rows.append("".join(track))
        return rows
