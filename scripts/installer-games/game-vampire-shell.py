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


class Game:
    TITLE = "VAMPIRE SHELL"
    CONTROLS = "[←→↑↓] Движение · [Space] Shockwave · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # dynamic 7..20 rows (row 0 = HUD, rows 1..h-1 = arena)
        self.sfx = sfx
        self.px = width * 0.5
        self.py = max(2.2, height * 0.52)
        self.vx = 0.0
        self.vy = 0.0
        self.hp = 3
        self.invuln_t = 0.0
        self.lvl = 1
        self.xp = 0
        self.xp_next = 5
        self.kills = 0
        self.next_boss_kills = 14
        self.score = 0.0
        self.best = 0

        # Curse / Overdrive multiplier (1..5)
        self.curse_mult = 1
        self.curse_timer = 0.0

        # 3 Distinct Weapon Evolutions:
        # 1) Orbiting Satellites (evolves to Plasma Blades at Lvl 5)
        self.orbit_ang = 0.0
        self.orb_ry = min(3.1, max(2.1, height * 0.19))
        self.orb_rx = self.orb_ry * 2.15
        # 2) Bresenham Chain Lightning (evolves to Storm Arc at Lvl 4)
        self.bolt_cd = 0.25
        # 3) Piercing Fireball (Lvl 2+) & Frost Nova (Lvl 3+)
        self.fireball_cd = 1.1
        self.frost_cd = 2.6
        self.frost_t = 0.0
        self.frost_r = 0.0
        self.frost_origin = (self.px, self.py)

        # Manual Shockwave & Magnet Vacuum
        self.shock_charge = 1.0
        self.shock_r = 0.0
        self.shock_t = 0.0
        self.shock_origin = (self.px, self.py)
        self.vacuum_t = 0.0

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
        self.crate_cd = 4.5

        # enemies: [x, y, hp, max_hp, kind, spd, chill_t]  kind: "swarmer"|"brute"
        self.enemies = [
            [8.0, max(1.8, height * 0.28), 1, 1, "swarmer", 7.5, 0.0],
            [width - 8.0, min(height - 1.5, height * 0.76), 1, 1, "swarmer", 7.5, 0.0],
            [width * 0.78, max(1.8, height * 0.25), 3, 3, "brute", 4.5, 0.0],
        ]
        # Multi-part Boss Titan (None when inactive)
        self.boss = None
        # Destructible Supply Crates [x, y, hp]
        self.crates = []
        if height >= 10:
            self.crates.append([width * 0.24, max(2.0, height * 0.72), 2])
        # Pickups dropped from crates: [x, y, kind, ttl]  kind: "U"(vacuum) | "+"(medkit) | "!"(overdrive)
        self.pickups = []
        # Piercing Fireballs: [x, y, vx, vy, pierces, ttl, hit_set]
        self.fireballs = []
        # gems: [x, y, val]
        self.gems = []
        # lightning arcs: [pts_list, ttl, max_ttl, storm]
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
        self.popups.append([float(x), float(y), txt, 0.78, rgb])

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
            self.next_boss_kills = 14
            self.lvl = 1
            self.xp = 0
            self.xp_next = 5
            self.hp = 3
            self.curse_mult = 1
            self.curse_timer = 0.0
            self.boss = None
            self.crash_timer = 0.0

    def on_key(self, action):
        self._take_control()
        if self.crash_timer > 0:
            return
        if action == "left":
            self.vx = -36.0
        elif action == "right":
            self.vx = 36.0
        elif action == "jump":
            self.vy = -15.5
        elif action == "down":
            self.vy = 15.5
        elif action in ("action", "slow"):
            self._trigger_shockwave(from_user=True)

    def _spawn_boss(self):
        tall = self.h >= 10
        t_hp = 5 if tall else 3
        c_hp = 14 if tall else 9
        self.boss = {
            "x": float(self.w - 8),
            "y": max(2.5, self.h * 0.5),
            "l_hp": t_hp,
            "l_max": t_hp,
            "r_hp": t_hp,
            "r_max": t_hp,
            "c_hp": c_hp,
            "c_max": c_hp,
            "spd": 3.8,
            "ring_cd": 2.4,
            "ring_tele": 0.0,
            "ring_fire": 0.0,
            "ring_r": 0.0,
            "ring_max_r": min(11.5, max(7.0, self.h * 0.68)),
            "tall": tall,
        }
        self.border_flash = 0.26
        self.border_flash_col = 196
        self._popup(self.w * 0.5 - 6, max(1.8, self.h * 0.35), "BOSS TITAN!", (255, 85, 115))

    def _damage_boss(self, hx, hy, dmg):
        b = self.boss
        if b is None:
            return False
        t_off = 4.2 if b["tall"] else 2.8
        # Destructible Left Turret
        if b["l_hp"] > 0 and abs(hx - (b["x"] - t_off)) <= 2.3 and abs(hy - b["y"]) <= 1.6:
            b["l_hp"] = max(0, b["l_hp"] - dmg)
            self._sparks(hx, hy, 5, (255, 225, 95), (255, 65, 75))
            if b["l_hp"] <= 0:
                self.score += 120 * self.curse_mult
                self.gems.append([b["x"] - t_off, b["y"], 3])
                self._shake(0.20, 1.1)
                self._sparks(b["x"] - t_off, b["y"], 14, (255, 240, 150), (255, 45, 75))
                if not self.auto_mode:
                    self.sfx.play("coin")
                    self._popup(b["x"] - t_off, max(1.2, b["y"] - 1.0), "TURRET DOWN!", (255, 225, 95))
            return True
        # Destructible Right Turret
        if b["r_hp"] > 0 and abs(hx - (b["x"] + t_off)) <= 2.3 and abs(hy - b["y"]) <= 1.6:
            b["r_hp"] = max(0, b["r_hp"] - dmg)
            self._sparks(hx, hy, 5, (255, 225, 95), (255, 65, 75))
            if b["r_hp"] <= 0:
                self.score += 120 * self.curse_mult
                self.gems.append([b["x"] + t_off, b["y"], 3])
                self._shake(0.20, 1.1)
                self._sparks(b["x"] + t_off, b["y"], 14, (255, 240, 150), (255, 45, 75))
                if not self.auto_mode:
                    self.sfx.play("coin")
                    self._popup(b["x"] + t_off - 4, max(1.2, b["y"] - 1.0), "TURRET DOWN!", (255, 225, 95))
            return True
        # Central Core
        if abs(hx - b["x"]) <= 3.0 and abs(hy - b["y"]) <= 1.8:
            exposed = (b["l_hp"] <= 0 and b["r_hp"] <= 0)
            b["c_hp"] = max(0, b["c_hp"] - (dmg * (2 if exposed else 1)))
            self._sparks(hx, hy, 6, (215, 255, 255), (255, 55, 85))
            if b["c_hp"] <= 0:
                self.kills += 1
                self.next_boss_kills = self.kills + 16
                pts = 300 * self.curse_mult
                self.score += pts
                for dx, dy in ((-2, 0), (0, -0.5), (2, 0), (0, 0.5)):
                    self.gems.append([max(2.0, min(self.w - 3.0, b["x"] + dx)), max(1.4, min(self.h - 1.3, b["y"] + dy)), 3])
                self.pickups.append([b["x"], b["y"], "U", 12.0])
                self.hitstop_t = 0.058
                self._shake(0.30, 1.5)
                self.border_flash = 0.28
                self.border_flash_col = 226
                self._sparks(b["x"], b["y"], 24, (255, 250, 180), (255, 45, 85))
                if not self.auto_mode:
                    self.best = max(self.best, int(self.score))
                    self.sfx.play("win")
                    self._popup(b["x"] - 4, max(1.2, b["y"] - 1.0), f"TITAN +{pts}!", (255, 235, 95))
                self.boss = None
            return True
        return False

    def _break_crate(self, crate):
        cx, cy = crate[0], crate[1]
        self._sparks(cx, cy, 10, (255, 230, 110), (215, 110, 35))
        if self.hp < 3 and random.random() < 0.55:
            pkind = "+"
        else:
            pkind = random.choices(["U", "!", "+"], weights=[60, 25, 15])[0]
        self.pickups.append([cx, cy, pkind, 11.0])
        if not self.auto_mode:
            self.sfx.play("coin")

    def _trigger_shockwave(self, from_user=False):
        if self.shock_charge < 0.99:
            return
        self.shock_charge = 0.0
        self.shock_t = 0.44
        self.shock_r = 1.0
        self.shock_origin = (self.px, self.py)
        self.hitstop_t = 0.042
        self._shake(0.24, 1.3)
        self.border_flash = 0.22
        self.border_flash_col = 201
        if from_user:
            self.sfx.play("boost")
            self._popup(self.px + 2, max(1.2, self.py - 1.0), "SHOCKWAVE!", (255, 130, 245))
        for e in self.enemies:
            dx = (e[0] - self.px) * 0.5
            dy = e[1] - self.py
            d = math.hypot(dx, dy)
            if d < 10.5:
                e[2] -= 2
                if d > 0.1:
                    e[0] = max(1.5, min(self.w - 2.0, e[0] + (dx / d) * 8.5))
                    e[1] = max(1.2, min(self.h - 1.2, e[1] + (dy / d) * 2.8))
                self._sparks(e[0], e[1], 6, (255, 140, 250), (85, 25, 145))
        if self.boss is not None:
            d = math.hypot((self.boss["x"] - self.px) * 0.5, self.boss["y"] - self.py)
            if d < 11.5:
                self._damage_boss(self.boss["x"], self.boss["y"], 2)
        for cr in self.crates:
            if math.hypot((cr[0] - self.px) * 0.5, cr[1] - self.py) < 10.5:
                cr[2] = 0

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
        storm = self.lvl >= 4
        max_hops = min(6, 2 + (self.lvl // 2)) if storm else min(3, 1 + (self.lvl // 2))
        dmg = 2 if storm else 1
        hit_ids = set()
        cx, cy = self.px, self.py
        chain_pts = []
        for _ in range(max_hops):
            best_i = None
            best_d = 21.0 if storm else 17.0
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
            t[2] -= dmg
            chain_pts.extend(self._bresenham(int(round(cx)), int(round(cy)), int(round(t[0])), int(round(t[1]))))
            self._sparks(t[0], t[1], 5, (215, 255, 255), (45, 165, 255))
            cx, cy = t[0], t[1]
        # Also arc onto Boss Titan or Supply Crates if nearby!
        if self.boss is not None and math.hypot((self.boss["x"] - cx) * 0.5, self.boss["y"] - cy) < 18.0:
            b = self.boss
            t_off = 4.2 if b["tall"] else 2.8
            tx = b["x"] - t_off if b["l_hp"] > 0 else (b["x"] + t_off if b["r_hp"] > 0 else b["x"])
            chain_pts.extend(self._bresenham(int(round(cx)), int(round(cy)), int(round(tx)), int(round(b["y"]))))
            self._damage_boss(tx, b["y"], dmg)
        elif not chain_pts and self.crates:
            cr = self.crates[0]
            if math.hypot((cr[0] - cx) * 0.5, cr[1] - cy) < 15.0:
                cr[2] -= 1
                chain_pts.extend(self._bresenham(int(round(cx)), int(round(cy)), int(round(cr[0])), int(round(cr[1]))))
        if chain_pts:
            self.arcs.append([chain_pts, 0.17, 0.17, storm])
            if not self.auto_mode:
                self.sfx.play("laser")

    def _fire_piercing_fireball(self):
        # Aim toward nearest enemy or Boss Titan!
        tx, ty = None, None
        best_d = 999.0
        for e in self.enemies:
            if e[2] > 0:
                d = math.hypot((e[0] - self.px) * 0.5, e[1] - self.py)
                if d < best_d:
                    best_d, tx, ty = d, e[0], e[1]
        if self.boss is not None:
            d = math.hypot((self.boss["x"] - self.px) * 0.5, self.boss["y"] - self.py)
            if d < best_d:
                tx, ty = self.boss["x"], self.boss["y"]
        if tx is None:
            return
        dx, dy = tx - self.px, ty - self.py
        dn = max(0.5, math.hypot(dx * 0.5, dy))
        vx = (dx / dn) * 14.0
        vy = (dy / dn) * 7.2
        pierces = 3 + self.lvl // 2
        self.fireballs.append([self.px, self.py, vx, vy, pierces, 2.2, set()])
        self._sparks(self.px, self.py, 5, (255, 225, 110), (255, 80, 25))

    def _trigger_frost_nova(self):
        self.frost_t = 0.45
        self.frost_r = 1.0
        self.frost_origin = (self.px, self.py)
        rad = min(13.0, 8.0 + self.lvl * 0.6)
        hit_any = False
        for e in self.enemies:
            d = math.hypot((e[0] - self.px) * 0.5, e[1] - self.py)
            if d < rad:
                e[2] -= 1
                e[6] = 2.4  # chilled/slowed!
                hit_any = True
                self._sparks(e[0], e[1], 4, (175, 245, 255), (45, 130, 235))
        if self.boss is not None and math.hypot((self.boss["x"] - self.px) * 0.5, self.boss["y"] - self.py) < rad:
            self._damage_boss(self.boss["x"], self.boss["y"], 1)
            hit_any = True
        if hit_any and not self.auto_mode:
            self._popup(self.px + 2, max(1.2, self.py - 1.2), "FROST NOVA!", (145, 240, 255))

    def _kill_enemy(self, e):
        self.kills += 1
        self.curse_timer = 3.8
        if self.kills % 5 == 0:
            self.curse_mult = min(5, self.curse_mult + 1)
        pts = (55 if e[4] == "brute" else 25) * self.curse_mult
        self.score += pts
        self.gems.append([e[0], e[1], 2 if e[4] == "brute" else 1])
        self._sparks(e[0], e[1], 7, (255, 155, 95), (215, 35, 75))
        if not self.auto_mode and int(self.score) > self.best:
            self.best = int(self.score)

    def _gain_xp(self, amt):
        self.xp += amt
        self.score += 15 * amt * self.curse_mult
        while self.xp >= self.xp_next:
            self.xp -= self.xp_next
            prev_lvl = self.lvl
            self.lvl = min(9, self.lvl + 1)
            self.xp_next = 5 + self.lvl * 3
            self.border_flash = 0.22
            self.border_flash_col = 82
            self._sparks(self.px, self.py, 12, (140, 255, 175), (35, 180, 95))
            if not self.auto_mode:
                self.sfx.play("win")
                evo = None
                if prev_lvl < 2 <= self.lvl:
                    evo = "LVL 2: FIREBALL!"
                elif prev_lvl < 3 <= self.lvl:
                    evo = "LVL 3: FROST NOVA!"
                elif prev_lvl < 4 <= self.lvl:
                    evo = "LVL 4: STORM ARC!"
                elif prev_lvl < 5 <= self.lvl:
                    evo = "LVL 5: PLASMA BLADES!"
                self._popup(self.px + 2, max(1.2, self.py - 1.0), evo or f"LVL {self.lvl}!", (125, 255, 165))

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.invuln_t = max(0.0, self.invuln_t - dt)
        self.vacuum_t = max(0.0, self.vacuum_t - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0:
            self.shake_mag = 0.0

        if self.hitstop_t > 0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        if self.curse_timer > 0:
            self.curse_timer = max(0.0, self.curse_timer - dt)
            if self.curse_timer == 0 and self.curse_mult > 1:
                self.curse_mult = max(1, self.curse_mult - 1)
                self.curse_timer = 2.6 if self.curse_mult > 1 else 0.0

        self.shock_charge = min(1.0, self.shock_charge + dt * 0.22)
        if self.shock_t > 0:
            self.shock_t = max(0.0, self.shock_t - dt)
            self.shock_r += dt * 30.0
        if self.frost_t > 0:
            self.frost_t = max(0.0, self.frost_t - dt)
            self.frost_r += dt * 26.0

        self.orbit_ang += dt * (4.4 + self.lvl * 0.40)

        self.arcs = [[a[0], a[1] - dt, a[2], a[3]] for a in self.arcs if a[1] - dt > 0]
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

        # Smart Autopilot kites hordes, dodges Boss Titan laser ring, cracks crates & grabs pickups!
        if self.auto_mode:
            rx, ry = 0.0, 0.0
            for e in self.enemies:
                dx = (self.px - e[0]) * 0.5
                dy = self.py - e[1]
                d = math.hypot(dx, dy) + 0.1
                if d < 7.5:
                    rx += (dx / d) * (9.5 / d)
                    ry += (dy / d) * (5.0 / d)
            if self.boss is not None:
                dx = (self.px - self.boss["x"]) * 0.5
                dy = self.py - self.boss["y"]
                d = math.hypot(dx, dy) + 0.1
                avoid = self.boss["ring_max_r"] * 0.65 if (self.boss["ring_tele"] > 0 or self.boss["ring_fire"] > 0) else 7.5
                if d < avoid:
                    rx += (dx / d) * 16.0
                    ry += (dy / d) * 8.0
            if abs(rx) > 0.25 or abs(ry) > 0.25:
                self.vx = max(-26.0, min(26.0, rx * 6.0))
                self.vy = max(-11.0, min(11.0, ry * 3.5))
            elif self.pickups:
                pk = self.pickups[0]
                self.vx = max(-24.0, min(24.0, (pk[0] - self.px) * 3.5))
                self.vy = max(-10.0, min(10.0, (pk[1] - self.py) * 3.5))
            elif self.gems:
                g = self.gems[0]
                self.vx = max(-22.0, min(22.0, (g[0] - self.px) * 3.0))
                self.vy = max(-9.0, min(9.0, (g[1] - self.py) * 3.0))
            if self.shock_charge >= 0.99 and len(self.enemies) >= 6:
                self._trigger_shockwave(False)

        self.px = max(3.0, min(float(self.w - 4), self.px + self.vx * dt))
        self.py = max(1.4, min(float(self.h - 1.2), self.py + self.vy * dt))
        self.vx *= 0.80
        self.vy *= 0.78

        # Weapon 1: Aspect-corrected Orbiting Satellites (evolve to Plasma Blades at Lvl 5!)
        blades = self.lvl >= 5
        num_orbs = min(6, 2 + (self.lvl // 2))
        orb_dmg = 2 if blades else 1
        for oi in range(num_orbs):
            ang = self.orbit_ang + (2.0 * math.pi * oi / num_orbs)
            ox = self.px + self.orb_rx * math.cos(ang)
            oy = self.py + self.orb_ry * math.sin(ang)
            for e in self.enemies:
                if e[2] > 0 and abs(e[0] - ox) <= 1.7 and abs(e[1] - oy) <= 0.95:
                    e[2] -= orb_dmg
                    self._sparks(e[0], e[1], 4, (255, 195, 110) if blades else (130, 250, 255), (35, 110, 220))
            if self.boss is not None:
                self._damage_boss(ox, oy, orb_dmg)
            for cr in self.crates:
                if cr[2] > 0 and abs(cr[0] - ox) <= 2.0 and abs(cr[1] - oy) <= 1.0:
                    cr[2] -= 1

        # Weapon 2: Bresenham Chain Lightning (evolves to Storm Arc at Lvl 4!)
        self.bolt_cd -= dt
        if self.bolt_cd <= 0:
            self._fire_chain_lightning()
            self.bolt_cd = max(0.30, 0.68 - self.lvl * 0.04)

        # Weapon 3a: Piercing Fireball (unlocks at Lvl 2+!)
        if self.lvl >= 2:
            self.fireball_cd -= dt
            if self.fireball_cd <= 0:
                self._fire_piercing_fireball()
                self.fireball_cd = max(0.75, 1.45 - self.lvl * 0.07)

        # Weapon 3b: Frost Nova (unlocks at Lvl 3+!)
        if self.lvl >= 3:
            self.frost_cd -= dt
            if self.frost_cd <= 0:
                self._trigger_frost_nova()
                self.frost_cd = max(2.2, 3.6 - self.lvl * 0.14)

        # Advance Piercing Fireballs
        next_fb = []
        for fb in self.fireballs:
            fb[0] += fb[2] * dt
            fb[1] += fb[3] * dt
            fb[5] -= dt
            if fb[5] <= 0 or not (0 <= fb[0] < self.w and 1.0 <= fb[1] < self.h):
                continue
            for idx, e in enumerate(self.enemies):
                if e[2] > 0 and idx not in fb[6] and abs(e[0] - fb[0]) <= 2.0 and abs(e[1] - fb[1]) <= 1.05:
                    e[2] -= 2
                    fb[4] -= 1
                    fb[6].add(idx)
                    self._sparks(e[0], e[1], 7, (255, 215, 85), (255, 55, 25))
                    if fb[4] <= 0:
                        break
            if fb[4] > 0 and self.boss is not None and self._damage_boss(fb[0], fb[1], 2):
                fb[4] -= 1
            for cr in self.crates:
                if cr[2] > 0 and abs(cr[0] - fb[0]) <= 2.0 and abs(cr[1] - fb[1]) <= 1.0:
                    cr[2] = 0
            if fb[4] > 0:
                next_fb.append(fb)
            else:
                self._sparks(fb[0], fb[1], 10, (255, 240, 130), (255, 65, 25))
        self.fireballs = next_fb

        # Process Supply Crates [?]
        kept_crates = []
        for cr in self.crates:
            if abs(cr[0] - self.px) <= 2.2 and abs(cr[1] - self.py) <= 1.1:
                cr[2] = 0
            if cr[2] <= 0:
                self._break_crate(cr)
            else:
                kept_crates.append(cr)
        self.crates = kept_crates

        self.crate_cd -= dt
        if self.crate_cd <= 0 and len(self.crates) < 2:
            self.crates.append([random.uniform(6.0, self.w - 7.0), random.uniform(2.0, self.h - 1.8), 2])
            self.crate_cd = random.uniform(6.5, 9.5)

        # Collect Pickups ([U] Magnet Vacuum, [+] Medkit, [!] Overdrive)
        kept_pk = []
        for pk in self.pickups:
            pk[3] -= dt
            if pk[3] <= 0:
                continue
            if abs(pk[0] - self.px) <= 2.4 and abs(pk[1] - self.py) <= 1.2:
                if pk[2] == "U":
                    self.vacuum_t = 1.65
                    self.border_flash = 0.22
                    self.border_flash_col = 51
                    self._sparks(self.px, self.py, 14, (130, 255, 255), (255, 215, 75))
                    if not self.auto_mode:
                        self.sfx.play("boost")
                        self._popup(self.px + 2, max(1.2, self.py - 1.0), "MAGNET VACUUM!", (120, 250, 255))
                elif pk[2] == "+":
                    if self.hp < 3:
                        self.hp += 1
                        lbl = "HEAL +1 HP!"
                    else:
                        self.score += 200 * self.curse_mult
                        lbl = "FULL +200!"
                    self._sparks(self.px, self.py, 10, (125, 255, 165), (35, 175, 95))
                    if not self.auto_mode:
                        self.sfx.play("win")
                        self._popup(self.px + 2, max(1.2, self.py - 1.0), lbl, (120, 255, 165))
                else:
                    self.shock_charge = 1.0
                    self.curse_mult = min(5, self.curse_mult + 1)
                    self.curse_timer = 5.0
                    self.border_flash = 0.22
                    self.border_flash_col = 201
                    self._sparks(self.px, self.py, 12, (255, 125, 245), (175, 35, 225))
                    if not self.auto_mode:
                        self.sfx.play("boost")
                        self._popup(self.px + 2, max(1.2, self.py - 1.0), f"OVERDRIVE x{self.curse_mult}!", (255, 115, 245))
                continue
            kept_pk.append(pk)
        self.pickups = kept_pk

        # Process enemy deaths & movement (respecting Frost Nova chill!)
        curse_spd = 1.0 + 0.06 * (self.curse_mult - 1)
        alive_next = []
        for e in self.enemies:
            if e[2] <= 0:
                self._kill_enemy(e)
                continue
            e[6] = max(0.0, e[6] - dt)
            chill_mult = 0.45 if e[6] > 0 else 1.0
            dx = self.px - e[0]
            dy = self.py - e[1]
            d = math.hypot(dx * 0.5, dy) + 0.01
            spd = e[5] * chill_mult * curse_spd
            e[0] += (dx / d) * spd * dt * 0.75
            e[1] = max(1.2, min(self.h - 1.1, e[1] + (dy / d) * spd * dt * 0.45))
            alive_next.append(e)
        self.enemies = alive_next

        # Update Boss Titan + Telegraph Laser Ring!
        if self.boss is not None:
            b = self.boss
            if b["ring_tele"] > 0:
                b["ring_tele"] = max(0.0, b["ring_tele"] - dt)
                if b["ring_tele"] == 0:
                    b["ring_fire"] = 0.34
                    b["ring_r"] = b["ring_max_r"] * (0.72 if (b["l_hp"] <= 0 and b["r_hp"] <= 0) else 1.0)
                    self._shake(0.16, 1.0)
            elif b["ring_fire"] > 0:
                b["ring_fire"] = max(0.0, b["ring_fire"] - dt)
            else:
                dx = self.px - b["x"]
                dy = self.py - b["y"]
                d = math.hypot(dx * 0.5, dy) + 0.01
                b["x"] = max(6.0, min(float(self.w - 7), b["x"] + (dx / d) * b["spd"] * dt * 0.7))
                b["y"] = max(2.0, min(float(self.h - 2.0), b["y"] + (dy / d) * b["spd"] * dt * 0.42))
                b["ring_cd"] -= dt
                if b["ring_cd"] <= 0:
                    b["ring_tele"] = 0.90
                    b["ring_r"] = b["ring_max_r"] * (0.72 if (b["l_hp"] <= 0 and b["r_hp"] <= 0) else 1.0)
                    b["ring_cd"] = 3.6

        # Magnetize & collect XP gems (full-arena hyperspeed pull during Magnet Vacuum!)
        kept_g = []
        for g in self.gems:
            dx = self.px - g[0]
            dy = self.py - g[1]
            d = math.hypot(dx * 0.5, dy)
            mag_rad = 999.0 if self.vacuum_t > 0 else 8.0
            pull_x = 58.0 if self.vacuum_t > 0 else 25.0
            pull_y = 28.0 if self.vacuum_t > 0 else 13.0
            if d < mag_rad and d > 0.1:
                g[0] += (dx / d) * pull_x * dt
                g[1] += (dy / d) * pull_y * dt
            if abs(g[0] - self.px) <= 1.9 and abs(g[1] - self.py) <= 0.95:
                self._gain_xp(g[2])
                if not self.auto_mode:
                    self.sfx.play("coin")
            else:
                kept_g.append(g)
        self.gems = kept_g

        # Spawn waves scaled dynamically to arena size & Curse multiplier
        max_enemies = min(30, 14 + (self.h - 7) * 2)
        self.spawn_t -= dt
        if self.spawn_t <= 0 and len(self.enemies) < max_enemies:
            edge = random.choice(["l", "r", "t", "b"])
            if edge == "l":
                sx, sy = 1.0, random.uniform(1.4, self.h - 1.3)
            elif edge == "r":
                sx, sy = float(self.w - 2), random.uniform(1.4, self.h - 1.3)
            elif edge == "t":
                sx, sy = random.uniform(3.0, self.w - 4.0), 1.2
            else:
                sx, sy = random.uniform(3.0, self.w - 4.0), float(self.h - 1.2)

            if self.kills >= self.next_boss_kills and self.boss is None:
                self._spawn_boss()
            elif random.random() < 0.26:
                self.enemies.append([sx, sy, 3, 3, "brute", 4.6, 0.0])
            else:
                self.enemies.append([sx, sy, 1, 1, "swarmer", 7.4 + self.lvl * 0.35, 0.0])
            base_cd = max(0.24, 0.80 - self.lvl * 0.05 - (self.curse_mult - 1) * 0.05 - (self.h - 7) * 0.015)
            self.spawn_t = base_cd

        if not self.auto_mode and int(self.score) > self.best:
            self.best = int(self.score)

        # Contact & Boss Titan Laser Ring damage check
        if self.invuln_t <= 0:
            damaged = False
            for e in self.enemies:
                if abs(e[0] - self.px) <= 1.4 and abs(e[1] - self.py) <= 0.78:
                    damaged = True
                    break
            if not damaged and self.boss is not None:
                b = self.boss
                if abs(b["x"] - self.px) <= 3.0 and abs(b["y"] - self.py) <= 1.4:
                    damaged = True
                elif b["ring_fire"] > 0:
                    d_ring = math.hypot((self.px - b["x"]) * 0.5, self.py - b["y"])
                    if abs(d_ring - b["ring_r"] * 0.5) <= 1.2:
                        damaged = True
            if damaged:
                if self.auto_mode:
                    self._trigger_shockwave(False)
                    self.invuln_t = 0.8
                else:
                    self.hp -= 1
                    self.invuln_t = 1.05
                    self.hitstop_t = 0.048
                    self._shake(0.24, 1.3)
                    self.border_flash = 0.26
                    self.border_flash_col = 196
                    self._sparks(self.px, self.py, 14, (255, 230, 170), (245, 35, 75))
                    if self.hp <= 0:
                        self.best = max(self.best, int(self.score))
                        self.score = 0.0
                        self.kills = 0
                        self.next_boss_kills = 14
                        self.lvl = 1
                        self.xp = 0
                        self.xp_next = 5
                        self.hp = 3
                        self.curse_mult = 1
                        self.curse_timer = 0.0
                        self.boss = None
                        self.fireballs = []
                        self.crash_timer = 0.45
                        self.sfx.play("crash")
                        if download_done:
                            self.crashed_after_done = True
                        self.enemies = []
                        self.gems = []
                    else:
                        self.sfx.play("deflect")
                        self._popup(self.px + 2, max(1.2, self.py - 1.0), f"HP {self.hp}!", (255, 95, 110))

    def render(self, use_color):
        w, h = self.w, self.h
        curse_tint = (self.curse_mult - 1) * 3
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [
            [
                [8, 10, 19] if r == 0 else [_clamp(7 + curse_tint), _clamp(8 + r * 0.25), _clamp(15 + r * 0.75)]
                for _ in range(w)
            ]
            for r in range(h)
        ]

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

        # Subtle tactical arena floor markers on tall viewports (h >= 10)
        if use_color and h >= 10:
            mcol = (24 + curse_tint, 28, 48)
            for rr in range(3, h, 4):
                for cc in range(6, w, 12):
                    put(rr, cc, "┼", mcol, shake=False)

        pulse = 0.5 + 0.5 * math.sin(self.t * 10.0)

        # Expanding Frost Nova glacial ring!
        if self.frost_t > 0:
            fx, fy = self.frost_origin
            ff = self.frost_t / 0.45
            fcol = _lerp_rgb((45, 130, 220), (195, 250, 255), ff)
            for ang_i in range(28):
                a = (2.0 * math.pi * ang_i) / 28.0
                rc = int(round(fx + self.frost_r * math.cos(a)))
                rr = int(round(fy + (self.frost_r * 0.46) * math.sin(a)))
                if 1 <= rr < h and 0 <= rc < w:
                    put(rr, rc, "❄" if ang_i % 3 == 0 else "○", fcol)
                    add_glow(rr, rc, (85, 215, 255), 1, 2, 0.24 * ff)

        # Expanding Shockwave ring!
        if self.shock_t > 0:
            ox, oy = self.shock_origin
            sf = self.shock_t / 0.44
            scol = _lerp_rgb((110, 35, 165), (255, 185, 255), sf)
            for ang_i in range(30):
                a = (2.0 * math.pi * ang_i) / 30.0
                rc = int(round(ox + self.shock_r * math.cos(a)))
                rr = int(round(oy + (self.shock_r * 0.46) * math.sin(a)))
                if 1 <= rr < h and 0 <= rc < w:
                    put(rr, rc, "○" if sf > 0.5 else "·", scol)
                    add_glow(rr, rc, (245, 75, 235), 1, 2, 0.25 * sf)

        # Boss Titan Telegraph & Active Crimson Laser Ring!
        if self.boss is not None and (self.boss["ring_tele"] > 0 or self.boss["ring_fire"] > 0):
            b = self.boss
            firing = b["ring_fire"] > 0
            r_rad = b["ring_r"]
            steps = 36
            for ang_i in range(steps):
                if not firing and (ang_i + int(self.t * 16)) % 2 == 0:
                    continue
                a = (2.0 * math.pi * ang_i) / steps
                rc = int(round(b["x"] + r_rad * math.cos(a)))
                rr = int(round(b["y"] + (r_rad * 0.48) * math.sin(a)))
                if 1 <= rr < h and 0 <= rc < w:
                    if firing:
                        put(rr, rc, "◎" if ang_i % 2 == 0 else "✦", (255, 95, 115))
                        add_glow(rr, rc, (255, 40, 75), 1, 2, 0.36)
                    else:
                        put(rr, rc, "·", (235, 65, 95))

        # Destructible Supply Crates [?]
        for cx, cy, _hp in self.crates:
            cr, cc = int(round(cy)), int(round(cx))
            c_rgb = _lerp_rgb((255, 185, 55), (255, 245, 140), pulse)
            add_glow(cr, cc, (255, 195, 50), 1, 3, 0.28)
            put(cr, cc - 1, "[", c_rgb)
            put(cr, cc, "?", (255, 255, 225))
            put(cr, cc + 1, "]", c_rgb)

        # Crate Pickups: [U] Vacuum, [+] Medkit, [!] Overdrive
        for px, py, kind, _ttl in self.pickups:
            pr, pc = int(round(py)), int(round(px))
            rgb = (85, 245, 255) if kind == "U" else ((115, 255, 165) if kind == "+" else (255, 95, 245))
            add_glow(pr, pc, rgb, 1, 3, 0.36 + 0.12 * pulse)
            put(pr, pc - 1, "[", rgb)
            put(pr, pc, kind, (255, 255, 255))
            put(pr, pc + 1, "]", rgb)

        # XP Gems (glow electric cyan while vacuuming!)
        for gx, gy, val in self.gems:
            r, c = int(round(gy)), int(round(gx))
            rgb = (125, 250, 255) if self.vacuum_t > 0 else ((105, 255, 155) if val == 1 else (255, 225, 85))
            add_glow(r, c, rgb, 1, 2, 0.20)
            put(r, c, "◆" if val > 1 else "◇", rgb)

        # Bresenham Chain Lightning / Evolved Storm Arc!
        for pts, ttl, mttl, storm in self.arcs:
            af = ttl / max(0.01, mttl)
            col = _lerp_rgb((85, 225, 255) if storm else (45, 175, 255), (255, 255, 255), af)
            for idx, (lx, ly) in enumerate(pts):
                if 1 <= ly < h and 0 <= lx < w:
                    ch = ("╱", "━" if storm else "─", "╲")[idx % 3]
                    put(ly, lx, ch, col)
                    if idx % 2 == 0:
                        add_glow(ly, lx, (115, 245, 255) if storm else (75, 235, 255), 1, 2, 0.36 * af)

        # Piercing Fireballs!
        for fb in self.fireballs:
            fr, fc = int(round(fb[1])), int(round(fb[0]))
            add_glow(fr, fc, (255, 130, 35), 1, 3, 0.40)
            put(fr, fc, "◉", (255, 245, 145))
            tr_c = int(round(fb[0] - fb[2] * 0.08))
            tr_r = int(round(fb[1] - fb[3] * 0.08))
            if 1 <= tr_r < h and 0 <= tr_c < w:
                put(tr_r, tr_c, "✦", (255, 115, 35))

        # Enemies (tint glacial ice-blue while chilled by Frost Nova!)
        for ex, ey, hp, _mhp, kind, _, chill_t in self.enemies:
            r, c = int(round(ey)), int(round(ex))
            chilled = chill_t > 0
            if kind == "brute":
                add_glow(r, c, (95, 210, 255) if chilled else (255, 115, 45), 1, 2, 0.22)
                put(r, c, "▓" if hp > 1 else "▒", (145, 235, 255) if chilled else (255, 145, 55))
            else:
                put(r, c, "v" if pulse > 0.5 else "▾", (135, 225, 255) if chilled else (255, 75, 125))

        # Multi-Part Boss Titan (Core + Destructible Left/Right Turrets!)
        if self.boss is not None:
            b = self.boss
            br, bc = int(round(b["y"])), int(round(b["x"]))
            exposed = (b["l_hp"] <= 0 and b["r_hp"] <= 0)
            core_c = _lerp_rgb((255, 235, 95) if exposed else (255, 95, 105), (255, 255, 225), pulse)
            add_glow(br, bc, (255, 55, 75), 2, 6, 0.38 + 0.10 * pulse)
            if b["tall"]:
                for i, ch in enumerate("◢═╬═◣"):
                    put(br - 1, bc - 2 + i, ch, (255, 65, 95))
                for i, ch in enumerate("╠╬◉╬╣"):
                    put(br, bc - 2 + i, ch, core_c if ch == "◉" else (255, 125, 75))
                for i, ch in enumerate("◥═╬═◤"):
                    put(br + 1, bc - 2 + i, ch, (255, 65, 95))
                if b["l_hp"] > 0:
                    put(br, bc - 5, "◄", (255, 225, 95))
                    put(br, bc - 4, "╬", (255, 125, 55))
                    put(br, bc - 3, "═", (225, 65, 75))
                else:
                    put(br, bc - 3, "✕", (110, 42, 55))
                if b["r_hp"] > 0:
                    put(br, bc + 3, "═", (225, 65, 75))
                    put(br, bc + 4, "╬", (255, 125, 55))
                    put(br, bc + 5, "►", (255, 225, 95))
                else:
                    put(br, bc + 3, "✕", (110, 42, 55))
            else:
                for i, ch in enumerate("◢╬◉╬◣"):
                    put(br, bc - 2 + i, ch, core_c if i == 2 else (255, 55, 85))
                if b["l_hp"] > 0:
                    put(br, bc - 3, "◄", (255, 220, 95))
                if b["r_hp"] > 0:
                    put(br, bc + 3, "►", (255, 220, 95))

        # Orbiting Satellites / Evolved Plasma Blades
        blades = self.lvl >= 5
        num_orbs = min(6, 2 + (self.lvl // 2))
        for oi in range(num_orbs):
            ang = self.orbit_ang + (2.0 * math.pi * oi / num_orbs)
            oc = int(round(self.px + self.orb_rx * math.cos(ang)))
            orr = int(round(self.py + self.orb_ry * math.sin(ang)))
            if 1 <= orr < h and 0 <= oc < w:
                add_glow(orr, oc, (255, 165, 65) if blades else (65, 240, 255), 1, 2, 0.30)
                put(orr, oc, "❖" if blades else "◈", (255, 240, 145) if blades else (165, 255, 255))

        # Sparks
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            frac = 1.0 - ttl / max(0.01, mttl)
            put(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, frac))

        # Player @
        pr, pc = max(1, min(h - 1, int(round(self.py)))), int(round(self.px))
        if self.crash_timer > 0:
            add_glow(pr, pc, (255, 45, 75), 2, 4, 0.55)
            for i, ch in enumerate("✦✕✦"):
                put(pr, pc - 1 + i, ch, (255, 75, 95))
        else:
            p_rgb = (255, 255, 255) if (self.invuln_t <= 0 or int(self.t * 16) % 2 == 0) else (255, 95, 120)
            aura = (255, 115, 245) if self.curse_mult >= 3 else (85, 245, 255)
            add_glow(pr, pc, aura, 1, 3, 0.32)
            put(pr, pc, "@", p_rgb)

        # Popups
        for px, py, txt, ttl, rgb in self.popups:
            ri = max(1, min(h - 1, int(round(py))))
            ci = int(round(px))
            col = _lerp_rgb((35, 42, 65), rgb, min(1.0, ttl * 2.2))
            for i, ch in enumerate(txt):
                put(ri, ci + i, ch, col, shake=False)

        # Top HUD (HP, LVL, Shockwave, Curse/Overdrive mult / Titan HP, Kills/Score)
        hearts = ("♥" * self.hp) + ("·" * (3 - self.hp))
        shock_lbl = "SHOCK!" if self.shock_charge >= 0.99 else f"SHK {int(self.shock_charge * 100):2d}%"
        left_h = f"{hearts} LVL {self.lvl} · {shock_lbl}"
        for i, ch in enumerate(left_h):
            if i < 3:
                col = (255, 75, 105) if i < self.hp else (65, 45, 58)
            elif i < 10:
                col = (120, 255, 165)
            else:
                col = (255, 130, 245) if self.shock_charge >= 0.99 else (130, 155, 195)
            put(0, 1 + i, ch, col, shake=False)

        right_h = f"AUTO · {int(self.score):04d}" if self.auto_mode else f"K:{self.kills} · {int(self.score):05d}"
        rx = max(len(left_h) + 3, w - len(right_h) - 1)
        mx = len(left_h) + 3
        if self.boss is not None:
            b = self.boss
            l_ch = "◄" if b["l_hp"] > 0 else "·"
            r_ch = "►" if b["r_hp"] > 0 else "·"
            bf = int(round((b["c_hp"] / max(1, b["c_max"])) * 5))
            mid_h = f"TITAN {l_ch}{'█' * bf}{'░' * (5 - bf)}{r_ch}"
            if mx + len(mid_h) + 2 < rx:
                for i, ch in enumerate(mid_h):
                    put(0, mx + i, ch, (255, 95, 115) if i < 7 + bf else (95, 42, 58), shake=False)
        else:
            mid_h = f"CURSE x{self.curse_mult}" if self.curse_mult > 1 else (
                "STORM+ICE+FIRE" if self.lvl >= 4 else ("ICE+FIRE" if self.lvl >= 3 else ("FIRE" if self.lvl >= 2 else ""))
            )
            if mid_h and mx + len(mid_h) + 2 < rx:
                mcol = (255, 105, 245) if self.curse_mult >= 3 else ((255, 215, 85) if self.curse_mult > 1 else (120, 235, 255))
                for i, ch in enumerate(mid_h):
                    put(0, mx + i, ch, mcol, shake=False)

        for i, ch in enumerate(right_h):
            put(0, rx + i, ch, (255, 225, 95) if not self.auto_mode else (105, 205, 245), shake=False)

        rows = []
        for r in range(h):
            if not use_color:
                rows.append("".join(chars[r]))
                continue
            out, cur_fg, cur_bg = [], None, None
            for c in range(w):
                ch, fg = chars[r][c], fgs[r][c]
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

        # Bottom XP progress rail (glows violet-gold during Curse Overdrive!)
        xp_fill = max(0, min(w, int(round((self.xp / max(1, self.xp_next)) * w))))
        if not use_color:
            rows.append(("━" * xp_fill) + ("─" * (w - xp_fill)))
            return rows
        rail = []
        bar_rgb = (255, 115, 245) if self.curse_mult >= 3 else (95, 250, 160)
        bar_bg = (36, 14, 38) if self.curse_mult >= 3 else (14, 32, 24)
        if xp_fill > 0:
            rail.append(f"\x1b[38;2;{bar_rgb[0]};{bar_rgb[1]};{bar_rgb[2]};48;2;{bar_bg[0]};{bar_bg[1]};{bar_bg[2]}m{'━' * xp_fill}")
        if xp_fill < w:
            rail.append(f"\x1b[38;2;45;58;88;48;2;10;12;22m{'─' * (w - xp_fill)}")
        rail.append("\x1b[0m")
        rows.append("".join(rail))
        return rows
