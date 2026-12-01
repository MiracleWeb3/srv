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
    TITLE = "SPACE BLASTER"
    CONTROLS = "[←/→] Движение · [Space] Нова-лазер · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # 7 rows
        self.sfx = sfx
        self.ship_x = float(width // 2)
        self.ship_vx = 0.0
        self.fire_cd = 0.0
        self.nova_charge = 1.0
        self.nova_beam_t = 0.0
        self.shield = True
        self.spread_t = 0.0
        self.hitstop_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.crash_timer = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 51
        self.auto_mode = True
        self.ever_played = False
        self.last_input_t = 0.0
        self.crashed_after_done = False
        self.score = 0.0
        self.kills = 0
        self.best = 0
        self.t = 0.0
        self.spawn_t = 0.4

        # shots: [x, y, vx, vy]
        self.shots = []
        # e_shots: [x, y, vy]
        self.e_shots = []
        # powerups: [x, y, kind] kind: "W" (spread) | "S" (shield)
        self.powerups = []
        # enemies: [x, y, vx, kind, hp, max_hp, shoot_cd]
        self.enemies = [
            [width * 0.28, 1.2, 8.0, "scout", 1, 1, 1.4],
            [width * 0.50, 1.0, -7.0, "bomber", 2, 2, 1.1],
            [width * 0.72, 1.4, -8.0, "scout", 1, 1, 1.6],
        ]
        # particles: [x, y, vx, vy, ch, ttl, max_ttl, rgb0, rgb1]
        self.particles = []
        self.popups = []
        # Multi-layer TrueColor starfield: (x, y, speed, ch, rgb, phase)
        self.stars = [
            (
                random.uniform(0, width),
                random.uniform(0, height),
                random.choice([1.2, 2.4, 3.8]),
                random.choice(["·", "·", "∙", "✦"]),
                random.choice([(95, 130, 195), (175, 145, 210), (205, 185, 130), (110, 185, 210)]),
                random.uniform(0.0, 6.28),
            )
            for _ in range(max(14, width // 5))
        ]

    def _sparks(self, x, y, count, rgb0, rgb1=(145, 25, 35)):
        for _ in range(count):
            ttl = random.uniform(0.18, 0.50)
            self.particles.append([
                x + random.uniform(-1.0, 1.0),
                y + random.uniform(-0.4, 0.4),
                random.uniform(-14.0, 14.0),
                random.uniform(-6.0, 6.0),
                random.choice(["✦", "✧", "*", "·", "°"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _popup(self, x, y, txt, rgb):
        self.popups.append([float(x), float(y), txt, 0.75, rgb])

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
            self.crash_timer = 0.0

    def on_key(self, action):
        self._take_control()
        if self.crash_timer > 0:
            return
        if action == "left":
            self.ship_vx = -44.0
        elif action == "right":
            self.ship_vx = 44.0
        elif action in ("action", "jump"):
            if self.nova_charge >= 0.99:
                self.nova_charge = 0.0
                self.nova_beam_t = 0.36
                self.hitstop_t = 0.048
                self._shake(0.32, 1.3)
                self.border_flash = 0.24
                self.border_flash_col = 226
                self.sfx.play("boost")
                self._popup(self.ship_x + 3, self.h - 2, "NOVA BEAM!", (255, 245, 130))
            else:
                self._fire_player(from_user=True)

    def _fire_player(self, from_user=False):
        self.shots.append([self.ship_x, float(self.h - 2), 0.0, -19.0])
        if self.spread_t > 0:
            self.shots.append([self.ship_x - 1.2, float(self.h - 2), -8.5, -18.0])
            self.shots.append([self.ship_x + 1.2, float(self.h - 2), 8.5, -18.0])
        if from_user:
            self.sfx.play("laser")

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.nova_beam_t = max(0.0, self.nova_beam_t - dt)
        self.spread_t = max(0.0, self.spread_t - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0:
            self.shake_mag = 0.0

        if self.hitstop_t > 0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        self.nova_charge = min(1.0, self.nova_charge + dt * 0.25)

        self.stars = [
            (sx, (sy + dt * spd) % self.h, spd, ch, rgb, ph)
            for sx, sy, spd, ch, rgb, ph in self.stars
        ]
        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] < self.w and 0 <= p[1] < self.h
        ]
        self.popups = [
            [p[0], p[1] - dt * 1.4, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]

        if self.crash_timer > 0:
            return

        # Autopilot chases enemies, grabs powerups & dodges plasma
        if self.auto_mode:
            danger = [es for es in self.e_shots if es[1] > self.h - 3.5 and abs(es[0] - self.ship_x) < 4.5]
            if danger:
                self.ship_vx = 32.0 if danger[0][0] < self.ship_x else -32.0
            elif self.powerups:
                pu = self.powerups[0]
                self.ship_vx = max(-28.0, min(28.0, (pu[0] - self.ship_x) * 4.5))
            elif self.enemies:
                target = min(self.enemies, key=lambda e: abs(e[0] - self.ship_x))
                self.ship_vx = max(-28.0, min(28.0, (target[0] - self.ship_x) * 4.2))

        self.ship_x = max(3.0, min(float(self.w - 4), self.ship_x + self.ship_vx * dt))
        self.ship_vx *= 0.80

        # Auto-fire plasma cannon
        self.fire_cd -= dt
        if self.fire_cd <= 0:
            self._fire_player(from_user=False)
            self.fire_cd = 0.21

        # Nova beam vaporizes everything in its column!
        if self.nova_beam_t > 0:
            for e in self.enemies:
                if abs(e[0] - self.ship_x) <= 3.8:
                    e[4] = 0
                    self.kills += 1
                    self.score += 120 if e[3] == "boss" else 75
                    self._sparks(e[0], e[1], 14, (255, 255, 210), (255, 110, 35))
            self.e_shots = [es for es in self.e_shots if abs(es[0] - self.ship_x) > 3.8]

        # Advance shots & powerups
        self.shots = [
            [s[0] + s[2] * dt, s[1] + s[3] * dt, s[2], s[3]]
            for s in self.shots if 0 <= s[0] < self.w and s[1] >= 0
        ]
        self.e_shots = [
            [s[0], s[1] + s[2] * dt, s[2]]
            for s in self.e_shots if s[1] < self.h
        ]

        kept_pu = []
        for pu in self.powerups:
            pu[1] += dt * 3.6
            if pu[1] >= self.h:
                continue
            if abs(pu[0] - self.ship_x) <= 3.0 and pu[1] >= self.h - 2.0:
                if pu[2] == "W":
                    self.spread_t = 6.5
                    self._popup(self.ship_x, self.h - 2, "TRIPLE!", (255, 230, 85))
                else:
                    self.shield = True
                    self._popup(self.ship_x, self.h - 2, "SHIELD+", (95, 245, 255))
                self._sparks(self.ship_x, self.h - 1, 8, (255, 245, 150), (75, 225, 255))
                if not self.auto_mode:
                    self.sfx.play("boost")
                continue
            kept_pu.append(pu)
        self.powerups = kept_pu

        # Move enemies & shoot
        for e in self.enemies:
            e[0] += e[2] * dt
            if e[0] < 4 or e[0] > self.w - 5:
                e[2] = -e[2]
                e[1] = min(float(self.h - 2.5), e[1] + 0.50)
            e[6] -= dt
            if e[6] <= 0:
                if e[3] == "boss":
                    self.e_shots.append([e[0] - 2.0, e[1] + 0.6, 8.8])
                    self.e_shots.append([e[0] + 2.0, e[1] + 0.6, 8.8])
                    e[6] = 1.05
                else:
                    self.e_shots.append([e[0], e[1] + 0.6, 8.5])
                    e[6] = random.uniform(1.1, 2.2)

        # Bullet -> Enemy collisions
        rem_shots = []
        for s in self.shots:
            hit_e = False
            for e in self.enemies:
                rad = 3.4 if e[3] == "boss" else 1.9
                if e[4] > 0 and abs(s[0] - e[0]) <= rad and abs(s[1] - e[1]) <= 0.95:
                    e[4] -= 1
                    hit_e = True
                    self._sparks(s[0], s[1], 5, (190, 255, 255), (45, 170, 255))
                    if e[4] <= 0:
                        self.kills += 1
                        is_boss = e[3] == "boss"
                        pts = 250 if is_boss else (65 if e[3] == "bomber" else 35)
                        self.score += pts
                        if is_boss:
                            self.hitstop_t = 0.055
                            self._shake(0.28, 1.4)
                            self.border_flash = 0.24
                            self.border_flash_col = 226
                            self._sparks(e[0], e[1], 22, (255, 255, 220), (255, 55, 45))
                        else:
                            self._shake(0.08, 0.6)
                            self._sparks(e[0], e[1], 9, (255, 235, 140), (245, 65, 35))
                        if not self.auto_mode:
                            self.best = max(self.best, int(self.score))
                            self.sfx.play("win" if is_boss else "coin")
                            self._popup(e[0], max(1, e[1]), f"BOSS +{pts}!" if is_boss else f"+{pts}", (255, 240, 110))
                        # Drop collectible powerups!
                        if is_boss or (self.kills % 5 == 0):
                            self.powerups.append([e[0], e[1], "S" if not self.shield else "W"])
                    break
            if not hit_e:
                rem_shots.append(s)
        self.shots = rem_shots
        self.enemies = [e for e in self.enemies if e[4] > 0]

        # Spawn waves
        self.spawn_t -= dt
        if self.spawn_t <= 0 and len(self.enemies) < 7:
            if self.kills > 0 and self.kills % 10 == 0 and not any(e[3] == "boss" for e in self.enemies):
                self.enemies.append([self.w * 0.5, 1.2, 10.5, "boss", 7, 7, 0.9])
            else:
                kind = random.choice(["scout", "scout", "bomber"])
                hp = 2 if kind == "bomber" else 1
                self.enemies.append([random.uniform(6, self.w - 7), 1.0, random.choice([-11.0, 11.0]), kind, hp, hp, random.uniform(0.9, 1.8)])
            self.spawn_t = random.uniform(0.65, 1.25)

        if not self.auto_mode and int(self.score) > self.best:
            self.best = int(self.score)

        # Enemy shot -> Player collision
        hit = False
        for es in self.e_shots:
            if abs(es[0] - self.ship_x) <= 2.2 and es[1] >= self.h - 1.6:
                hit = True
                break
        if hit:
            if self.auto_mode:
                self.e_shots = []
            elif self.shield:
                self.shield = False
                self.e_shots = []
                self.hitstop_t = 0.040
                self._shake(0.16, 1.0)
                self.border_flash = 0.20
                self.border_flash_col = 51
                self.sfx.play("deflect")
                self._sparks(self.ship_x, self.h - 1, 12, (190, 255, 255), (35, 165, 255))
                self._popup(self.ship_x, self.h - 2, "SHIELD!", (115, 245, 255))
            else:
                self.best = max(self.best, int(self.score))
                self.score = 0.0
                self.kills = 0
                self.shield = True
                self.crash_timer = 0.42
                self.hitstop_t = 0.055
                self._shake(0.28, 1.5)
                self.border_flash = 0.28
                self.border_flash_col = 196
                self.sfx.play("crash")
                if download_done:
                    self.crashed_after_done = True
                self.e_shots = []
                self._sparks(self.ship_x, self.h - 1, 18, (255, 245, 195), (245, 35, 65))

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [[[6, 8, 16 + r] for _ in range(w)] for r in range(h)]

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

        # Multi-layer twinkling TrueColor starfield
        for sx, sy, _, ch, rgb, ph in self.stars:
            tw = 0.52 + 0.48 * math.sin(self.t * 4.2 + ph)
            put(int(sy), int(sx), ch, (_clamp(rgb[0] * tw), _clamp(rgb[1] * tw), _clamp(rgb[2] * tw)), shake=False)

        pulse_f = 0.5 + 0.5 * math.sin(self.t * 10.0)

        # Blazing TrueColor NOVA BEAM with huge warm radial bloom!
        if self.nova_beam_t > 0:
            cx = int(round(self.ship_x))
            bf = self.nova_beam_t / 0.36
            for r in range(1, h - 1):
                add_glow(r, cx, (255, 225, 95), 1, 7, 0.55 * bf)
                put(r, cx - 2, "│", (255, 135, 45))
                put(r, cx - 1, "┃", (255, 215, 75))
                put(r, cx, "█", (255, 255, 235))
                put(r, cx + 1, "┃", (255, 215, 75))
                put(r, cx + 2, "│", (255, 135, 45))

        # Collectible powerups [W] / [S]
        for px, py, kind in self.powerups:
            r, c = int(round(py)), int(round(px))
            rgb = (255, 220, 70) if kind == "W" else (75, 240, 255)
            add_glow(r, c, rgb, 1, 3, 0.35 + 0.12 * pulse_f)
            put(r, c - 1, "[", rgb)
            put(r, c, kind, (255, 255, 255))
            put(r, c + 1, "]", rgb)

        # Player plasma bolts
        for sx, sy, _, _ in self.shots:
            sr, sc = int(round(sy)), int(round(sx))
            bolt_c = (255, 235, 110) if self.spread_t > 0 else (95, 245, 255)
            add_glow(sr, sc, bolt_c, 1, 2, 0.16)
            put(sr, sc, "┃" if self.spread_t > 0 else "│", bolt_c)

        # Enemy crimson plasma drops
        for ex, ey, _ in self.e_shots:
            er, ec = int(round(ey)), int(round(ex))
            add_glow(er, ec, (255, 50, 75), 1, 2, 0.24)
            put(er, ec, "▾", (255, 95, 95))

        # Enemies & Boss Cruiser
        boss_ref = None
        for ex, ey, _, kind, hp, max_hp, _ in self.enemies:
            r, c = int(round(ey)), int(round(ex))
            if kind == "boss":
                boss_ref = (hp, max_hp)
                add_glow(r, c, (255, 65, 55), 2, 6, 0.34 + 0.10 * pulse_f)
                core_c = _lerp_rgb((255, 210, 65), (255, 255, 225), pulse_f)
                for i, ch in enumerate("◢═╬◉╬═◣"):
                    col = (245, 45, 72) if i in (0, 6) else (core_c if ch == "◉" else (255, 145, 55))
                    put(r, c - 3 + i, ch, col)
            elif kind == "bomber":
                add_glow(r, c, (255, 125, 45), 1, 3, 0.22)
                bc = (255, 165, 55) if hp > 1 else (255, 65, 75)
                for i, ch in enumerate("╔╬╗"):
                    put(r, c - 1 + i, ch, (255, 240, 140) if i == 1 else bc)
            else:
                add_glow(r, c, (245, 55, 215), 1, 3, 0.20)
                for i, ch in enumerate("▼◈▼"):
                    put(r, c - 1 + i, ch, (255, 95, 235) if i != 1 else (255, 220, 255))

        # RGB-fading shockwave particles
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            frac = 1.0 - ttl / max(0.01, mttl)
            col = _lerp_rgb(rgb0, rgb1, frac)
            pr, pc = int(round(py)), int(round(px))
            put(pr, pc, ch, col)
            if ttl > mttl * 0.45:
                add_glow(pr, pc, rgb0, 1, 2, 0.24 * (1.0 - frac))

        # Sleek Starfighter with pulsing Shield Aura & Afterburner glow
        cx = int(round(self.ship_x))
        if self.crash_timer > 0:
            add_glow(h - 1, cx, (255, 55, 75), 2, 5, 0.55)
            for i, ch in enumerate("✦✕✦"):
                put(h - 1, cx - 1 + i, ch, (255, 240, 190) if i == 1 else (255, 55, 85))
        else:
            ship_glow = (85, 245, 255) if self.shield else (55, 195, 255)
            add_glow(h - 1, cx, ship_glow, 2, 4, 0.30 if self.shield else 0.22)
            if self.shield and h - 2 >= 1:
                sh_c = _lerp_rgb((65, 210, 255), (175, 255, 255), pulse_f)
                put(h - 2, cx - 2, "╭", sh_c)
                put(h - 2, cx + 2, "╮", sh_c)
            wing_c = (115, 245, 255) if self.shield else (65, 215, 255)
            put(h - 1, cx - 2, "◢", wing_c)
            put(h - 1, cx - 1, "▲", (255, 225, 95) if self.spread_t > 0 else wing_c)
            put(h - 1, cx, "▀", (255, 255, 255), bg_override=(65, 210, 255))
            put(h - 1, cx + 1, "▲", (255, 225, 95) if self.spread_t > 0 else wing_c)
            put(h - 1, cx + 2, "◣", wing_c)

        # Popups
        for px, py, txt, ttl, rgb in self.popups:
            ri = max(1, min(h - 1, int(round(py))))
            ci = int(round(px))
            col = _lerp_rgb((35, 42, 70), rgb, min(1.0, ttl * 2.2))
            for i, ch in enumerate(txt):
                put(ri, ci + i, ch, col, shake=False)

        # Top HUD (NOVA charge + live Boss HP bar when boss is active + score)
        nf = int(round(self.nova_charge * 6))
        nova_ready = self.nova_charge >= 0.99
        nova_tag = "NOVA READY!" if nova_ready else f"NOVA {'━' * nf}{'─' * (6 - nf)}"
        for i, ch in enumerate(nova_tag):
            if nova_ready:
                col = _lerp_rgb((255, 220, 65), (255, 255, 210), pulse_f)
            elif i < 5:
                col = (135, 175, 215)
            elif i < 5 + nf:
                col = (255, 215, 75)
            else:
                col = (52, 68, 98)
            put(0, 1 + i, ch, col, shake=False)

        right_h = f"AUTO · {int(self.score):04d}" if self.auto_mode else f"KILLS {self.kills} · {int(self.score):05d}"
        rx = max(len(nova_tag) + 3, w - len(right_h) - 1)
        if boss_ref is not None:
            bhp, bmax = boss_ref
            bf = int(round((bhp / max(1, bmax)) * 6))
            btxt = f"BOSS {'█' * bf}{'░' * (6 - bf)}"
            bx = len(nova_tag) + 3
            if bx + len(btxt) + 2 < rx:
                for i, ch in enumerate(btxt):
                    put(0, bx + i, ch, (255, 75, 85) if i < 5 + bf else (85, 38, 48), shake=False)
        for i, ch in enumerate(right_h):
            put(0, rx + i, ch, (255, 220, 85) if not self.auto_mode else (105, 205, 245), shake=False)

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

        # Bottom flight deck rail with live flickering thruster reflection under ship!
        cx = int(round(self.ship_x))
        if not use_color:
            deck = "".join(("▼" if c == cx and self.crash_timer <= 0 else "─") for c in range(w))
            rows.append(deck)
            return rows

        deck = []
        cur_fg = None
        cur_bg = None
        thr_c = _lerp_rgb((255, 130, 35), (255, 245, 150), pulse_f)
        for c in range(w):
            dist = abs(c - cx)
            if self.crash_timer <= 0 and dist == 0:
                ch, fg, bg = "▼", thr_c, (42, 20, 10)
            elif self.crash_timer <= 0 and dist <= 2:
                ch = "▀"
                fg = (255, 155, 55) if dist == 1 else (75, 195, 245)
                bg = (22, 16, 26)
            else:
                ch, fg, bg = "─", (45, 58, 92), (9, 11, 20)
            if fg != cur_fg or bg != cur_bg:
                deck.append(f"\x1b[38;2;{fg[0]};{fg[1]};{fg[2]};48;2;{bg[0]};{bg[1]};{bg[2]}m")
                cur_fg, cur_bg = fg, bg
            deck.append(ch)
        deck.append("\x1b[0m")
        rows.append("".join(deck))
        return rows
