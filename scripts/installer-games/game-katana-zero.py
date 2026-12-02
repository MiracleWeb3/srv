import math
import random
import time


def _clamp(v):
    return 0 if v < 0 else (255 if v > 255 else int(v))


def _lerp_rgb(c1, c2, t):
    t = 0.0 if t < 0.0 else (1.0 if t > 1.0 else t)
    return (
        _clamp(c1[0] + (c2[0] - c1[0]) * t),
        _clamp(c1[1] + (c2[1] - c1[1]) * t),
        _clamp(c1[2] + (c2[2] - c1[2]) * t),
    )


def _bresenham(x0, y0, x1, y1, limit=96):
    pts = []
    dx = abs(x1 - x0)
    dy = -abs(y1 - y0)
    sx = 1 if x0 < x1 else -1
    sy = 1 if y0 < y1 else -1
    err = dx + dy
    x, y = x0, y0
    for _ in range(limit):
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


class Game:
    TITLE = "KATANA ZERO"
    CONTROLS = "[Space] Слэш/Аир-дэш · [↑] Прыжок · [↓/x] Chronos · [m] Звук"

    RANKS = [
        ("D", (145, 160, 200)),
        ("C", (85, 230, 255)),
        ("B", (105, 255, 165)),
        ("A", (255, 225, 85)),
        ("S", (255, 85, 235)),
        ("S+", (255, 250, 200)),
    ]

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # dynamic 7..20 rows
        self.sfx = sfx
        self.ground = height - 1
        self.px = min(16, max(11, width // 7))
        self.y = 0.0
        self.vy = 0.0
        self.on_surface = True
        self.jumps_used = 0
        self.air_dash_used = 0
        self.slash_timer = 0.0
        self.slash_cd = 0.0
        self.slash_dir = "fwd"  # "fwd" | "air"
        self.chronos = 1.0
        self.slow_active = False
        self.slow_hold = 0.0
        self.hitstop_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.crash_timer = 0.0
        self.rewind_t = 0.0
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
        self.next_spawn = 19.0
        self.next_balcony = 14.0

        # Upper New Mecca balcony catwalks (h >= 10): [x, width, elev]
        self.balconies = []
        # enemies: [x, kind, telegraph_t, fired, alive, elev, aim_x, aim_y]
        # kind: "gunner" | "guard" | "mine" | "sniper"
        self.enemies = [
            [float(max(36, min(width - 18, 46))), "gunner", 0.55, False, True, 0.0, float(self.px), 1.0],
            [float(max(54, min(width - 4, 66))), "guard", 0.0, False, True, 0.0, float(self.px), 1.0],
        ]
        if self.h >= 10:
            belev = 5.0 if self.h >= 13 else 4.0
            bx0 = float(max(34, min(width - 16, 48)))
            self.balconies.append([bx0, 14, belev])
            self.enemies.append([bx0 + 9.0, "sniper", 0.80, False, True, belev, float(self.px), 1.0])

        # bullets: [x, y_elev, vx, vy, reflected]  (y_elev = height above ground!)
        self.bullets = []
        # slash_scars: [x, row, ttl, max_ttl, rgb, diag]
        self.scars = []
        # particles: [x, y, vx, vy, ch, ttl, max_ttl, rgb0, rgb1]
        self.particles = []
        self.popups = []
        # Subtle neo-noir rain streaks in upper background (h >= 10)
        self.rain = [
            [random.uniform(0, width), random.uniform(1, max(2, height - 2)), random.uniform(10.0, 17.0)]
            for _ in range(max(8, width // 8) if height >= 10 else 0)
        ]

    def _rank_info(self):
        idx = min(len(self.RANKS) - 1, max(0, self.combo - 1))
        return self.RANKS[idx]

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
            self.rewind_t = 0.0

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
                self.slow_hold = 1.05
                self.sfx.play("slowmo")

    def _jump(self, from_user=False):
        max_jumps = 2 if self.h >= 10 else 1
        tall_vy = 18.8 if self.h >= 12 else 16.8
        if self.on_surface or self.y <= 0.10:
            self.vy = tall_vy
            self.on_surface = False
            self.jumps_used = 1
            self._sparks(self.px - 1, self.y + 0.1, 5, (255, 75, 225), (120, 20, 140))
            if from_user:
                self.sfx.play("jump")
        elif self.jumps_used < max_jumps:
            self.vy = tall_vy * 0.88
            self.jumps_used = 2
            self._sparks(self.px - 1, self.y, 7, (120, 245, 255), (255, 65, 215))
            if from_user:
                self.sfx.play("boost")

    def _slash(self, from_user=False):
        if self.slash_cd > 0:
            return
        is_air = (not self.on_surface) and self.y > 0.25
        self.slash_timer = 0.24
        self.slash_cd = 0.25
        self.slash_dir = "air" if is_air else "fwd"

        # Directional Air-Dash Lunge-Cleave upward/forward!
        if is_air and self.air_dash_used == 0:
            self.air_dash_used = 1
            self.vy = max(self.vy, 12.6 if self.h >= 12 else 9.5)
            self._sparks(self.px + 2.5, self.y + 1.4, 9, (185, 255, 255), (255, 75, 225))
        else:
            self._sparks(self.px + 3.5, self.y + 0.8, 6, (210, 255, 255), (35, 195, 255))

        if from_user:
            self.sfx.play("slash")

        reach_x = 10.6 if is_air else 9.8
        y_lo = self.y - (1.2 if is_air else 0.8)
        y_hi = self.y + (4.2 if is_air else 2.6)

        deflected_any = False
        for b in self.bullets:
            if not b[4] and (self.px - 1.8 <= b[0] <= self.px + reach_x) and (y_lo <= b[1] <= y_hi):
                b[4] = True
                # Reflect straight back along incoming vector (including diagonal back up to balcony snipers!)
                b[2] = abs(b[2]) * 1.48
                b[3] = -b[3] * 1.48
                deflected_any = True
                self.air_dash_used = 0
                self.score += 75 * self.combo
                self.combo = min(7, self.combo + 1)
                self.combo_timer = 4.2
                self.hitstop_t = 0.055
                self._shake(0.16, 1.2)
                self.border_flash = 0.20
                self.border_flash_col = 51
                brow = max(1, min(self.ground, self.ground - int(round(b[1]))))
                self.scars.append([b[0], brow, 0.36, 0.36, (130, 255, 255), is_air])
                self._sparks(b[0], b[1], 14, (240, 255, 255), (35, 210, 255))
                if not self.auto_mode:
                    self.best = max(self.best, int(self.score))
                    self.sfx.play("deflect")
                    self._popup(b[0], max(1, brow - 1), "AIR DEFLECT!" if is_air else "DEFLECT!", (120, 255, 255))

        sliced_count = 0
        for e in self.enemies:
            if not e[4] or e[1] == "mine":
                continue
            eelev = e[5]
            if (self.px - 1.5 <= e[0] <= self.px + reach_x) and (y_lo <= eelev + 0.8 <= y_hi + 0.6):
                e[4] = False
                sliced_count += 1
                self.kills += 1
                self.air_dash_used = 0
                is_sniper = e[1] == "sniper"
                pts = (95 if is_sniper else 55) * self.combo
                self.score += pts
                prev_rank = self._rank_info()[0]
                self.combo = min(7, self.combo + 1)
                self.combo_timer = 4.2
                new_rank, rcol = self._rank_info()
                self.hitstop_t = max(self.hitstop_t, 0.052)
                self._shake(0.16, 1.15)
                self.border_flash = 0.18
                self.border_flash_col = 226 if new_rank == "S+" else 201
                erow = max(1, min(self.ground, self.ground - int(round(eelev)) - 1))
                self.scars.append([e[0], erow, 0.44, 0.44, (255, 70, 225), is_air])
                self._sparks(e[0], eelev + 0.8, 12, (255, 120, 240), (195, 20, 95))
                self._sparks(e[0], eelev + 0.8, 8, (190, 255, 255), (35, 185, 245))
                if not self.auto_mode:
                    self.best = max(self.best, int(self.score))
                    if not deflected_any and sliced_count == 1:
                        self.sfx.play("coin")
                    if new_rank != prev_rank and new_rank in ("A", "S", "S+"):
                        tag = f"RANK {new_rank}! +{pts}"
                        pcol = rcol
                    elif is_sniper and is_air:
                        tag = f"AIR CLEAVE +{pts}"
                        pcol = (135, 255, 255)
                    elif sliced_count >= 2:
                        tag = f"MULTI SLASH +{pts}"
                        pcol = (255, 235, 110)
                    else:
                        tag = f"SLASH +{pts}"
                        pcol = (255, 105, 240)
                    self._popup(e[0], max(1, erow - 1), tag, pcol)

    def _spawn_balcony(self):
        can_t2 = self.h >= 16
        belev = float(min(self.h - 5, 8) if (can_t2 and random.random() < 0.35) else (5 if self.h >= 13 else 4))
        bw = random.randint(12, 18)
        bx = float(self.w + 3)
        self.balconies.append([bx, bw, belev])
        # Spawn a New Mecca Balcony Sniper perched on the catwalk!
        if random.random() < 0.85:
            sx = bx + random.uniform(4.0, max(5.0, bw - 3.5))
            self.enemies.append([sx, "sniper", 0.78, False, True, belev, float(self.px), 1.0])
        self.next_balcony = float(bw) + random.uniform(16.0, 26.0)

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.slash_timer = max(0.0, self.slash_timer - dt)
        self.slash_cd = max(0.0, self.slash_cd - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.rewind_t = max(0.0, self.rewind_t - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0:
            self.shake_mag = 0.0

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
            self.chronos = max(0.0, self.chronos - dt * 0.48)
            w_dt = dt * 0.25
        else:
            self.slow_active = False
            self.slow_hold = 0.0
            self.chronos = min(1.0, self.chronos + dt * 0.24)
            w_dt = dt

        for drop in self.rain:
            drop[0] = (drop[0] - drop[2] * 0.35 * w_dt) % self.w
            drop[1] += drop[2] * w_dt
            if drop[1] >= self.h:
                drop[1] = 1.0
                drop[0] = random.uniform(0, self.w)

        self.particles = [
            [p[0] + p[2] * w_dt, p[1] + p[3] * w_dt, p[2], p[3] - 12.0 * w_dt, p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] + p[2] * w_dt < self.w
        ]
        self.scars = [
            [s[0] - self.speed * w_dt * 0.45, s[1], s[2] - dt, s[3], s[4], s[5]]
            for s in self.scars if s[2] - dt > 0 and s[0] > -4
        ]
        self.popups = [
            [p[0], p[1] - dt * 1.8, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]

        if self.crash_timer > 0:
            return

        # Cinematic autopilot demo (deflects ground + angled sniper shots, leaps & air-cleaves snipers!)
        if self.auto_mode:
            for b in self.bullets:
                if not b[4] and 1.0 <= b[0] - self.px <= 8.5 and abs(b[1] - (self.y + 1.0)) <= 2.4:
                    if self.chronos > 0.55 and not self.slow_active and len(self.bullets) >= 2:
                        self.slow_hold = 0.55
                    self._slash(False)
                    break
            for e in self.enemies:
                if not e[4]:
                    continue
                dx = e[0] - self.px
                if e[1] == "mine" and 2.0 <= dx <= 6.5 and self.y <= 0.10:
                    self._jump(False)
                    break
                if e[1] == "sniper" and 3.0 <= dx <= 11.0 and e[5] > self.y + 1.5:
                    if self.on_surface:
                        self._jump(False)
                    elif self.y > 1.0 and dx <= 9.0:
                        self._slash(False)
                    break
                if e[1] in ("gunner", "guard") and 1.2 <= dx <= 7.8 and abs(e[5] - self.y) <= 1.8:
                    self._slash(False)
                    break

        # Physics + balcony catwalk landing
        prev_y = self.y
        self.vy -= 42.0 * dt
        self.y += self.vy * dt
        self.on_surface = False

        if self.vy <= 0:
            for bx, bw, belev in self.balconies:
                if bx - 1.2 <= self.px <= bx + bw + 0.8:
                    if prev_y >= belev - 0.45 and self.y <= belev + 0.10:
                        self.y = float(belev)
                        self.vy = 0.0
                        self.on_surface = True
                        self.jumps_used = 0
                        self.air_dash_used = 0
                        break

        if self.y <= 0.0:
            self.y = 0.0
            self.vy = 0.0
            self.on_surface = True
            self.jumps_used = 0
            self.air_dash_used = 0
        elif self.y > self.ground - 1.5:
            self.y = self.ground - 1.5
            self.vy = min(self.vy, 0.0)

        move = self.speed * w_dt
        self.track_phase += move
        self.score += w_dt * 16.0 * (1.0 + 0.15 * (self.combo - 1))
        self.speed = min(32.0, 21.0 + self.kills * 0.42)
        if not self.auto_mode and int(self.score) > self.best:
            self.best = int(self.score)

        self.balconies = [[b[0] - move, b[1], b[2]] for b in self.balconies if b[0] + b[1] - move > -4]

        for e in self.enemies:
            if not e[4]:
                continue
            spd_mult = 1.35 if e[1] == "guard" else 1.0
            e[0] -= move * spd_mult
            if e[1] == "gunner" and not e[3] and e[0] < self.w - 6:
                e[2] -= w_dt
                if e[2] <= 0:
                    e[3] = True
                    self.bullets.append([e[0] - 2.0, e[5] + 1.0, -35.0, 0.0, False])
            elif e[1] == "sniper" and not e[3] and self.px + 6 < e[0] < self.w - 4:
                # Track Zero's target coordinates while telegraphing, lock right before firing!
                if e[2] > 0.22:
                    e[6] = float(self.px)
                    e[7] = float(self.y + 0.9)
                e[2] -= w_dt
                if e[2] <= 0:
                    e[3] = True
                    dx = e[6] - (e[0] - 1.5)
                    dy = e[7] - (e[5] + 1.0)
                    dist = max(1.0, math.hypot(dx, dy * 1.8))
                    spd = 36.0
                    bvx = (dx / dist) * spd
                    bvy = (dy / dist) * (spd * 0.72)
                    self.bullets.append([e[0] - 1.5, e[5] + 1.0, bvx, bvy, False])

        self.enemies = [e for e in self.enemies if e[4] and e[0] > -4]

        kept_b = []
        for b in self.bullets:
            b[0] += b[2] * w_dt
            b[1] += b[3] * w_dt
            if not (0 <= b[0] < self.w and -0.5 <= b[1] <= self.ground + 1.0):
                continue
            if b[4]:
                hit_enemy = False
                for e in self.enemies:
                    if e[4] and e[1] != "mine" and abs(e[0] - b[0]) <= 2.8 and abs((e[5] + 0.9) - b[1]) <= 1.8:
                        e[4] = False
                        hit_enemy = True
                        self.kills += 1
                        is_sniper = e[1] == "sniper"
                        pts = (160 if is_sniper else 110) * self.combo
                        self.score += pts
                        self.combo = min(7, self.combo + 1)
                        self.combo_timer = 4.2
                        self.hitstop_t = 0.048
                        self._shake(0.15, 1.1)
                        erow = max(1, min(self.ground, self.ground - int(round(e[5])) - 1))
                        self.scars.append([e[0], erow, 0.42, 0.42, (120, 255, 255), is_sniper])
                        self._sparks(e[0], e[5] + 0.8, 16, (220, 255, 255), (45, 210, 255))
                        if not self.auto_mode:
                            self.best = max(self.best, int(self.score))
                            self.sfx.play("coin")
                            lbl = f"SNIPER COUNTER +{pts}" if is_sniper else f"COUNTER +{pts}"
                            self._popup(e[0], max(1, erow - 1), lbl, (125, 255, 175))
                        break
                if hit_enemy:
                    continue
            kept_b.append(b)
        self.bullets = kept_b

        self.next_spawn -= move
        if self.next_spawn <= 0:
            kind = random.choices(["gunner", "guard", "mine"], weights=[45, 35, 20])[0]
            self.enemies.append([float(self.w + 2), kind, 0.52, False, True, 0.0, float(self.px), 1.0])
            self.next_spawn = random.uniform(21.0, 31.0)

        if self.h >= 10:
            self.next_balcony -= move
            if self.next_balcony <= 0:
                self._spawn_balcony()

        # Player hazard collisions
        hit = False
        if self.slash_timer <= 0:
            for b in self.bullets:
                if not b[4] and abs(b[0] - self.px) <= 1.5 and abs(b[1] - (self.y + 0.9)) <= 1.25:
                    hit = True
                    break
        if not hit:
            for e in self.enemies:
                if not e[4]:
                    continue
                if e[1] == "mine":
                    if abs(e[0] - self.px) <= 1.5 and abs(self.y - e[5]) < 0.75:
                        hit = True
                        break
                elif self.slash_timer <= 0 and abs(e[0] - self.px) <= 1.5 and abs(self.y - e[5]) < 1.35:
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
                self.combo_timer = 0.0
                self.crash_timer = 0.38
                self.rewind_t = 0.38
                self.hitstop_t = 0.045
                self._shake(0.28, 1.5)
                self.border_flash = 0.34
                self.border_flash_col = 196
                self.sfx.play("crash")
                if download_done:
                    self.crashed_after_done = True
                self.bullets = []
                self.enemies = [e for e in self.enemies if e[0] > self.px + 16]
                self._sparks(self.px, self.y + 0.8, 18, (255, 235, 190), (245, 30, 70))

    def render(self, use_color):
        w, h = self.w, self.h
        scan_bar_r = int((self.t * 14.0) % max(1, h - 1)) + 1
        # Neo-noir New Mecca canvas -> transitions into crisp ice-blue Chronos CRT scanlines!
        if self.slow_active:
            shimmer = int(4 * math.sin(self.t * 14.0))
            bgs = []
            for r in range(h):
                if r == 0:
                    row_bg = [[8, 22, 42] for _ in range(w)]
                else:
                    # Alternating Chronos CRT scanlines + rolling ice beam!
                    scan_dim = -6 if (r % 2 == 1) else 5
                    bar_add = 12 if r == scan_bar_r else 0
                    row_bg = [
                        [
                            _clamp(7 + bar_add // 2),
                            _clamp(24 + r * 1.1 + shimmer + scan_dim + bar_add),
                            _clamp(44 + r * 1.5 + shimmer + scan_dim + bar_add),
                        ]
                        for _ in range(w)
                    ]
                bgs.append(row_bg)
        else:
            bgs = [
                [
                    [12, 9, 23] if r == 0 else [_clamp(11 + r * 0.55), _clamp(8 + r * 0.5), _clamp(22 + r * 1.15)]
                    for _ in range(w)
                ]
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
                    bgs[r][c] = [_clamp(bg_override[0]), _clamp(bg_override[1]), _clamp(bg_override[2])]

        # Subtle neo-noir rain streaks in tall viewports
        if self.rain:
            r_col = (55, 135, 175) if self.slow_active else (44, 34, 72)
            for rx, ry, _ in self.rain:
                rr, cc = int(ry), int(rx)
                if 1 <= rr < h and 0 <= cc < w:
                    put(rr, cc, "╱" if self.slow_active else "·", r_col, shake=False)

        # Multi-floor New Mecca Balcony Catwalks (deck sits 1 row below feet at belev!)
        for bx, bw, belev in self.balconies:
            x0, x1 = int(round(bx)), int(round(bx + bw))
            br = self.ground - int(round(belev)) + 1
            if not (2 <= br <= self.ground):
                continue
            cat_col = (120, 235, 255) if self.slow_active else (215, 75, 210)
            cat_bg = (14, 40, 62) if self.slow_active else (34, 14, 48)
            strut_col = (34, 72, 102) if self.slow_active else (52, 28, 72)
            # Dim background support pillars at edges
            for sc in (x0 + 1, x1 - 2):
                if 0 <= sc < w:
                    for sr in range(br + 1, self.ground + 1):
                        if chars[sr][sc] == " ":
                            put(sr, sc, "│", strut_col)
            for cc in range(max(0, x0), min(w, x1)):
                if cc == x0:
                    ch = "╠"
                elif cc == x1 - 1:
                    ch = "╣"
                elif cc in (x0 + 1, x1 - 2):
                    ch = "╦"
                else:
                    ch = "═"
                put(br, cc, ch, cat_col, bg_override=cat_bg)

        # Lingering diagonal katana slash scars!
        for sx, sr, ttl, mttl, rgb, is_air in self.scars:
            frac = ttl / max(0.01, mttl)
            sc = int(round(sx))
            col = _lerp_rgb((35, 22, 55), rgb, frac)
            add_glow(sr, sc, rgb, 2, 4, 0.44 * frac)
            ch_s = "╲" if is_air else "╱"
            put(max(1, sr - 1), sc + ( -1 if is_air else 1), ch_s, col)
            put(sr, sc, ch_s, _lerp_rgb(rgb, (255, 255, 255), frac * 0.55))
            put(min(h - 1, sr + 1), sc + (1 if is_air else -1), ch_s, col)

        pulse_f = 0.5 + 0.5 * math.sin(self.t * 11.0)
        reflect = {}

        # Enemies + Balcony Snipers with Angled Laser Telegraph Sightlines!
        for ex, kind, tele, fired, alive, eelev, aim_x, aim_y in self.enemies:
            if not alive:
                continue
            c = int(round(ex))
            r_base = max(1, min(self.ground, self.ground - int(round(eelev))))
            r_head = max(1, r_base - 1)
            if kind == "sniper":
                # Angled crimson laser sightline down toward Zero!
                if not fired and tele < 0.72 and self.px < ex < self.w:
                    put(max(1, r_head - 1), c, "!", (255, 245, 90))
                    add_glow(r_head, c - 1, (255, 40, 75), 1, 3, 0.30)
                    tr = max(1, min(self.ground, self.ground - int(round(aim_y))))
                    tc = int(round(aim_x))
                    pts = _bresenham(c - 1, r_head, tc, tr, limit=64)
                    laser_rgb = (255, 75, 110) if tele < 0.25 else (175, 34, 58)
                    for idx, (lx, ly) in enumerate(pts[1:-1]):
                        if 1 <= ly < h and 0 <= lx < w and chars[ly][lx] == " ":
                            ch_l = "╱" if (idx % 2 == 0) else "·"
                            put(ly, lx, ch_l, laser_rgb)
                put(r_head, c - 1, "═", (255, 105, 90))
                put(r_head, c, "◈", (255, 65, 95))
                put(r_head, c + 1, "▌", (230, 42, 78))
                put(r_base, c, "▀", (215, 38, 72))
                put(r_base, c + 1, "▜", (185, 32, 65))
            elif kind == "gunner":
                if not fired and tele < 0.48:
                    put(max(1, r_head - 1), c, "!", (255, 240, 85))
                    add_glow(r_head, c - 1, (255, 50, 75), 1, 3, 0.25)
                    for sc in range(max(self.px + 2, c - 10), max(0, c - 1)):
                        if sc < w and chars[r_head][sc] == " ":
                            put(r_head, sc, "─" if sc % 2 == 0 else "·", (165, 32, 52))
                put(r_head, c - 1, "═", (255, 130, 85))
                put(r_head, c, "◉", (255, 95, 95))
                put(r_head, c + 1, "]", (235, 45, 70))
                put(r_base, c, "▀", (225, 42, 68))
                put(r_base, c + 1, "▜", (195, 35, 60))
                if eelev <= 0.1:
                    reflect[c] = ((195, 35, 65), None)
            elif kind == "guard":
                add_glow(r_head, c, (255, 95, 45), 1, 3, 0.20)
                put(r_head, c - 1, "▄", (255, 145, 55))
                put(r_head, c, "▀", (255, 210, 140), bg_override=(235, 52, 68))
                put(r_head, c + 1, "▄", (255, 145, 55))
                put(r_base, c - 1, "▀", (235, 48, 65))
                put(r_base, c, "▛", (225, 42, 62))
                put(r_base, c + 1, "▘", (205, 38, 58))
                if eelev <= 0.1:
                    reflect[c] = ((230, 65, 55), None)
            elif kind == "mine":
                add_glow(r_base, c, (255, 45, 70), 1, 3, 0.30 + 0.12 * pulse_f)
                put(r_base, c - 1, "◢", (235, 38, 68))
                put(r_base, c, "▲", _lerp_rgb((255, 45, 72), (255, 240, 105), pulse_f))
                put(r_base, c + 1, "◣", (235, 38, 68))
                if eelev <= 0.1:
                    for dc in (-1, 0, 1):
                        reflect[c + dc] = ((255, 45, 75), "╩")

        # Chronos Bullet-Time Trajectory Previews for incoming bullets!
        if self.slow_active:
            for bx, by, bvx, bvy, reflected in self.bullets:
                if reflected:
                    continue
                for step_i in range(1, 14):
                    t_proj = step_i * 0.032
                    px_p = int(round(bx + bvx * t_proj))
                    py_p = self.ground - int(round(by + bvy * t_proj))
                    if 1 <= py_p < h and 0 <= px_p < w and chars[py_p][px_p] == " ":
                        near_zero = abs(px_p - self.px) <= 2
                        put(py_p, px_p, "◎" if near_zero else ("·" if step_i % 2 else "∙"),
                            (255, 235, 110) if near_zero else (95, 225, 255))

        # Bullets (blazing crimson incoming vs electric cyan reflected, horizontal or angled!)
        for bx, by, bvx, bvy, reflected in self.bullets:
            c = int(round(bx))
            brow = max(1, min(self.ground, self.ground - int(round(by))))
            angled = abs(bvy) > 3.5
            if reflected:
                add_glow(brow, c, (60, 245, 255), 1, 4, 0.38)
                if angled:
                    put(brow, c, "╱", (255, 255, 255))
                    put(min(h - 1, brow + 1), c - 1, "╱", (85, 245, 255))
                else:
                    put(brow, c - 2, "─", (40, 175, 235))
                    put(brow, c - 1, "━", (85, 245, 255))
                    put(brow, c, "━", (185, 255, 255))
                    put(brow, c + 1, "▶", (255, 255, 255))
            else:
                add_glow(brow, c, (255, 55, 70), 1, 4, 0.34)
                if angled:
                    put(brow, c, "◈", (255, 245, 145))
                    put(max(1, brow - 1), c + 1, "╱", (255, 75, 85))
                else:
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

        # Samurai Zero with 4-segment flowing hot-magenta scarf & Directional Air-Dash Slash!
        r_bot = max(1, min(self.ground, self.ground - int(round(self.y))))
        r_top = max(1, r_bot - 1)
        c = self.px
        if self.crash_timer > 0:
            add_glow(r_bot, c, (255, 45, 75), 2, 5, 0.55)
            for i, ch in enumerate("✦✕✦"):
                put(r_bot, c - 1 + i, ch, (255, 240, 190) if i == 1 else (255, 55, 85))
        else:
            add_glow(r_top, c, (255, 55, 215), 2, 4, 0.24)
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
            if self.y <= 0.15:
                reflect.setdefault(c, ((255, 75, 220), None))

            if self.slash_timer > 0:
                s_frac = self.slash_timer / 0.24
                if self.slash_dir == "air":
                    # Upward-Forward Directional Air-Dash Crescent Cleave!
                    add_glow(max(1, r_top - 1), c + 4, (110, 250, 255), 3, 6, 0.50 * s_frac)
                    add_glow(r_top, c + 4, (255, 75, 230), 2, 5, 0.34 * s_frac)
                    for dr, dc, ch, col in [
                        (-2, 3, "╱", (155, 255, 255)),
                        (-2, 4, "✦", (255, 250, 150)),
                        (-2, 5, "╲", (255, 110, 240)),
                        (-1, 2, "╱", (95, 245, 255)),
                        (-1, 3, "═", (255, 255, 255)),
                        (-1, 4, "╱", (175, 255, 255)),
                        (-1, 5, "▶", (255, 255, 255)),
                        (-1, 6, "╲", (255, 95, 235)),
                        (0, 2, "═", (255, 85, 230)),
                        (0, 3, "╱", (140, 250, 255)),
                        (0, 4, "✦", (255, 245, 130)),
                        (0, 5, "▶", (195, 255, 255)),
                    ]:
                        rr = r_top + dr
                        if 1 <= rr < h:
                            put(rr, c + dc, ch, col)
                else:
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
                    if self.y <= 0.15:
                        for dc in (2, 3, 4, 5):
                            reflect[c + dc] = ((95, 245, 255), None)
            else:
                put(r_top, c + 2, "─", (95, 240, 255))
                put(r_top, c + 3, "▶", (215, 255, 255))

        # Popups
        for pop_x, pop_r, txt, ttl, rgb in self.popups:
            ri = max(1, min(h - 1, int(round(pop_r))))
            ci = int(round(pop_x))
            col = _lerp_rgb((38, 28, 65), rgb, min(1.0, ttl * 2.2))
            for i, ch in enumerate(txt):
                put(ri, ci + i, ch, col, shake=False)

        # VHS Time-Rewind Glitch Overlay ("NO, THAT WON'T WORK.") on death!
        if self.rewind_t > 0:
            # Horizontal row tearing + CRT tracking bars
            for rr in range(1, h):
                tear = int(round(math.sin(rr * 2.3 + self.t * 60.0) * 2.0))
                if tear != 0:
                    chars[rr] = chars[rr][tear:] + chars[rr][:tear]
                    fgs[rr] = fgs[rr][tear:] + fgs[rr][:tear]
                    bgs[rr] = bgs[rr][tear:] + bgs[rr][:tear]
                if (rr + int(self.t * 32)) % 3 == 0:
                    band_rgb = (24, 58, 86) if rr % 2 == 0 else (68, 18, 56)
                    for cc in range(w):
                        bgs[rr][cc] = [
                            _clamp(bgs[rr][cc][0] + band_rgb[0] // 2),
                            _clamp(bgs[rr][cc][1] + band_rgb[1] // 2),
                            _clamp(bgs[rr][cc][2] + band_rgb[2] // 2),
                        ]
                        if random.random() < 0.08:
                            chars[rr][cc] = random.choice(["░", "▒", "─", "━"])
                            fgs[rr][cc] = (115, 245, 255) if rr % 2 == 0 else (255, 85, 215)
            mid_r = max(1, h // 2)
            banner = " ◄◄ NO, THAT WON'T WORK. "
            bx0 = max(1, (w - len(banner)) // 2)
            for i, ch in enumerate(banner):
                put(mid_r, bx0 + i, ch, (255, 255, 255) if i >= 4 else (95, 245, 255), shake=False, bg_override=(48, 12, 34))
            if mid_r - 1 >= 1:
                rew = " ◄◄ REWIND "
                for i, ch in enumerate(rew):
                    put(mid_r - 1, max(1, bx0 + 2) + i, ch, (115, 245, 255), shake=False, bg_override=(16, 36, 56))

        # Top HUD: Chronos energy meter + Katana Combo Rank (D->C->B->A->S->S+) + Kills & Score
        ch_fill = int(round(self.chronos * 6))
        ch_bar = ("━" * ch_fill) + ("─" * (6 - ch_fill))
        if self.rewind_t > 0:
            left_h = "◄◄ VHS REWIND"
            for i, ch in enumerate(left_h):
                put(0, 1 + i, ch, (125, 250, 255), shake=False)
        else:
            left_h = f"CHRONOS {ch_bar}" + (" SLOW" if self.slow_active else "")
            for i, ch in enumerate(left_h):
                if i < 8:
                    col = (140, 255, 255) if self.slow_active else (160, 175, 215)
                elif i < 8 + ch_fill:
                    col = (120, 255, 255) if self.slow_active else (75, 220, 255)
                elif i < 14:
                    col = (48, 62, 92)
                else:
                    col = (180, 255, 255)
                put(0, 1 + i, ch, col, shake=False)

        rank_lbl, rank_col = self._rank_info()
        if rank_lbl == "S+":
            rank_col = _lerp_rgb((255, 215, 80), (255, 255, 255), pulse_f)
        mid_h = f"RANK {rank_lbl}"
        right_h = f"AUTO · {int(self.score):04d}" if self.auto_mode else f"K:{self.kills} · {int(self.score):05d}"
        rx = max(len(left_h) + 3, w - len(right_h) - 1)
        mx = len(left_h) + 3
        if mx + len(mid_h) + 2 < rx:
            for i, ch in enumerate(mid_h):
                put(0, mx + i, ch, (160, 175, 210) if i < 5 else rank_col, shake=False)
        for i, ch in enumerate(right_h):
            put(0, rx + i, ch, (255, 95, 235) if not self.auto_mode else (105, 205, 245), shake=False)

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
                bg = (_clamp(bgs[r][c][0]), _clamp(bgs[r][c][1]), _clamp(bgs[r][c][2]))
                if fg != cur_fg or bg != cur_bg:
                    codes = []
                    if bg != cur_bg:
                        codes.append(f"48;2;{bg[0]};{bg[1]};{bg[2]}")
                        cur_bg = bg
                    if fg != cur_fg:
                        codes.append("39" if fg is None else f"38;2;{_clamp(fg[0])};{_clamp(fg[1])};{_clamp(fg[2])}")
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
                fg = (_clamp(ref_rgb[0]), _clamp(ref_rgb[1]), _clamp(ref_rgb[2]))
                bg = (fg[0] // 5, fg[1] // 5, fg[2] // 5)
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
