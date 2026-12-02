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
    TITLE = "SPACE BLASTER"
    CONTROLS = "[←→↑↓] Полёт · [Space] Нова-лазер · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # dynamic 7..20 rows
        self.sfx = sfx
        self.min_ship_y = max(2.2, height * 0.34)
        self.ship_x = float(width // 2)
        self.ship_y = float(height - 1.3)
        self.ship_vx = 0.0
        self.ship_vy = 0.0
        self.fire_cd = 0.0
        self.missile_cd = 0.0
        self.nova_charge = 1.0
        self.nova_beam_t = 0.0
        self.nova_sweep_y = 0.0
        self.shield = True
        self.spread_t = 0.0
        self.missile_t = 0.0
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
        self.wave = 1
        self.best = 0
        self.t = 0.0
        self.spawn_t = 0.6
        self.next_boss_kills = 10

        # shots: [x, y, vx, vy]
        self.shots = []
        # missiles: [x, y, vx, vy, ttl]
        self.missiles = []
        # e_shots: [x, y, vx, vy]
        self.e_shots = []
        # powerups: [x, y, kind]  kind: "W" (spread) | "S" (shield) | "M" (homing missiles)
        self.powerups = []
        # enemies: [x, y, vx, vy, kind, hp, max_hp, shoot_cd, aux_t, state]
        # kind: "scout" | "vwing" | "diver" | "cruiser"
        # cruiser state: aux_t > 0 => charging laser; state == "beam" => firing beam (aux_t = dur)
        self.enemies = []
        # Multi-part Dreadnought Boss (None when inactive)
        self.boss = None
        self._spawn_initial_wave()

        # particles: [x, y, vx, vy, ch, ttl, max_ttl, rgb0, rgb1]
        self.particles = []
        self.popups = []
        # Multi-layer TrueColor starfield: (x, y, speed, ch, rgb, phase)
        star_cnt = max(16, min(68, (width * height) // 26))
        self.stars = [
            (
                random.uniform(0, width),
                random.uniform(1, height),
                random.choice([1.2, 2.4, 4.0]),
                random.choice(["·", "·", "∙", "✦"]),
                random.choice([(95, 130, 195), (175, 145, 210), (205, 185, 130), (110, 185, 210)]),
                random.uniform(0.0, 6.28),
            )
            for _ in range(star_cnt)
        ]

    def _spawn_initial_wave(self):
        if self.h >= 12:
            self._spawn_vwing(self.w * 0.5, 2.2)
            self.enemies.append([self.w * 0.22, 3.2, 9.0, 0.0, "diver", 2, 2, 1.3, 1.4, "patrol"])
        else:
            self.enemies = [
                [self.w * 0.28, 1.2, 8.0, 0.0, "scout", 1, 1, 1.4, 0.0, "patrol"],
                [self.w * 0.50, 1.2, -7.0, 0.0, "diver", 2, 2, 1.2, 1.6, "patrol"],
                [self.w * 0.72, 1.5, -8.0, 0.0, "scout", 1, 1, 1.6, 0.0, "patrol"],
            ]

    def _spawn_vwing(self, cx, cy):
        vx = random.choice([-11.0, 11.0])
        offsets = [(-8.0, -1.2), (-4.0, -0.6), (0.0, 0.0), (4.0, -0.6), (8.0, -1.2)] if self.w >= 68 else [(-5.0, -0.7), (0.0, 0.0), (5.0, -0.7)]
        for dx, dy in offsets:
            ex = max(4.0, min(float(self.w - 5), cx + dx))
            ey = max(1.1, min(float(self.h - 4), cy + dy))
            self.enemies.append([ex, ey, vx, 0.0, "vwing", 1, 1, random.uniform(1.0, 2.4), random.uniform(0.0, 6.28), "patrol"])

    def _spawn_boss(self):
        tall = self.h >= 11
        w_hp = 5 if tall else 3
        c_hp = 10 if tall else 6
        self.boss = {
            "x": self.w * 0.5,
            "y": 2.4 if tall else 1.5,
            "vx": 9.5,
            "l_hp": w_hp,
            "l_max": w_hp,
            "r_hp": w_hp,
            "r_max": w_hp,
            "c_hp": c_hp,
            "c_max": c_hp,
            "shoot_cd": 0.9,
            "beam_cd": 3.4,
            "beam_tele": 0.0,
            "beam_fire": 0.0,
            "tall": tall,
        }
        self._popup(self.w * 0.5 - 6, max(2.0, self.h * 0.4), "DREADNOUGHT!", (255, 95, 110))
        self.border_flash = 0.25
        self.border_flash_col = 196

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
            self.wave = 1
            self.next_boss_kills = 10
            self.crash_timer = 0.0

    def on_key(self, action):
        self._take_control()
        if self.crash_timer > 0:
            return
        if action == "left":
            self.ship_vx = -46.0
        elif action == "right":
            self.ship_vx = 46.0
        elif action == "jump":
            self.ship_vy = -18.0
        elif action == "down":
            self.ship_vy = 18.0
        elif action in ("action", "slow"):
            if self.nova_charge >= 0.99:
                self._trigger_nova(from_user=True)
            else:
                self._fire_player(from_user=True)

    def _trigger_nova(self, from_user=False):
        self.nova_charge = 0.0
        self.nova_beam_t = 0.42
        self.nova_sweep_y = self.ship_y
        self.hitstop_t = 0.048
        self._shake(0.34, 1.4)
        self.border_flash = 0.28
        self.border_flash_col = 226
        # Screen-wide plasma flare clears ALL enemy projectiles immediately!
        self.e_shots = []
        for e in self.enemies:
            if e[4] == "cruiser":
                e[9] = "patrol"
                e[8] = 0.0
        if from_user:
            self.sfx.play("boost")
            self._popup(self.ship_x + 3, max(1.5, self.ship_y - 1.5), "NOVA BEAM!", (255, 245, 130))

    def _fire_player(self, from_user=False):
        sy = max(1.0, self.ship_y - 0.8)
        self.shots.append([self.ship_x, sy, 0.0, -22.0])
        if self.spread_t > 0:
            self.shots.append([self.ship_x - 1.3, sy, -9.0, -20.5])
            self.shots.append([self.ship_x + 1.3, sy, 9.0, -20.5])
        if from_user:
            self.sfx.play("laser")

    def _fire_missiles(self):
        sy = max(1.0, self.ship_y - 0.6)
        self.missiles.append([self.ship_x - 2.0, sy, -6.0, -13.0, 2.4])
        self.missiles.append([self.ship_x + 2.0, sy, 6.0, -13.0, 2.4])

    def _maybe_drop_powerup(self, x, y, guaranteed=False):
        if guaranteed or (self.kills % 5 == 0):
            if not self.shield:
                kind = "S"
            else:
                kind = random.choice(["W", "M", "M" if self.missile_t <= 0 else "W"])
            self.powerups.append([x, y, kind])

    def _damage_boss_part(self, bx, by, dmg, from_nova=False):
        b = self.boss
        if b is None:
            return False
        w_off = 5.0 if b["tall"] else 3.8
        # Left Wing Turret
        if b["l_hp"] > 0 and abs(bx - (b["x"] - w_off)) <= 2.4 and abs(by - (b["y"] + 0.5)) <= 1.6:
            b["l_hp"] = max(0, b["l_hp"] - dmg)
            self._sparks(bx, by, 6, (255, 215, 95), (255, 65, 45))
            if b["l_hp"] <= 0:
                self.score += 150
                self.hitstop_t = 0.042
                self._shake(0.22, 1.2)
                self._sparks(b["x"] - w_off, b["y"] + 0.5, 18, (255, 245, 160), (255, 45, 55))
                if not self.auto_mode:
                    self.sfx.play("coin")
                    self._popup(b["x"] - w_off, max(1.5, b["y"]), "WING DOWN +150!", (255, 225, 95))
                self._maybe_drop_powerup(b["x"] - w_off, b["y"] + 0.8, guaranteed=True)
            return True
        # Right Wing Turret
        if b["r_hp"] > 0 and abs(bx - (b["x"] + w_off)) <= 2.4 and abs(by - (b["y"] + 0.5)) <= 1.6:
            b["r_hp"] = max(0, b["r_hp"] - dmg)
            self._sparks(bx, by, 6, (255, 215, 95), (255, 65, 45))
            if b["r_hp"] <= 0:
                self.score += 150
                self.hitstop_t = 0.042
                self._shake(0.22, 1.2)
                self._sparks(b["x"] + w_off, b["y"] + 0.5, 18, (255, 245, 160), (255, 45, 55))
                if not self.auto_mode:
                    self.sfx.play("coin")
                    self._popup(b["x"] + w_off - 4, max(1.5, b["y"]), "WING DOWN +150!", (255, 225, 95))
                self._maybe_drop_powerup(b["x"] + w_off, b["y"] + 0.8, guaranteed=True)
            return True
        # Central Core (takes 2x damage if both wings are destroyed!)
        if abs(bx - b["x"]) <= 3.0 and abs(by - b["y"]) <= 1.8:
            exposed = (b["l_hp"] <= 0 and b["r_hp"] <= 0)
            b["c_hp"] = max(0, b["c_hp"] - (dmg * (2 if exposed and not from_nova else 1)))
            self._sparks(bx, by, 6, (195, 255, 255), (255, 85, 65))
            if b["c_hp"] <= 0:
                self.kills += 1
                self.wave += 1
                self.next_boss_kills = self.kills + 12
                self.score += 400
                self.hitstop_t = 0.060
                self._shake(0.32, 1.6)
                self.border_flash = 0.28
                self.border_flash_col = 226
                self._sparks(b["x"], b["y"], 28, (255, 255, 220), (255, 55, 45))
                if not self.auto_mode:
                    self.best = max(self.best, int(self.score))
                    self.sfx.play("win")
                    self._popup(b["x"] - 4, max(1.5, b["y"]), "DREADNOUGHT +400!", (255, 240, 110))
                self._maybe_drop_powerup(b["x"], b["y"] + 0.6, guaranteed=True)
                self.boss = None
            return True
        return False

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.nova_beam_t = max(0.0, self.nova_beam_t - dt)
        self.spread_t = max(0.0, self.spread_t - dt)
        self.missile_t = max(0.0, self.missile_t - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0:
            self.shake_mag = 0.0

        if self.hitstop_t > 0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        self.nova_charge = min(1.0, self.nova_charge + dt * 0.24)
        if self.nova_beam_t > 0:
            self.nova_sweep_y = max(1.0, self.nova_sweep_y - dt * (self.h * 2.8))

        self.stars = [
            (sx, 1.0 + ((sy - 1.0 + dt * spd) % max(1.0, self.h - 1.0)), spd, ch, rgb, ph)
            for sx, sy, spd, ch, rgb, ph in self.stars
        ]
        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] < self.w and 1 <= p[1] < self.h
        ]
        self.popups = [
            [p[0], p[1] - dt * 1.4, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]

        if self.crash_timer > 0:
            return

        # Smart 2D Autopilot (dodges lasers + bullets in 2D, chases powerups & boss turrets!)
        if self.auto_mode:
            # Avoid active/charging cruiser lasers or boss beam!
            beam_x = None
            for e in self.enemies:
                if e[4] == "cruiser" and e[9] in ("charge", "beam") and abs(e[0] - self.ship_x) < 4.5:
                    beam_x = e[0]
                    break
            if beam_x is None and self.boss and (self.boss["beam_tele"] > 0 or self.boss["beam_fire"] > 0):
                if abs(self.boss["x"] - self.ship_x) < 5.0:
                    beam_x = self.boss["x"]

            danger = [es for es in self.e_shots if 0.0 < self.ship_y - es[1] < 4.5 and abs(es[0] - self.ship_x) < 4.2]
            if beam_x is not None:
                self.ship_vx = 38.0 if beam_x <= self.ship_x else -38.0
            elif danger:
                self.ship_vx = 36.0 if danger[0][0] < self.ship_x else -36.0
                self.ship_vy = 10.0 if self.ship_y < self.h - 2.0 else -10.0
            elif self.powerups:
                pu = self.powerups[0]
                self.ship_vx = max(-30.0, min(30.0, (pu[0] - self.ship_x) * 4.5))
                self.ship_vy = max(-14.0, min(14.0, (pu[1] - self.ship_y) * 4.0))
            elif self.boss is not None:
                tx = self.boss["x"] - 5.0 if self.boss["l_hp"] > 0 else (self.boss["x"] + 5.0 if self.boss["r_hp"] > 0 else self.boss["x"])
                self.ship_vx = max(-28.0, min(28.0, (tx - self.ship_x) * 4.0))
                target_y = max(self.min_ship_y + 1.5, self.h - 2.2)
                self.ship_vy = max(-10.0, min(10.0, (target_y - self.ship_y) * 3.0))
            elif self.enemies:
                target = min(self.enemies, key=lambda e: abs(e[0] - self.ship_x))
                self.ship_vx = max(-28.0, min(28.0, (target[0] - self.ship_x) * 4.2))
                desired_y = max(self.min_ship_y + 1.0, self.h - (2.6 if self.h >= 12 else 1.3))
                self.ship_vy = max(-10.0, min(10.0, (desired_y - self.ship_y) * 2.5))
            if self.nova_charge >= 0.99 and (self.boss is not None or len(self.enemies) >= 4):
                self._trigger_nova(False)

        self.ship_x = max(3.0, min(float(self.w - 4), self.ship_x + self.ship_vx * dt))
        self.ship_y = max(self.min_ship_y, min(float(self.h - 1.2), self.ship_y + self.ship_vy * dt))
        self.ship_vx *= 0.80
        self.ship_vy *= 0.78

        # Auto-fire plasma cannon & homing missiles
        self.fire_cd -= dt
        if self.fire_cd <= 0:
            self._fire_player(from_user=False)
            self.fire_cd = 0.20

        if self.missile_t > 0:
            self.missile_cd -= dt
            if self.missile_cd <= 0:
                self._fire_missiles()
                self.missile_cd = 0.42

        # Nova beam vaporizes enemies in column + sweeps screen!
        if self.nova_beam_t > 0:
            for e in self.enemies:
                if e[5] > 0 and (abs(e[0] - self.ship_x) <= 4.5 or abs(e[1] - self.nova_sweep_y) <= 1.2):
                    e[5] = 0
                    self.kills += 1
                    self.score += 85
                    self._sparks(e[0], e[1], 12, (255, 255, 210), (255, 110, 35))
            if self.boss is not None and abs(self.boss["x"] - self.ship_x) <= 7.0 and int(self.nova_beam_t * 20) % 4 == 0:
                self._damage_boss_part(self.ship_x, self.boss["y"] + 0.4, 1, from_nova=True)
            self.e_shots = []

        # Advance player shots
        self.shots = [
            [s[0] + s[2] * dt, s[1] + s[3] * dt, s[2], s[3]]
            for s in self.shots if 0 <= s[0] < self.w and s[1] >= 1.0
        ]

        # Advance Homing Missiles [x, y, vx, vy, ttl]
        next_m = []
        for m in self.missiles:
            m[4] -= dt
            if m[4] <= 0:
                continue
            # Acquire nearest target (enemy or live Dreadnought part)
            tx, ty = None, None
            best_d = 999.0
            for e in self.enemies:
                if e[5] > 0:
                    d = math.hypot((e[0] - m[0]) * 0.6, e[1] - m[1])
                    if d < best_d:
                        best_d, tx, ty = d, e[0], e[1]
            if self.boss is not None:
                b = self.boss
                w_off = 5.0 if b["tall"] else 3.8
                pts = [(b["x"], b["y"])]
                if b["l_hp"] > 0:
                    pts.append((b["x"] - w_off, b["y"] + 0.5))
                if b["r_hp"] > 0:
                    pts.append((b["x"] + w_off, b["y"] + 0.5))
                for px_t, py_t in pts:
                    d = math.hypot((px_t - m[0]) * 0.6, py_t - m[1])
                    if d < best_d:
                        best_d, tx, ty = d, px_t, py_t
            if tx is not None:
                dx, dy = tx - m[0], ty - m[1]
                dn = max(0.5, math.hypot(dx, dy))
                m[2] += (dx / dn) * 65.0 * dt
                m[3] += (dy / dn) * 42.0 * dt
                spd = math.hypot(m[2], m[3])
                if spd > 24.0:
                    m[2] = (m[2] / spd) * 24.0
                    m[3] = (m[3] / spd) * 24.0
            m[0] += m[2] * dt
            m[1] += m[3] * dt
            if not (0 <= m[0] < self.w and 1.0 <= m[1] < self.h):
                continue
            # Missile hit check
            m_hit = False
            if self.boss is not None and self._damage_boss_part(m[0], m[1], 2):
                m_hit = True
            if not m_hit:
                for e in self.enemies:
                    if e[5] > 0 and abs(m[0] - e[0]) <= 2.4 and abs(m[1] - e[1]) <= 1.2:
                        e[5] -= 2
                        m_hit = True
                        self._sparks(m[0], m[1], 8, (255, 165, 255), (95, 225, 255))
                        break
            if not m_hit:
                next_m.append(m)
        self.missiles = next_m

        # Advance enemy shots
        self.e_shots = [
            [s[0] + s[2] * dt, s[1] + s[3] * dt, s[2], s[3]]
            for s in self.e_shots if 0 <= s[0] < self.w and s[1] < self.h
        ]

        # Powerups [W] / [S] / [M]
        kept_pu = []
        for pu in self.powerups:
            pu[1] += dt * (4.2 if self.h >= 12 else 3.4)
            if pu[1] >= self.h:
                continue
            if abs(pu[0] - self.ship_x) <= 3.2 and abs(pu[1] - self.ship_y) <= 1.4:
                if pu[2] == "W":
                    self.spread_t = 7.0
                    self._popup(self.ship_x, max(1.5, self.ship_y - 1.0), "TRIPLE SPREAD!", (255, 230, 85))
                elif pu[2] == "M":
                    self.missile_t = 7.5
                    self._popup(self.ship_x, max(1.5, self.ship_y - 1.0), "HOMING MISSILES!", (255, 115, 245))
                else:
                    self.shield = True
                    self._popup(self.ship_x, max(1.5, self.ship_y - 1.0), "SHIELD+", (95, 245, 255))
                self._sparks(self.ship_x, self.ship_y, 9, (255, 245, 150), (75, 225, 255))
                if not self.auto_mode:
                    self.sfx.play("boost")
                continue
            kept_pu.append(pu)
        self.powerups = kept_pu

        # Update Enemies (V-wings, Swooping Dive-Bombers, Laser-Charging Cruisers!)
        for e in self.enemies:
            kind = e[4]
            if kind == "vwing":
                e[8] += dt * 3.0
                e[0] += e[2] * dt
                e[1] = max(1.2, min(self.h - 4.0, e[1] + math.sin(e[8]) * 1.4 * dt))
                if e[0] < 4 or e[0] > self.w - 5:
                    e[2] = -e[2]
                    e[1] = min(float(self.h - 3.5), e[1] + 0.6)
            elif kind == "diver":
                if e[9] == "patrol":
                    e[0] += e[2] * dt
                    if e[0] < 4 or e[0] > self.w - 5:
                        e[2] = -e[2]
                    e[8] -= dt
                    if e[8] <= 0 and self.h >= 9:
                        e[9] = "dive"
                        e[2] = max(-18.0, min(18.0, (self.ship_x - e[0]) * 0.9))
                        e[3] = 8.5 if self.h >= 12 else 5.5
                elif e[9] == "dive":
                    e[0] = max(3.0, min(float(self.w - 4), e[0] + e[2] * dt))
                    e[1] += e[3] * dt
                    if e[1] >= self.h - 2.6:
                        e[9] = "pullup"
                        e[3] = -7.5
                        self.e_shots.append([e[0] - 1.0, e[1] + 0.4, -3.0, 8.0])
                        self.e_shots.append([e[0] + 1.0, e[1] + 0.4, 3.0, 8.0])
                else:
                    e[0] = max(3.0, min(float(self.w - 4), e[0] + e[2] * 0.5 * dt))
                    e[1] += e[3] * dt
                    if e[1] <= 2.0:
                        e[1] = 2.0
                        e[3] = 0.0
                        e[2] = random.choice([-10.0, 10.0])
                        e[8] = random.uniform(1.8, 3.2)
                        e[9] = "patrol"
            elif kind == "cruiser":
                if e[9] == "patrol":
                    e[0] += e[2] * dt
                    if e[0] < 6 or e[0] > self.w - 7:
                        e[2] = -e[2]
                    e[7] -= dt
                    if e[7] <= 0:
                        e[9] = "charge"
                        e[8] = 0.95
                elif e[9] == "charge":
                    e[8] -= dt
                    if e[8] <= 0:
                        e[9] = "beam"
                        e[8] = 0.55
                else:
                    e[8] -= dt
                    if e[8] <= 0:
                        e[9] = "patrol"
                        e[7] = random.uniform(2.2, 3.4)
                continue
            else:
                e[0] += e[2] * dt
                if e[0] < 4 or e[0] > self.w - 5:
                    e[2] = -e[2]
                    e[1] = min(float(self.h - 2.8), e[1] + 0.55)

            e[7] -= dt
            if e[7] <= 0:
                self.e_shots.append([e[0], e[1] + 0.6, 0.0, 8.8])
                e[7] = random.uniform(1.2, 2.3)

        # Update Multi-Part Dreadnought Boss
        if self.boss is not None:
            b = self.boss
            margin = 9.0 if b["tall"] else 7.0
            if b["beam_fire"] <= 0:
                b["x"] += b["vx"] * dt
                if b["x"] < margin or b["x"] > self.w - margin:
                    b["vx"] = -b["vx"]
                    b["x"] = max(margin, min(float(self.w - margin), b["x"]))
            b["shoot_cd"] -= dt
            w_off = 5.0 if b["tall"] else 3.8
            if b["shoot_cd"] <= 0:
                if b["l_hp"] > 0:
                    self.e_shots.append([b["x"] - w_off, b["y"] + 1.2, -2.5, 9.0])
                if b["r_hp"] > 0:
                    self.e_shots.append([b["x"] + w_off, b["y"] + 1.2, 2.5, 9.0])
                if b["l_hp"] <= 0 and b["r_hp"] <= 0:
                    self.e_shots.append([b["x"] - 1.5, b["y"] + 1.2, -4.0, 9.5])
                    self.e_shots.append([b["x"], b["y"] + 1.2, 0.0, 10.0])
                    self.e_shots.append([b["x"] + 1.5, b["y"] + 1.2, 4.0, 9.5])
                b["shoot_cd"] = 0.95
            if b["beam_tele"] > 0:
                b["beam_tele"] = max(0.0, b["beam_tele"] - dt)
                if b["beam_tele"] == 0:
                    b["beam_fire"] = 0.55
            elif b["beam_fire"] > 0:
                b["beam_fire"] = max(0.0, b["beam_fire"] - dt)
            else:
                b["beam_cd"] -= dt
                if b["beam_cd"] <= 0:
                    b["beam_tele"] = 0.90
                    b["beam_cd"] = 3.8

        # Bullet -> Enemy & Boss collisions
        rem_shots = []
        for s in self.shots:
            hit_any = False
            if self.boss is not None and self._damage_boss_part(s[0], s[1], 1):
                hit_any = True
            if not hit_any:
                for e in self.enemies:
                    rad = 2.6 if e[4] == "cruiser" else 1.9
                    if e[5] > 0 and abs(s[0] - e[0]) <= rad and abs(s[1] - e[1]) <= 1.0:
                        e[5] -= 1
                        hit_any = True
                        self._sparks(s[0], s[1], 5, (190, 255, 255), (45, 170, 255))
                        break
            if not hit_any:
                rem_shots.append(s)
        self.shots = rem_shots

        # Process Enemy Deaths
        alive_e = []
        for e in self.enemies:
            if e[5] <= 0:
                self.kills += 1
                pts = 110 if e[4] == "cruiser" else (65 if e[4] == "diver" else 35)
                self.score += pts
                self._shake(0.09, 0.7)
                self._sparks(e[0], e[1], 10, (255, 235, 140), (245, 65, 35))
                if not self.auto_mode:
                    self.best = max(self.best, int(self.score))
                    self.sfx.play("coin")
                    self._popup(e[0], max(1.2, e[1]), f"+{pts}", (255, 240, 110))
                self._maybe_drop_powerup(e[0], e[1], guaranteed=(e[4] == "cruiser"))
            else:
                alive_e.append(e)
        self.enemies = alive_e

        # Spawn Deep Multi-Wave Formations & Dreadnought Bosses
        self.spawn_t -= dt
        max_e = 11 if self.h >= 12 else 7
        if self.spawn_t <= 0 and self.boss is None and len(self.enemies) < max_e:
            if self.kills >= self.next_boss_kills:
                self._spawn_boss()
            else:
                roll = random.random()
                if roll < 0.30 and len(self.enemies) <= max_e - 4:
                    self._spawn_vwing(random.uniform(14, self.w - 15), 2.3 if self.h >= 12 else 1.4)
                elif roll < 0.56 and not any(e[4] == "cruiser" for e in self.enemies):
                    self.enemies.append([random.uniform(10, self.w - 11), 2.0 if self.h >= 12 else 1.3, random.choice([-8.5, 8.5]), 0.0, "cruiser", 4, 4, 1.3, 0.0, "patrol"])
                elif roll < 0.80:
                    self.enemies.append([random.uniform(8, self.w - 9), 1.8 if self.h >= 12 else 1.2, random.choice([-11.0, 11.0]), 0.0, "diver", 2, 2, 1.1, random.uniform(0.9, 1.8), "patrol"])
                else:
                    self.enemies.append([random.uniform(6, self.w - 7), 1.3, random.choice([-12.0, 12.0]), 0.0, "scout", 1, 1, random.uniform(0.9, 1.8), 0.0, "patrol"])
            self.spawn_t = random.uniform(0.80, 1.45)

        if not self.auto_mode and int(self.score) > self.best:
            self.best = int(self.score)

        # Player hazard check (enemy shots, dive-bombers, cruiser/boss laser beams!)
        hit = False
        for es in self.e_shots:
            if abs(es[0] - self.ship_x) <= 2.1 and abs(es[1] - self.ship_y) <= 0.95:
                hit = True
                break
        if not hit:
            for e in self.enemies:
                if abs(e[0] - self.ship_x) <= 2.2 and abs(e[1] - self.ship_y) <= 1.0:
                    hit = True
                    break
                if e[4] == "cruiser" and e[9] == "beam" and abs(e[0] - self.ship_x) <= 2.3 and self.ship_y > e[1]:
                    hit = True
                    break
        if not hit and self.boss is not None and self.boss["beam_fire"] > 0:
            if abs(self.boss["x"] - self.ship_x) <= 2.8 and self.ship_y > self.boss["y"]:
                hit = True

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
                self._sparks(self.ship_x, self.ship_y, 12, (190, 255, 255), (35, 165, 255))
                self._popup(self.ship_x, max(1.5, self.ship_y - 1.2), "SHIELD!", (115, 245, 255))
            else:
                self.best = max(self.best, int(self.score))
                self.score = 0.0
                self.kills = 0
                self.wave = 1
                self.next_boss_kills = 10
                self.shield = True
                self.spread_t = 0.0
                self.missile_t = 0.0
                self.boss = None
                self.crash_timer = 0.42
                self.hitstop_t = 0.055
                self._shake(0.28, 1.5)
                self.border_flash = 0.28
                self.border_flash_col = 196
                self.sfx.play("crash")
                if download_done:
                    self.crashed_after_done = True
                self.e_shots = []
                self._sparks(self.ship_x, self.ship_y, 18, (255, 245, 195), (245, 35, 65))

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [[[_clamp(6 + r * 0.2), _clamp(8 + r * 0.25), _clamp(16 + r * 0.85)] for _ in range(w)] for r in range(h)]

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

        # Subtle deep-space nebula glow bands on tall screens
        if use_color and h >= 12:
            add_glow(h // 3, int(w * 0.25), (34, 14, 56), h // 3, w // 4, 0.35)
            add_glow(int(h * 0.65), int(w * 0.78), (12, 34, 54), h // 3, w // 4, 0.32)

        # Multi-layer twinkling TrueColor starfield
        for sx, sy, _, ch, rgb, ph in self.stars:
            tw = 0.52 + 0.48 * math.sin(self.t * 4.2 + ph)
            put(int(sy), int(sx), ch, (_clamp(rgb[0] * tw), _clamp(rgb[1] * tw), _clamp(rgb[2] * tw)), shake=False)

        pulse_f = 0.5 + 0.5 * math.sin(self.t * 10.0)

        # Blazing Screen-Wide NOVA BEAM + horizontal shockwave flare!
        if self.nova_beam_t > 0:
            cx = int(round(self.ship_x))
            cy = int(round(self.ship_y))
            bf = self.nova_beam_t / 0.42
            for r in range(1, max(2, cy)):
                add_glow(r, cx, (255, 225, 95), 1, 8, 0.55 * bf)
                put(r, cx - 2, "│", (255, 135, 45))
                put(r, cx - 1, "┃", (255, 215, 75))
                put(r, cx, "█", (255, 255, 235))
                put(r, cx + 1, "┃", (255, 215, 75))
                put(r, cx + 2, "│", (255, 135, 45))
            sw_r = max(1, min(h - 1, int(round(self.nova_sweep_y))))
            for cc in range(0, w, 2):
                put(sw_r, cc, "═", (255, 240, 140))
                if cc + 1 < w:
                    put(sw_r, cc + 1, "━", (255, 175, 65))

        # Cruiser & Boss Laser Telegraphs & Active Vertical Plasma Beams!
        for e in self.enemies:
            if e[4] == "cruiser" and e[9] in ("charge", "beam"):
                ec, er = int(round(e[0])), int(round(e[1]))
                if e[9] == "charge":
                    for rr in range(er + 1, h):
                        put(rr, ec, "┆" if (rr + int(self.t * 18)) % 2 == 0 else "·", (255, 65, 95))
                    put(max(1, er - 1), ec, "!", (255, 240, 90))
                else:
                    for rr in range(er + 1, h):
                        add_glow(rr, ec, (255, 45, 85), 1, 4, 0.44)
                        put(rr, ec - 1, "┃", (255, 75, 110))
                        put(rr, ec, "█", (255, 235, 220))
                        put(rr, ec + 1, "┃", (255, 75, 110))

        if self.boss is not None:
            b = self.boss
            bc, br = int(round(b["x"])), int(round(b["y"]))
            if b["beam_tele"] > 0:
                for rr in range(br + 2, h):
                    put(rr, bc, "│" if (rr + int(self.t * 20)) % 2 == 0 else "·", (255, 85, 110))
            elif b["beam_fire"] > 0:
                for rr in range(br + 2, h):
                    add_glow(rr, bc, (255, 50, 95), 1, 5, 0.48)
                    put(rr, bc - 2, "│", (255, 65, 95))
                    put(rr, bc - 1, "┃", (255, 125, 145))
                    put(rr, bc, "█", (255, 245, 235))
                    put(rr, bc + 1, "┃", (255, 125, 145))
                    put(rr, bc + 2, "│", (255, 65, 95))

        # Collectible powerups [W] / [S] / [M]
        for px, py, kind in self.powerups:
            r, c = int(round(py)), int(round(px))
            rgb = (255, 220, 70) if kind == "W" else ((255, 105, 245) if kind == "M" else (75, 240, 255))
            add_glow(r, c, rgb, 1, 3, 0.35 + 0.12 * pulse_f)
            put(r, c - 1, "[", rgb)
            put(r, c, kind, (255, 255, 255))
            put(r, c + 1, "]", rgb)

        # Player plasma bolts & Homing Missiles
        for sx, sy, _, _ in self.shots:
            sr, sc = int(round(sy)), int(round(sx))
            bolt_c = (255, 235, 110) if self.spread_t > 0 else (95, 245, 255)
            add_glow(sr, sc, bolt_c, 1, 2, 0.16)
            put(sr, sc, "┃" if self.spread_t > 0 else "│", bolt_c)

        for mx, my, _, _, _ in self.missiles:
            mr, mc = int(round(my)), int(round(mx))
            add_glow(mr, mc, (255, 95, 240), 1, 2, 0.28)
            put(mr, mc, "▲", (255, 225, 255))
            if mr + 1 < h:
                put(mr + 1, mc, "·", (255, 110, 230))

        # Enemy crimson plasma drops
        for ex, ey, _, _ in self.e_shots:
            er, ec = int(round(ey)), int(round(ex))
            add_glow(er, ec, (255, 50, 75), 1, 2, 0.24)
            put(er, ec, "▾", (255, 95, 95))

        # Multi-Wave Enemies (V-wings, Dive-Bombers, Laser Cruisers!)
        for ex, ey, _, _, kind, hp, _mhp, _, _, state in self.enemies:
            r, c = int(round(ey)), int(round(ex))
            if kind == "cruiser":
                add_glow(r, c, (255, 65, 95) if state != "patrol" else (255, 130, 55), 2, 5, 0.28)
                cc_core = _lerp_rgb((255, 95, 95), (255, 250, 180), pulse_f) if state != "patrol" else (255, 235, 130)
                for i, ch in enumerate("╔═◈═╗"):
                    put(r, c - 2 + i, ch, cc_core if i == 2 else (255, 135, 65))
            elif kind == "diver":
                add_glow(r, c, (255, 115, 45), 1, 3, 0.24)
                dc = (255, 75, 75) if state == "dive" else (255, 175, 55)
                for i, ch in enumerate("◥▼◤" if state == "dive" else "╔╬╗"):
                    put(r, c - 1 + i, ch, (255, 245, 155) if i == 1 else dc)
            elif kind == "vwing":
                add_glow(r, c, (125, 95, 255), 1, 3, 0.20)
                for i, ch in enumerate("╲◈╱"):
                    put(r, c - 1 + i, ch, (205, 155, 255) if i != 1 else (120, 245, 255))
            else:
                add_glow(r, c, (245, 55, 215), 1, 3, 0.20)
                for i, ch in enumerate("▼◈▼"):
                    put(r, c - 1 + i, ch, (255, 95, 235) if i != 1 else (255, 220, 255))

        # Multi-Part Dreadnought Boss (destructible Left/Right Wing Turrets + Exposed Core!)
        if self.boss is not None:
            b = self.boss
            bc, br = int(round(b["x"])), int(round(b["y"]))
            exposed = (b["l_hp"] <= 0 and b["r_hp"] <= 0)
            core_c = _lerp_rgb((255, 225, 75) if exposed else (255, 110, 65), (255, 255, 225), pulse_f)
            add_glow(br, bc, (255, 65, 55), 2, 8, 0.34 + 0.12 * pulse_f)
            if b["tall"]:
                # Row br-1: upper armored hull
                for i, ch in enumerate("◢══╬══◣"):
                    put(br - 1, bc - 3 + i, ch, (235, 55, 85) if i in (0, 6) else (255, 135, 65))
                # Row br: core bridge + wing struts
                for i, ch in enumerate("╠═╬◉╬═╣"):
                    put(br, bc - 3 + i, ch, core_c if ch == "◉" else (255, 155, 75))
                # Row br+1: core cannon
                put(br + 1, bc - 1, "◥", (245, 75, 85))
                put(br + 1, bc, "▼", core_c)
                put(br + 1, bc + 1, "◤", (245, 75, 85))
                # Destructible Left Wing Turret
                if b["l_hp"] > 0:
                    lw_c = (255, 175, 65) if b["l_hp"] > 2 else (255, 65, 85)
                    for i, ch in enumerate("◢═╬"):
                        put(br, bc - 6 + i, ch, lw_c)
                    put(br + 1, bc - 5, "▼", (255, 235, 115))
                else:
                    put(br, bc - 4, "✕", (115, 45, 58))
                # Destructible Right Wing Turret
                if b["r_hp"] > 0:
                    rw_c = (255, 175, 65) if b["r_hp"] > 2 else (255, 65, 85)
                    for i, ch in enumerate("╬═◣"):
                        put(br, bc + 4 + i, ch, rw_c)
                    put(br + 1, bc + 5, "▼", (255, 235, 115))
                else:
                    put(br, bc + 4, "✕", (115, 45, 58))
            else:
                # Compact multi-part Dreadnought for h=7..10
                for i, ch in enumerate("╠╬◉╬╣"):
                    put(br, bc - 2 + i, ch, core_c if ch == "◉" else (255, 145, 65))
                if b["l_hp"] > 0:
                    put(br, bc - 4, "◢", (255, 75, 85))
                    put(br, bc - 3, "═", (255, 165, 65))
                if b["r_hp"] > 0:
                    put(br, bc + 3, "═", (255, 165, 65))
                    put(br, bc + 4, "◣", (255, 75, 85))

        # RGB-fading shockwave particles
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            frac = 1.0 - ttl / max(0.01, mttl)
            col = _lerp_rgb(rgb0, rgb1, frac)
            pr, pc = int(round(py)), int(round(px))
            put(pr, pc, ch, col)
            if ttl > mttl * 0.45:
                add_glow(pr, pc, rgb0, 1, 2, 0.24 * (1.0 - frac))

        # Sleek 2D Starfighter with pulsing Shield Aura & Thruster Flame!
        cx = int(round(self.ship_x))
        cy = max(1, min(h - 1, int(round(self.ship_y))))
        if self.crash_timer > 0:
            add_glow(cy, cx, (255, 55, 75), 2, 5, 0.55)
            for i, ch in enumerate("✦✕✦"):
                put(cy, cx - 1 + i, ch, (255, 240, 190) if i == 1 else (255, 55, 85))
        else:
            ship_glow = (85, 245, 255) if self.shield else (55, 195, 255)
            add_glow(cy, cx, ship_glow, 2, 4, 0.30 if self.shield else 0.22)
            if self.shield and cy - 1 >= 1:
                sh_c = _lerp_rgb((65, 210, 255), (175, 255, 255), pulse_f)
                put(cy - 1, cx - 2, "╭", sh_c)
                put(cy - 1, cx, "─", sh_c)
                put(cy - 1, cx + 2, "╮", sh_c)
            wing_c = (255, 115, 245) if self.missile_t > 0 else ((115, 245, 255) if self.shield else (65, 215, 255))
            put(cy, cx - 2, "◢", wing_c)
            put(cy, cx - 1, "▲", (255, 225, 95) if self.spread_t > 0 else wing_c)
            put(cy, cx, "▀", (255, 255, 255), bg_override=(65, 210, 255))
            put(cy, cx + 1, "▲", (255, 225, 95) if self.spread_t > 0 else wing_c)
            put(cy, cx + 2, "◣", wing_c)
            # Live 2D thruster flame behind ship when airborne above bottom row!
            if cy + 1 < h:
                thr_c = _lerp_rgb((255, 130, 35), (255, 245, 150), pulse_f)
                put(cy + 1, cx, "▼" if self.ship_vy < -2.0 else "▾", thr_c)

        # Popups
        for px, py, txt, ttl, rgb in self.popups:
            ri = max(1, min(h - 1, int(round(py))))
            ci = int(round(px))
            col = _lerp_rgb((35, 42, 70), rgb, min(1.0, ttl * 2.2))
            for i, ch in enumerate(txt):
                put(ri, ci + i, ch, col, shake=False)

        # Top HUD (NOVA charge + Multi-Part Boss HP bar / active weapon tags + Score)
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

        right_h = f"AUTO · {int(self.score):04d}" if self.auto_mode else f"W{self.wave} K:{self.kills} · {int(self.score):05d}"
        rx = max(len(nova_tag) + 3, w - len(right_h) - 1)
        mx = len(nova_tag) + 3
        if self.boss is not None:
            b = self.boss
            l_ch = "◀" if b["l_hp"] > 0 else "·"
            r_ch = "▶" if b["r_hp"] > 0 else "·"
            bf = int(round((b["c_hp"] / max(1, b["c_max"])) * 6))
            btxt = f"BOSS {l_ch}{'█' * bf}{'░' * (6 - bf)}{r_ch}"
            if mx + len(btxt) + 2 < rx:
                for i, ch in enumerate(btxt):
                    if i == 5:
                        col = (255, 185, 65) if b["l_hp"] > 0 else (70, 42, 52)
                    elif i == len(btxt) - 1:
                        col = (255, 185, 65) if b["r_hp"] > 0 else (70, 42, 52)
                    else:
                        col = (255, 75, 85) if i < 6 + bf else (85, 38, 48)
                    put(0, mx + i, ch, col, shake=False)
        else:
            tags = []
            if self.spread_t > 0:
                tags.append("[W]")
            if self.missile_t > 0:
                tags.append("[M]")
            if self.shield:
                tags.append("[S]")
            if tags:
                mtxt = " ".join(tags)
                if mx + len(mtxt) + 2 < rx:
                    for i, ch in enumerate(mtxt):
                        put(0, mx + i, ch, (255, 225, 95) if ch == "W" else ((255, 115, 245) if ch == "M" else (95, 240, 255)), shake=False)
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

        # Bottom flight deck rail with live thruster radar marker aligned to ship X!
        cx = int(round(self.ship_x))
        if not use_color:
            deck = "".join(("▲" if c == cx and self.crash_timer <= 0 else "─") for c in range(w))
            rows.append(deck)
            return rows

        deck = []
        cur_fg = None
        cur_bg = None
        thr_c = _lerp_rgb((255, 130, 35), (255, 245, 150), pulse_f)
        for c in range(w):
            dist = abs(c - cx)
            if self.crash_timer <= 0 and dist == 0:
                ch, fg, bg = "▼" if self.ship_y >= self.h - 2.0 else "▲", thr_c, (42, 20, 10)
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
