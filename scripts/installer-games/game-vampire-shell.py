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
    TITLE = "VAMPIRE SHELL"
    CONTROLS = "[←→↑↓] Движение · [Space] Shockwave · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # 7 rows (row 0 = HUD, rows 1..6 = arena)
        self.sfx = sfx
        self.px = width * 0.5
        self.py = 3.8
        self.vx = 0.0
        self.vy = 0.0
        self.hp = 3
        self.invuln_t = 0.0
        self.lvl = 1
        self.xp = 0
        self.xp_next = 5
        self.kills = 0
        self.score = 0.0
        self.best = 0
        self.orbit_ang = 0.0
        self.bolt_cd = 0.25
        self.shock_charge = 1.0
        self.shock_r = 0.0
        self.shock_t = 0.0
        self.shock_origin = (self.px, self.py)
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
        self.t = 0.0
        self.spawn_t = 0.35

        # enemies: [x, y, hp, max_hp, kind, spd] kind: "swarmer"|"brute"|"boss"
        self.enemies = [
            [8.0, 2.0, 1, 1, "swarmer", 7.5],
            [width - 8.0, 5.2, 1, 1, "swarmer", 7.5],
            [width * 0.78, 1.8, 3, 3, "brute", 4.5],
        ]
        # gems: [x, y, val]
        self.gems = []
        # lightning arcs: [pts_list, ttl, max_ttl]
        self.arcs = []
        # particles: [x, y, vx, vy, ch, ttl, max_ttl, rgb0, rgb1]
        self.particles = []
        self.popups = []

    def _sparks(self, x, y, count, rgb0, rgb1=(95, 22, 55)):
        for _ in range(count):
            ttl = random.uniform(0.18, 0.44)
            self.particles.append([
                x + random.uniform(-0.8, 0.8),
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
            self.lvl = 1
            self.xp = 0
            self.xp_next = 5
            self.hp = 3
            self.crash_timer = 0.0

    def on_key(self, action):
        self._take_control()
        if self.crash_timer > 0:
            return
        if action == "left":
            self.vx = -34.0
        elif action == "right":
            self.vx = 34.0
        elif action == "jump":
            self.vy = -13.0
        elif action == "down":
            self.vy = 13.0
        elif action in ("action", "slow"):
            self._trigger_shockwave(from_user=True)

    def _trigger_shockwave(self, from_user=False):
        if self.shock_charge < 0.99:
            return
        self.shock_charge = 0.0
        self.shock_t = 0.42
        self.shock_r = 1.0
        self.shock_origin = (self.px, self.py)
        self.hitstop_t = 0.042
        self._shake(0.24, 1.3)
        self.border_flash = 0.22
        self.border_flash_col = 201
        if from_user:
            self.sfx.play("boost")
            self._popup(self.px + 2, max(1.2, self.py - 1.0), "SHOCKWAVE!", (255, 130, 245))
        # Blast and damage nearby horde immediately
        for e in self.enemies:
            dx = (e[0] - self.px) * 0.5
            dy = e[1] - self.py
            d = math.hypot(dx, dy)
            if d < 9.0:
                e[2] -= 2
                if d > 0.1:
                    e[0] += (dx / d) * 8.0
                    e[1] = max(1.2, min(self.h - 1.2, e[1] + (dy / d) * 2.5))
                self._sparks(e[0], e[1], 6, (255, 140, 250), (85, 25, 145))

    @staticmethod
    def _bresenham(x0, y0, x1, y1):
        pts = []
        dx = abs(x1 - x0)
        dy = -abs(y1 - y0)
        sx = 1 if x0 < x1 else -1
        sy = 1 if y0 < y1 else -1
        err = dx + dy
        x, y = x0, y0
        for _ in range(96):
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

    def _fire_chain_lightning(self):
        alive = [e for e in self.enemies if e[2] > 0]
        if not alive:
            return
        max_hops = min(4, 1 + (self.lvl // 2))
        hit_ids = set()
        cx, cy = self.px, self.py
        chain_pts = []
        for _ in range(max_hops):
            best_i = None
            best_d = 18.0
            for idx, e in enumerate(self.enemies):
                if idx in hit_ids or e[2] <= 0:
                    continue
                d = math.hypot((e[0] - cx) * 0.5, e[1] - cy)
                if d < best_d:
                    best_d = d
                    best_i = idx
            if best_i is None:
                break
            hit_ids.add(best_i)
            t = self.enemies[best_i]
            t[2] -= 1
            pts = self._bresenham(int(round(cx)), int(round(cy)), int(round(t[0])), int(round(t[1])))
            chain_pts.extend(pts)
            self._sparks(t[0], t[1], 5, (215, 255, 255), (45, 165, 255))
            cx, cy = t[0], t[1]
        if chain_pts:
            self.arcs.append([chain_pts, 0.16, 0.16])
            if not self.auto_mode:
                self.sfx.play("laser")

    def _kill_enemy(self, e):
        self.kills += 1
        is_boss = e[4] == "boss"
        pts = 200 if is_boss else (55 if e[4] == "brute" else 25)
        self.score += pts
        self.gems.append([e[0], e[1], 3 if is_boss else (2 if e[4] == "brute" else 1)])
        if is_boss:
            self.hitstop_t = 0.055
            self._shake(0.28, 1.4)
            self.border_flash = 0.24
            self.border_flash_col = 226
            self._sparks(e[0], e[1], 20, (255, 250, 180), (255, 45, 85))
            if not self.auto_mode:
                self.sfx.play("win")
                self._popup(e[0], max(1.2, e[1] - 0.8), f"TITAN +{pts}!", (255, 235, 95))
        else:
            self._sparks(e[0], e[1], 7, (255, 155, 95), (215, 35, 75))
        if not self.auto_mode and int(self.score) > self.best:
            self.best = int(self.score)

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.invuln_t = max(0.0, self.invuln_t - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0:
            self.shake_mag = 0.0

        if self.hitstop_t > 0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        self.shock_charge = min(1.0, self.shock_charge + dt * 0.22)
        if self.shock_t > 0:
            self.shock_t = max(0.0, self.shock_t - dt)
            self.shock_r += dt * 28.0
        self.orbit_ang += dt * (4.2 + self.lvl * 0.35)

        self.arcs = [[a[0], a[1] - dt, a[2]] for a in self.arcs if a[1] - dt > 0]
        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] < self.w and 1 <= p[1] < self.h
        ]
        self.popups = [
            [p[0], p[1] - dt * 1.3, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]

        if self.crash_timer > 0:
            return

        # Autopilot kites hordes and grabs XP gems
        if self.auto_mode:
            rx, ry = 0.0, 0.0
            for e in self.enemies:
                dx = (self.px - e[0]) * 0.5
                dy = self.py - e[1]
                d = math.hypot(dx, dy) + 0.1
                if d < 7.0:
                    rx += (dx / d) * (9.0 / d)
                    ry += (dy / d) * (4.5 / d)
            if abs(rx) > 0.2 or abs(ry) > 0.2:
                self.vx = max(-24.0, min(24.0, rx * 6.0))
                self.vy = max(-9.0, min(9.0, ry * 3.0))
            elif self.gems:
                g = self.gems[0]
                self.vx = max(-22.0, min(22.0, (g[0] - self.px) * 3.0))
                self.vy = max(-8.0, min(8.0, (g[1] - self.py) * 3.0))
            if self.shock_charge >= 0.99 and len(self.enemies) >= 6:
                self._trigger_shockwave(False)

        self.px = max(3.0, min(float(self.w - 4), self.px + self.vx * dt))
        self.py = max(1.3, min(float(self.h - 1.2), self.py + self.vy * dt))
        self.vx *= 0.80
        self.vy *= 0.78

        # Orbiting satellites (aspect-corrected Rx = 2.1 * Ry for true terminal circle!)
        num_orbs = min(5, 2 + (self.lvl - 1) // 2)
        rx_orb, ry_orb = 5.4, 2.3
        for oi in range(num_orbs):
            ang = self.orbit_ang + (2.0 * math.pi * oi / num_orbs)
            ox = self.px + rx_orb * math.cos(ang)
            oy = self.py + ry_orb * math.sin(ang)
            for e in self.enemies:
                if e[2] > 0 and abs(e[0] - ox) <= 1.6 and abs(e[1] - oy) <= 0.85:
                    e[2] -= 1
                    self._sparks(e[0], e[1], 4, (130, 250, 255), (35, 110, 220))

        # Auto Bresenham Chain Lightning
        self.bolt_cd -= dt
        if self.bolt_cd <= 0:
            self._fire_chain_lightning()
            self.bolt_cd = max(0.32, 0.70 - self.lvl * 0.04)

        # Process enemy deaths & movement
        alive_next = []
        for e in self.enemies:
            if e[2] <= 0:
                self._kill_enemy(e)
                continue
            dx = self.px - e[0]
            dy = self.py - e[1]
            d = math.hypot(dx * 0.5, dy) + 0.01
            e[0] += (dx / d) * e[5] * dt * 0.75
            e[1] = max(1.1, min(self.h - 1.1, e[1] + (dy / d) * e[5] * dt * 0.42))
            alive_next.append(e)
        self.enemies = alive_next

        # Magnetize & collect XP gems
        kept_g = []
        for g in self.gems:
            dx = self.px - g[0]
            dy = self.py - g[1]
            d = math.hypot(dx * 0.5, dy)
            if d < 7.5 and d > 0.1:
                g[0] += (dx / d) * 24.0 * dt
                g[1] += (dy / d) * 12.0 * dt
            if abs(g[0] - self.px) <= 1.8 and abs(g[1] - self.py) <= 0.9:
                self.xp += g[2]
                self.score += 15 * g[2]
                if not self.auto_mode:
                    self.sfx.play("coin")
                if self.xp >= self.xp_next:
                    self.xp -= self.xp_next
                    self.lvl = min(9, self.lvl + 1)
                    self.xp_next = 5 + self.lvl * 3
                    self.border_flash = 0.20
                    self.border_flash_col = 82
                    self._sparks(self.px, self.py, 10, (140, 255, 175), (35, 180, 95))
                    if not self.auto_mode:
                        self.sfx.play("win")
                        self._popup(self.px + 2, max(1.2, self.py - 1.0), f"LVL {self.lvl}!", (125, 255, 165))
            else:
                kept_g.append(g)
        self.gems = kept_g

        # Spawn waves from arena edges
        self.spawn_t -= dt
        if self.spawn_t <= 0 and len(self.enemies) < 16:
            edge = random.choice(["l", "r", "t", "b"])
            if edge == "l":
                sx, sy = 1.0, random.uniform(1.3, self.h - 1.3)
            elif edge == "r":
                sx, sy = float(self.w - 2), random.uniform(1.3, self.h - 1.3)
            elif edge == "t":
                sx, sy = random.uniform(3.0, self.w - 4.0), 1.1
            else:
                sx, sy = random.uniform(3.0, self.w - 4.0), float(self.h - 1.1)

            if self.kills > 0 and self.kills % 14 == 0 and not any(e[4] == "boss" for e in self.enemies):
                self.enemies.append([float(self.w - 5), 3.5, 9, 9, "boss", 4.0])
            elif random.random() < 0.25:
                self.enemies.append([sx, sy, 3, 3, "brute", 4.6])
            else:
                self.enemies.append([sx, sy, 1, 1, "swarmer", 7.4 + self.lvl * 0.35])
            self.spawn_t = max(0.32, 0.85 - self.lvl * 0.05)

        if not self.auto_mode and int(self.score) > self.best:
            self.best = int(self.score)

        # Contact damage check
        if self.invuln_t <= 0:
            for e in self.enemies:
                rad_x = 2.6 if e[4] == "boss" else 1.4
                if abs(e[0] - self.px) <= rad_x and abs(e[1] - self.py) <= 0.75:
                    if self.auto_mode:
                        self._trigger_shockwave(False)
                        self.invuln_t = 0.8
                    else:
                        self.hp -= 1
                        self.invuln_t = 1.0
                        self.hitstop_t = 0.048
                        self._shake(0.24, 1.3)
                        self.border_flash = 0.26
                        self.border_flash_col = 196
                        self._sparks(self.px, self.py, 14, (255, 230, 170), (245, 35, 75))
                        if self.hp <= 0:
                            self.best = max(self.best, int(self.score))
                            self.score = 0.0
                            self.kills = 0
                            self.lvl = 1
                            self.xp = 0
                            self.xp_next = 5
                            self.hp = 3
                            self.crash_timer = 0.45
                            self.sfx.play("crash")
                            if download_done:
                                self.crashed_after_done = True
                            self.enemies = []
                            self.gems = []
                        else:
                            self.sfx.play("deflect")
                            self._popup(self.px + 2, max(1.2, self.py - 1.0), f"HP {self.hp}!", (255, 95, 110))
                    break

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [[[8, 10, 19] if r == 0 else [7, 8, 15 + r] for _ in range(w)] for r in range(h)]

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0
        sh_y = int(round(random.uniform(-0.5 * self.shake_mag, 0.5 * self.shake_mag))) if self.shake_t > 0 else 0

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

        def put(r, c, ch, fg, shake=True):
            if shake:
                r += sh_y
                c += sh_x
            if 0 <= r < h and 0 <= c < w:
                chars[r][c] = ch
                fgs[r][c] = fg

        pulse = 0.5 + 0.5 * math.sin(self.t * 10.0)

        # Expanding shockwave ring!
        if self.shock_t > 0:
            ox, oy = self.shock_origin
            sf = self.shock_t / 0.42
            scol = _lerp_rgb((110, 35, 165), (255, 185, 255), sf)
            for ang_i in range(28):
                a = (2.0 * math.pi * ang_i) / 28.0
                rc = int(round(ox + self.shock_r * math.cos(a)))
                rr = int(round(oy + (self.shock_r * 0.45) * math.sin(a)))
                if 1 <= rr < h and 0 <= rc < w:
                    put(rr, rc, "○" if sf > 0.5 else "·", scol)
                    add_glow(rr, rc, (245, 75, 235), 1, 2, 0.25 * sf)

        # XP Gems
        for gx, gy, val in self.gems:
            r, c = int(round(gy)), int(round(gx))
            rgb = (105, 255, 155) if val == 1 else (255, 225, 85)
            add_glow(r, c, rgb, 1, 2, 0.18)
            put(r, c, "◆" if val > 1 else "◇", rgb)

        # Bresenham Chain Lightning arcs
        for pts, ttl, mttl in self.arcs:
            af = ttl / max(0.01, mttl)
            col = _lerp_rgb((45, 175, 255), (240, 255, 255), af)
            for idx, (lx, ly) in enumerate(pts):
                if 1 <= ly < h and 0 <= lx < w:
                    ch = ("╱", "─", "╲")[idx % 3]
                    put(ly, lx, ch, col)
                    if idx % 2 == 0:
                        add_glow(ly, lx, (75, 235, 255), 1, 2, 0.34 * af)

        # Enemies & Multi-part Titan Boss
        for ex, ey, hp, _mhp, kind, _ in self.enemies:
            r, c = int(round(ey)), int(round(ex))
            if kind == "boss":
                add_glow(r, c, (255, 55, 75), 2, 5, 0.36 + 0.10 * pulse)
                for i, ch in enumerate("◢╬◉╬◣"):
                    put(r, c - 2 + i, ch, (255, 235, 105) if i == 2 else (255, 55, 85))
            elif kind == "brute":
                add_glow(r, c, (255, 115, 45), 1, 2, 0.22)
                put(r, c, "▓" if hp > 1 else "▒", (255, 145, 55))
            else:
                put(r, c, "v" if pulse > 0.5 else "▾", (255, 75, 125))

        # Orbiting Satellites
        num_orbs = min(5, 2 + (self.lvl - 1) // 2)
        for oi in range(num_orbs):
            ang = self.orbit_ang + (2.0 * math.pi * oi / num_orbs)
            oc = int(round(self.px + 5.4 * math.cos(ang)))
            orr = int(round(self.py + 2.3 * math.sin(ang)))
            if 1 <= orr < h and 0 <= oc < w:
                add_glow(orr, oc, (65, 240, 255), 1, 2, 0.28)
                put(orr, oc, "◈", (165, 255, 255))

        # Sparks
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            frac = 1.0 - ttl / max(0.01, mttl)
            put(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, frac))

        # Player @
        pr, pc = int(round(self.py)), int(round(self.px))
        if self.crash_timer > 0:
            add_glow(pr, pc, (255, 45, 75), 2, 4, 0.55)
            for i, ch in enumerate("✦✕✦"):
                put(pr, pc - 1 + i, ch, (255, 75, 95))
        else:
            p_rgb = (255, 255, 255) if (self.invuln_t <= 0 or int(self.t * 16) % 2 == 0) else (255, 95, 120)
            add_glow(pr, pc, (85, 245, 255), 1, 3, 0.30)
            put(pr, pc, "@", p_rgb)

        # Popups
        for px, py, txt, ttl, rgb in self.popups:
            ri = max(1, min(h - 1, int(round(py))))
            ci = int(round(px))
            col = _lerp_rgb((35, 42, 65), rgb, min(1.0, ttl * 2.2))
            for i, ch in enumerate(txt):
                put(ri, ci + i, ch, col, shake=False)

        # Top HUD (HP, LVL, Shockwave, Kills/Score)
        hearts = ("♥" * self.hp) + ("·" * (3 - self.hp))
        shock_lbl = "SHOCK READY!" if self.shock_charge >= 0.99 else f"SHOCK {int(self.shock_charge * 100):2d}%"
        left_h = f"{hearts} LVL {self.lvl} · {shock_lbl}"
        for i, ch in enumerate(left_h):
            if i < 3:
                col = (255, 75, 105) if i < self.hp else (65, 45, 58)
            elif i < 10:
                col = (120, 255, 165)
            else:
                col = (255, 130, 245) if self.shock_charge >= 0.99 else (130, 155, 195)
            put(0, 1 + i, ch, col, shake=False)

        right_h = f"AUTO · {int(self.score):04d}" if self.auto_mode else f"KILLS {self.kills} · {int(self.score):05d}"
        rx = max(len(left_h) + 3, w - len(right_h) - 1)
        for i, ch in enumerate(right_h):
            put(0, rx + i, ch, (255, 225, 95) if not self.auto_mode else (105, 205, 245), shake=False)

        rows = []
        for r in range(h):
            if not use_color:
                rows.append("".join(chars[r]))
                continue
            out, cur_fg, cur_bg = [], None, None
            for c in range(w):
                ch, fg, bg = chars[r][c], fgs[r][c], tuple(bgs[r][c])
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

        # Bottom XP progress rail
        xp_fill = int(round((self.xp / max(1, self.xp_next)) * w))
        if not use_color:
            rows.append(("━" * xp_fill) + ("─" * (w - xp_fill)))
            return rows
        rail = []
        if xp_fill > 0:
            rail.append(f"\x1b[38;2;95;250;160;48;2;14;32;24m{'━' * xp_fill}")
        if xp_fill < w:
            rail.append(f"\x1b[38;2;45;58;88;48;2;10;12;22m{'─' * (w - xp_fill)}")
        rail.append("\x1b[0m")
        rows.append("".join(rail))
        return rows
