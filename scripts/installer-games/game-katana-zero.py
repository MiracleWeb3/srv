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
    TITLE = "KATANA ZERO"
    CONTROLS = "[Space] Слэш/Отбить · [↑] Прыжок · [↓/x] Chronos · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # 7 rows
        self.sfx = sfx
        self.ground = height - 1
        self.px = 11
        self.y = 0.0
        self.vy = 0.0
        self.slash_timer = 0.0
        self.slash_cd = 0.0
        self.chronos = 1.0
        self.slow_active = False
        self.slow_hold = 0.0
        self.hitstop_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.crash_timer = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 201
        self.auto_mode = True
        self.ever_played = False
        self.last_input_t = 0.0
        self.crashed_after_done = False
        self.score = 0.0
        self.kills = 0
        self.combo = 1
        self.combo_timer = 0.0
        self.best = 0
        self.speed = 21.0
        self.t = 0.0
        self.track_phase = 0.0
        self.next_spawn = 20.0

        # enemies: [x, kind, telegraph_t, fired, alive]
        self.enemies = [
            [float(max(38, min(width - 18, 46))), "gunner", 0.48, False, True],
            [float(max(58, min(width - 4, 68))), "guard", 0.0, False, True],
        ]
        # bullets: [x, row, vx, reflected]
        self.bullets = []
        # slash_scars: [x, row, ttl, max_ttl, rgb]
        self.scars = []
        # particles: [x, y, vx, vy, ch, ttl, max_ttl, rgb0, rgb1]
        self.particles = []
        self.popups = []

    def _sparks(self, x, y, count, rgb0, rgb1=(125, 18, 72)):
        for _ in range(count):
            ttl = random.uniform(0.18, 0.48)
            self.particles.append([
                x + random.uniform(-1.0, 1.0),
                y + random.uniform(0.0, 1.1),
                random.uniform(-17.0, 15.0),
                random.uniform(-2.0, 10.0),
                random.choice(["✦", "✧", "╱", "╲", "*", "·"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _popup(self, x, row, txt, rgb):
        self.popups.append([float(x), float(row), txt, 0.80, rgb])

    def _shake(self, dur, mag=1.0):
        self.shake_t = max(self.shake_t, dur)
        self.shake_mag = max(self.shake_mag, mag)

    def _take_control(self):
        self.last_input_t = time.monotonic()
        if self.auto_mode:
            self.auto_mode = False
            self.ever_played = True
            self.score = 0.0
            self.kills = 0
            self.combo = 1
            self.crash_timer = 0.0

    def on_key(self, action):
        self._take_control()
        if self.crash_timer > 0:
            return
        if action in ("action", "right"):
            self._slash(from_user=True)
        elif action == "jump":
            self._jump(from_user=True)
        elif action in ("down", "slow"):
            if self.chronos > 0.14:
                self.slow_hold = 0.90
                self.sfx.play("slowmo")

    def _jump(self, from_user=False):
        if self.y <= 0.10:
            self.vy = 16.8
            self._sparks(self.px - 1, 0.1, 5, (255, 75, 225), (120, 20, 140))
            if from_user:
                self.sfx.play("jump")

    def _slash(self, from_user=False):
        if self.slash_cd > 0:
            return
        self.slash_timer = 0.22
        self.slash_cd = 0.25
        self._sparks(self.px + 3.5, self.y + 0.8, 6, (210, 255, 255), (35, 195, 255))
        if from_user:
            self.sfx.play("slash")

        deflected_any = False
        for b in self.bullets:
            if not b[3] and (self.px - 1.5 <= b[0] <= self.px + 9.8):
                b[3] = True
                b[2] = abs(b[2]) * 1.50
                deflected_any = True
                self.score += 65 * self.combo
                self.combo = min(6, self.combo + 1)
                self.combo_timer = 3.8
                self.hitstop_t = 0.055
                self._shake(0.16, 1.2)
                self.border_flash = 0.20
                self.border_flash_col = 51
                self.scars.append([b[0], b[1], 0.34, 0.34, (130, 255, 255)])
                self._sparks(b[0], self.ground - b[1], 14, (240, 255, 255), (35, 210, 255))
                if not self.auto_mode:
                    self.best = max(self.best, int(self.score))
                    self.sfx.play("deflect")
                    self._popup(b[0], max(1, b[1] - 1), "DEFLECT!", (120, 255, 255))

        sliced_count = 0
        for e in self.enemies:
            if not e[4] or e[1] == "mine":
                continue
            if self.px - 1.2 <= e[0] <= self.px + 9.0:
                e[4] = False
                sliced_count += 1
                self.kills += 1
                pts = 55 * self.combo
                self.score += pts
                self.combo = min(6, self.combo + 1)
                self.combo_timer = 3.8
                self.hitstop_t = max(self.hitstop_t, 0.050)
                self._shake(0.15, 1.1)
                self.border_flash = 0.16
                self.border_flash_col = 201
                self.scars.append([e[0], self.ground - 1, 0.42, 0.42, (255, 70, 225)])
                self._sparks(e[0], 0.8, 12, (255, 120, 240), (195, 20, 95))
                self._sparks(e[0], 0.8, 7, (190, 255, 255), (35, 185, 245))
                if not self.auto_mode:
                    self.best = max(self.best, int(self.score))
                    if not deflected_any and sliced_count == 1:
                        self.sfx.play("coin")
                    tag = "DOUBLE SLASH!" if sliced_count >= 2 else (f"x{self.combo} SLASH!" if self.combo >= 3 else f"SLASH +{pts}")
                    self._popup(e[0], self.ground - 3, tag, (255, 105, 240))

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.slash_timer = max(0.0, self.slash_timer - dt)
        self.slash_cd = max(0.0, self.slash_cd - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0:
            self.shake_mag = 0.0

        # Signature Katana Zero hitstop impact freeze!
        if self.hitstop_t > 0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        if self.combo_timer > 0:
            self.combo_timer = max(0.0, self.combo_timer - dt)
            if self.combo_timer == 0:
                self.combo = 1

        if self.slow_hold > 0 and self.chronos > 0.02:
            self.slow_active = True
            self.slow_hold = max(0.0, self.slow_hold - dt)
            self.chronos = max(0.0, self.chronos - dt * 0.52)
            w_dt = dt * 0.26
        else:
            self.slow_active = False
            self.slow_hold = 0.0
            self.chronos = min(1.0, self.chronos + dt * 0.24)
            w_dt = dt

        self.particles = [
            [p[0] + p[2] * w_dt, p[1] + p[3] * w_dt, p[2], p[3] - 12.0 * w_dt, p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] + p[2] * w_dt < self.w
        ]
        self.scars = [
            [s[0] - self.speed * w_dt * 0.45, s[1], s[2] - dt, s[3], s[4]]
            for s in self.scars if s[2] - dt > 0 and s[0] > -4
        ]
        self.popups = [
            [p[0], p[1] - dt * 1.8, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]

        if self.crash_timer > 0:
            return

        # Cinematic autopilot demo
        if self.auto_mode:
            for b in self.bullets:
                if not b[3] and 1.5 <= b[0] - self.px <= 7.8:
                    self._slash(False)
                    break
            for e in self.enemies:
                if not e[4]:
                    continue
                dx = e[0] - self.px
                if e[1] == "mine" and 2.0 <= dx <= 6.5 and self.y <= 0.10:
                    self._jump(False)
                    break
                if e[1] != "mine" and 1.5 <= dx <= 7.2:
                    self._slash(False)
                    break

        self.vy -= 42.0 * dt
        self.y += self.vy * dt
        if self.y <= 0.0:
            self.y = 0.0
            self.vy = 0.0

        move = self.speed * w_dt
        self.track_phase += move
        self.score += w_dt * 16.0
        self.speed = min(32.0, 21.0 + self.kills * 0.45)
        if not self.auto_mode and int(self.score) > self.best:
            self.best = int(self.score)

        for e in self.enemies:
            if not e[4]:
                continue
            spd_mult = 1.35 if e[1] == "guard" else 1.0
            e[0] -= move * spd_mult
            if e[1] == "gunner" and not e[3] and e[0] < self.w - 8:
                e[2] -= w_dt
                if e[2] <= 0:
                    e[3] = True
                    self.bullets.append([e[0] - 2.0, self.ground - 1, -35.0, False])

        self.enemies = [e for e in self.enemies if e[4] and e[0] > -4]

        kept_b = []
        for b in self.bullets:
            b[0] += b[2] * w_dt
            if not (0 <= b[0] < self.w):
                continue
            if b[3]:
                hit_enemy = False
                for e in self.enemies:
                    if e[4] and e[1] != "mine" and abs(e[0] - b[0]) <= 2.5:
                        e[4] = False
                        hit_enemy = True
                        self.kills += 1
                        pts = 110 * self.combo
                        self.score += pts
                        self.hitstop_t = 0.045
                        self._shake(0.14, 1.0)
                        self.scars.append([e[0], self.ground - 1, 0.40, 0.40, (120, 255, 255)])
                        self._sparks(e[0], 0.8, 14, (220, 255, 255), (45, 210, 255))
                        if not self.auto_mode:
                            self.best = max(self.best, int(self.score))
                            self.sfx.play("coin")
                            self._popup(e[0], self.ground - 3, f"COUNTER +{pts}", (125, 255, 175))
                        break
                if hit_enemy:
                    continue
            kept_b.append(b)
        self.bullets = kept_b

        self.next_spawn -= move
        if self.next_spawn <= 0:
            kind = random.choices(["gunner", "guard", "mine"], weights=[45, 35, 20])[0]
            self.enemies.append([float(self.w + 2), kind, 0.50, False, True])
            self.next_spawn = random.uniform(22.0, 32.0)

        hit = False
        if self.slash_timer <= 0:
            for b in self.bullets:
                if not b[3] and abs(b[0] - self.px) <= 1.5 and self.y < 1.3:
                    hit = True
                    break
        if not hit:
            for e in self.enemies:
                if not e[4]:
                    continue
                if e[1] == "mine":
                    if abs(e[0] - self.px) <= 1.5 and self.y < 0.75:
                        hit = True
                        break
                elif self.slash_timer <= 0 and abs(e[0] - self.px) <= 1.5 and self.y < 1.4:
                    hit = True
                    break

        if hit:
            if self.auto_mode:
                self._slash(False)
            else:
                self.best = max(self.best, int(self.score))
                self.score = 0.0
                self.kills = 0
                self.combo = 1
                self.crash_timer = 0.44
                self.hitstop_t = 0.055
                self._shake(0.26, 1.4)
                self.border_flash = 0.30
                self.border_flash_col = 196
                self.sfx.play("crash")
                if download_done:
                    self.crashed_after_done = True
                self.bullets = []
                self.enemies = [e for e in self.enemies if e[0] > self.px + 16]
                self._sparks(self.px, self.y + 0.8, 18, (255, 235, 190), (245, 30, 70))

    def render(self, use_color):
        w, h = self.w, self.h
        # Neo-noir New Mecca canvas -> transitions into crystalline ice-blue Chronos tint!
        if self.slow_active:
            shimmer = int(4 * math.sin(self.t * 14.0))
            bgs = [
                [[8, 22 + r * 2 + shimmer, 40 + r * 3 + shimmer] if r > 0 else [8, 20, 36] for _ in range(w)]
                for r in range(h)
            ]
        else:
            bgs = [
                [[11 + r, 8 + r, 22 + r * 2] if r > 0 else [12, 9, 23] for _ in range(w)]
                for r in range(h)
            ]
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]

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

        # Lingering diagonal katana slash scars!
        for sx, sr, ttl, mttl, rgb in self.scars:
            frac = ttl / max(0.01, mttl)
            sc = int(round(sx))
            col = _lerp_rgb((35, 22, 55), rgb, frac)
            add_glow(sr, sc, rgb, 2, 4, 0.42 * frac)
            put(max(1, sr - 1), sc + 1, "╱", col)
            put(sr, sc, "╱", _lerp_rgb(rgb, (255, 255, 255), frac * 0.5))
            put(min(h - 1, sr + 1), sc - 1, "╱", col)

        pulse_f = 0.5 + 0.5 * math.sin(self.t * 11.0)
        reflect = {}

        # Enemies with red laser telegraph sightline
        for ex, kind, tele, fired, alive in self.enemies:
            if not alive:
                continue
            c = int(round(ex))
            if kind == "gunner":
                if not fired and tele < 0.45:
                    # Pulsing amber '!' + crisp crimson aiming sightline!
                    put(self.ground - 2, c, "!", (255, 240, 85))
                    add_glow(self.ground - 1, c - 1, (255, 50, 75), 1, 3, 0.25)
                    for sc in range(max(self.px + 2, c - 10), max(0, c - 1)):
                        if sc < w and chars[self.ground - 1][sc] == " ":
                            put(self.ground - 1, sc, "─" if sc % 2 == 0 else "·", (165, 32, 52))
                put(self.ground - 1, c - 1, "═", (255, 130, 85))
                put(self.ground - 1, c, "◉", (255, 95, 95))
                put(self.ground - 1, c + 1, "]", (235, 45, 70))
                put(self.ground, c, "▀", (225, 42, 68))
                put(self.ground, c + 1, "▜", (195, 35, 60))
                reflect[c] = ((195, 35, 65), None)
            elif kind == "guard":
                add_glow(self.ground - 1, c, (255, 95, 45), 1, 3, 0.20)
                put(self.ground - 1, c - 1, "▄", (255, 145, 55))
                put(self.ground - 1, c, "▀", (255, 210, 140), bg_override=(235, 52, 68))
                put(self.ground - 1, c + 1, "▄", (255, 145, 55))
                put(self.ground, c - 1, "▀", (235, 48, 65))
                put(self.ground, c, "▛", (225, 42, 62))
                put(self.ground, c + 1, "▘", (205, 38, 58))
                reflect[c] = ((230, 65, 55), None)
            elif kind == "mine":
                add_glow(self.ground, c, (255, 45, 70), 1, 3, 0.30 + 0.12 * pulse_f)
                put(self.ground, c - 1, "◢", (235, 38, 68))
                put(self.ground, c, "▲", _lerp_rgb((255, 45, 72), (255, 240, 105), pulse_f))
                put(self.ground, c + 1, "◣", (235, 38, 68))
                for dc in (-1, 0, 1):
                    reflect[c + dc] = ((255, 45, 75), "╩")

        # Bullets (blazing crimson incoming vs electric cyan reflected!)
        for bx, brow, _, reflected in self.bullets:
            c = int(round(bx))
            if reflected:
                add_glow(brow, c, (60, 245, 255), 1, 4, 0.38)
                put(brow, c - 2, "─", (40, 175, 235))
                put(brow, c - 1, "━", (85, 245, 255))
                put(brow, c, "━", (185, 255, 255))
                put(brow, c + 1, "▶", (255, 255, 255))
            else:
                add_glow(brow, c, (255, 55, 70), 1, 4, 0.34)
                put(brow, c - 1, "◀", (255, 245, 145))
                put(brow, c, "━", (255, 75, 75))
                put(brow, c + 1, "─", (215, 35, 58))

        # Sparks
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            frac = 1.0 - ttl / max(0.01, mttl)
            col = _lerp_rgb(rgb0, rgb1, frac)
            pr = self.ground - int(round(py))
            pc = int(round(px))
            put(pr, pc, ch, col)
            if ttl > mttl * 0.5:
                add_glow(pr, pc, rgb0, 1, 2, 0.22 * (1.0 - frac))

        # Samurai Zero with 4-segment flowing hot-magenta scarf & blazing katana cleave!
        r_bot = max(1, min(self.ground, self.ground - int(round(self.y))))
        r_top = max(0, r_bot - 1)
        c = self.px
        if self.crash_timer > 0:
            add_glow(r_bot, c, (255, 45, 75), 2, 5, 0.55)
            for i, ch in enumerate("✦✕✦"):
                put(r_bot, c - 1 + i, ch, (255, 240, 190) if i == 1 else (255, 55, 85))
        else:
            add_glow(r_top, c, (255, 55, 215), 2, 4, 0.22)
            # 4-segment animated fading magenta scarf!
            scarf_cols = [(255, 75, 225), (220, 45, 195), (160, 28, 150), (95, 22, 105)]
            for si, scol in enumerate(scarf_cols):
                wave = 1 if math.sin(self.t * 14.0 - si * 1.1) > 0.25 else 0
                sr = max(1, r_top - wave if si >= 2 and r_top > 1 else r_top)
                put(sr, c - 1 - si, "▀" if si == 0 else ("═" if si == 1 else ("━" if si == 2 else "─")), scol)

            put(r_top, c, "▀", (255, 255, 255), bg_override=(255, 65, 215))
            put(r_top, c + 1, "▄", (75, 240, 255))
            put(r_bot, c - 1, "▀", (75, 240, 255))
            put(r_bot, c, "▛" if pulse_f > 0.5 else "▜", (245, 250, 255))
            put(r_bot, c + 1, "▘" if pulse_f > 0.5 else "▖", (75, 240, 255))
            reflect.setdefault(c, ((255, 75, 220), None))

            if self.slash_timer > 0:
                s_frac = self.slash_timer / 0.22
                add_glow(r_top, c + 4, (80, 245, 255), 2, 6, 0.45 * s_frac)
                add_glow(r_bot, c + 4, (255, 75, 225), 2, 5, 0.30 * s_frac)
                for dc, ch, col in [
                    (2, "═", (85, 245, 255)),
                    (3, "╲", (165, 255, 255)),
                    (4, "│", (255, 255, 255)),
                    (5, "╱", (145, 250, 255)),
                    (6, "▶", (255, 255, 255)),
                ]:
                    put(r_top, c + dc, ch, col)
                for dc, ch, col in [
                    (2, "═", (255, 90, 230)),
                    (3, "╱", (140, 250, 255)),
                    (4, "✦", (255, 245, 130)),
                    (5, "╲", (95, 240, 255)),
                ]:
                    put(r_bot, c + dc, ch, col)
                for dc in (2, 3, 4, 5):
                    reflect[c + dc] = ((95, 245, 255), None)
            else:
                put(r_top, c + 2, "─", (95, 240, 255))
                put(r_top, c + 3, "▶", (215, 255, 255))

        # Popups
        for pop_x, pop_r, txt, ttl, rgb in self.popups:
            ri = max(0, min(h - 1, int(round(pop_r))))
            ci = int(round(pop_x))
            col = _lerp_rgb((38, 28, 65), rgb, min(1.0, ttl * 2.2))
            for i, ch in enumerate(txt):
                put(ri, ci + i, ch, col, shake=False)

        # Top HUD: Chronos energy meter + kills & combo
        ch_fill = int(round(self.chronos * 8))
        ch_bar = ("━" * ch_fill) + ("─" * (8 - ch_fill))
        left_h = f"CHRONOS {ch_bar}" + (" SLOW" if self.slow_active else "")
        for i, ch in enumerate(left_h):
            if i < 8:
                col = (140, 255, 255) if self.slow_active else (160, 175, 215)
            elif i < 8 + ch_fill:
                col = (120, 255, 255) if self.slow_active else (75, 220, 255)
            elif i < 16:
                col = (48, 62, 92)
            else:
                col = (180, 255, 255)
            put(0, 1 + i, ch, col, shake=False)

        right_h = f"AUTO DEMO · {int(self.score):04d}" if self.auto_mode else (
            f"KILLS {self.kills} · x{self.combo} · {int(self.score):05d}"
        )
        hx = max(len(left_h) + 3, w - len(right_h) - 1)
        for i, ch in enumerate(right_h):
            put(0, hx + i, ch, (255, 95, 235) if not self.auto_mode else (105, 205, 245), shake=False)

        # Emit TrueColor rows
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

        # Neo-noir wet neon pavement rail
        shift = int(self.track_phase)
        if not use_color:
            rows.append("".join((reflect[c][1] or "═") if c in reflect else ("━" if (c + shift) % 9 == 0 else "═") for c in range(w)))
            return rows

        track = []
        cur_fg = None
        cur_bg = None
        for c in range(w):
            if c in reflect:
                ref_rgb, ch_ov = reflect[c]
                ch = ch_ov if ch_ov else "▀"
                fg = ref_rgb
                bg = (ref_rgb[0] // 5, ref_rgb[1] // 5, ref_rgb[2] // 5)
            elif self.slow_active:
                ch = "▀"
                fg = (115, 250, 255) if (c + shift) % 6 == 0 else (45, 125, 165)
                bg = (10, 28, 46)
            elif (c + shift) % 9 == 0:
                ch = "▀"
                fg = (255, 70, 220)
                bg = (24, 12, 34)
            else:
                ch = "▀"
                fg = (58, 42, 82)
                bg = (14, 10, 24)
            if fg != cur_fg or bg != cur_bg:
                track.append(f"\x1b[38;2;{fg[0]};{fg[1]};{fg[2]};48;2;{bg[0]};{bg[1]};{bg[2]}m")
                cur_fg, cur_bg = fg, bg
            track.append(ch)
        track.append("\x1b[0m")
        rows.append("".join(track))
        return rows
