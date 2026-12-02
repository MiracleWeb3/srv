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


_CYAN = (45, 240, 255)
_CYAN_HI = (185, 255, 255)
_CYAN_LO = (16, 85, 115)
_CRIM = (255, 55, 105)
_CRIM_HI = (255, 195, 215)
_CRIM_LO = (115, 18, 45)


class Game:
    TITLE = "TYPERUNNER // KINETIC"
    CONTROLS = "[←→↑↓] Движение · [Space] Полярность · [c/x] Разряд · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # Dynamically scales 7..22+ playfield rows
        self.sfx = sfx

        self.auto_mode = True
        self.ever_played = False
        self.last_input_t = 0.0
        self.crashed_after_done = False
        self.crash_timer = 0.0
        self.best = 0
        self.border_flash = 0.0
        self.border_flash_col = 51

        self.t = 0.0
        self.bpm = 128.0
        self.beat_period = 60.0 / self.bpm
        self.beat_phase = 0.0
        self.beat_idx = 0
        self.beat_flash = 0.0

        self.hitstop_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0

        self._reset_run()

    def _arena_mid_y(self):
        return 1.0 + (self.h - 1) * 0.5

    def _reset_run(self):
        mid_y = self._arena_mid_y()
        span_y = max(1.5, (self.h - 2) * 0.30)
        self.px = max(6.0, self.w * 0.22)
        self.py = mid_y
        self.vx = 0.0
        self.vy = 0.0
        self.polarity = 0  # 0 = CYAN, 1 = CRIMSON
        self.hp = 3
        self.invuln_t = 0.0
        self.score = 0.0
        self.chain = 0
        self.max_chain = 0
        self.wave = 1
        self.kills = 0
        self.burst_charge = 0.40
        self.spawn_t = 0.45
        self.auto_flip_cd = 0.0

        # enemies: [x, y, hp, max_hp, pol, kind, fire_cd, phase]
        self.enemies = [
            [self.w - 8.0, max(1.5, mid_y - span_y), 3, 3, 0, "drone", 0.35, 0.0],
            [self.w - 11.0, min(self.h - 1.5, mid_y + span_y), 3, 3, 1, "drone", 0.70, 1.8],
        ]
        if self.h >= 12:
            self.enemies.append([self.w - 15.0, mid_y, 4, 4, 0, "weaver", 0.55, 3.1])

        # enemy bullets: [x, y, vx, vy, pol, grazed]
        self.bullets = []
        # telegraphed polarity sweep lanes: [row, pol, warn_t, fire_t]
        self.sweeps = []
        # player pulse shots: [x, y, vx, pol, power]
        self.shots = []
        # counter-laser beams: [pts, pol, ttl, max_ttl]
        self.beams = []
        # shock rings: [ox, oy, r, pol, ttl, max_ttl]
        self.rings = []
        # particles: [x, y, vx, vy, ch, ttl, max_ttl, rgb0, rgb1]
        self.particles = []
        # popups: [x, y, txt, ttl, rgb]
        self.popups = []

    def _sparks(self, x, y, count, rgb0, rgb1=(45, 25, 75)):
        for _ in range(count):
            ttl = random.uniform(0.16, 0.42)
            self.particles.append([
                x + random.uniform(-0.8, 0.8),
                y + random.uniform(-0.4, 0.4),
                random.uniform(-18.0, 18.0),
                random.uniform(-7.5, 7.5),
                random.choice(["✦", "✧", "*", "·", "°"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _popup(self, x, y, txt, rgb):
        x = max(1.0, min(float(self.w - len(txt) - 1), float(x)))
        y = max(1.1, min(float(self.h - 1.1), float(y)))
        self.popups.append([x, y, txt, 0.75, rgb])

    def _shake(self, dur, mag=1.0):
        self.shake_t = max(self.shake_t, dur)
        self.shake_mag = max(self.shake_mag, mag)

    def _take_control(self):
        self.last_input_t = time.monotonic()
        self.ever_played = True
        if self.auto_mode:
            self.auto_mode = False
            self.crash_timer = 0.0
            self._reset_run()

    @staticmethod
    def _bresenham(x0, y0, x1, y1):
        pts = []
        dx = abs(x1 - x0)
        dy = -abs(y1 - y0)
        sx = 1 if x0 < x1 else -1
        sy = 1 if y0 < y1 else -1
        err = dx + dy
        x, y = x0, y0
        for _ in range(160):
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

    def _beat_dist(self):
        return min(self.beat_phase, 1.0 - self.beat_phase)

    def _flip_polarity(self, from_user=False):
        self.polarity = 1 - self.polarity
        col = _CYAN if self.polarity == 0 else _CRIM
        hi = _CYAN_HI if self.polarity == 0 else _CRIM_HI
        on_beat = self._beat_dist() <= 0.25
        self.rings.append([self.px, self.py, 1.3, self.polarity, 0.26, 0.26])
        self._sparks(self.px, self.py, 9 if on_beat else 5, hi, col)
        self.border_flash = 0.14 if on_beat else 0.08
        self.border_flash_col = 51 if self.polarity == 0 else 197
        if on_beat:
            self.burst_charge = min(1.0, self.burst_charge + 0.18)
            self.score += 40 + min(12, self.chain) * 5
            if from_user:
                self.sfx.play("deflect")
                self._popup(self.px + 2, self.py - 1.0, "BEAT SYNC!", (255, 240, 110))
        elif from_user:
            self.sfx.play("select")

    def _fire_counter_burst(self, from_user=False):
        if self.burst_charge < 0.45:
            return
        spent = self.burst_charge
        self.burst_charge = 0.0
        pol = self.polarity
        col = _CYAN if pol == 0 else _CRIM
        hi = _CYAN_HI if pol == 0 else _CRIM_HI

        # Absorb all matching bullets across the arena into a homing polarity chain beam!
        absorbed = 0
        kept_b = []
        for b in self.bullets:
            if b[4] == pol:
                absorbed += 1
                self._sparks(b[0], b[1], 3, hi, col)
            else:
                kept_b.append(b)
        self.bullets = kept_b

        targets = sorted(
            [e for e in self.enemies if e[2] > 0],
            key=lambda e: (0 if e[4] != pol else 1, abs(e[0] - self.px) + abs(e[1] - self.py) * 2.0),
        )[:5]

        cx, cy = self.px, self.py
        beam_pts = []
        dmg = 4 if spent >= 0.9 else 2
        for t in targets:
            bonus = 2 if t[4] != pol else 1
            t[2] -= dmg * bonus
            beam_pts.extend(self._bresenham(int(round(cx)), int(round(cy)), int(round(t[0])), int(round(t[1]))))
            self._sparks(t[0], t[1], 8, hi, col)
            cx, cy = t[0], t[1]

        if not beam_pts:
            beam_pts = self._bresenham(int(round(self.px)), int(round(self.py)), self.w - 2, int(round(self.py)))

        self.beams.append([beam_pts, pol, 0.25, 0.25])
        self.rings.append([self.px, self.py, 1.5, pol, 0.36, 0.36])
        self.hitstop_t = 0.048
        self._shake(0.24, 1.35)
        self.border_flash = 0.22
        self.border_flash_col = 51 if pol == 0 else 197
        bonus_pts = absorbed * 25 + len(targets) * 65
        self.score += bonus_pts
        self.chain += absorbed
        self.max_chain = max(self.max_chain, self.chain)
        if from_user:
            self.sfx.play("laser")
            lbl = f"OVERDRIVE +{bonus_pts}!" if spent >= 0.9 else f"PULSE +{bonus_pts}!"
            self._popup(self.px + 2, self.py - 1.0, lbl, hi)

    def on_key(self, action):
        self._take_control()
        if self.crash_timer > 0:
            return
        spd_x = 34.0 + max(0, self.w - 60) * 0.22
        spd_y = 14.5 + max(0, self.h - 7) * 0.85
        if action == "left":
            self.vx = -spd_x
        elif action == "right":
            self.vx = spd_x
        elif action == "jump":
            self.vy = -spd_y
        elif action == "down":
            self.vy = spd_y
        elif action == "action":
            self._flip_polarity(from_user=True)
        elif action == "slow":
            self._fire_counter_burst(from_user=True)

    def _on_beat(self):
        self.beat_idx += 1
        self.beat_flash = 1.0

        # Player fires kinetic beat shot (twin stream when chain >= 10!)
        self.shots.append([self.px + 1.5, self.py, 48.0, self.polarity, 1])
        if self.chain >= 10 and self.h >= 10:
            self.shots.append([self.px + 1.0, max(1.2, self.py - 1.0), 46.0, self.polarity, 1])
            self.shots.append([self.px + 1.0, min(self.h - 1.2, self.py + 1.0), 46.0, self.polarity, 1])

        # Enemies fire rhythmic polarity volleys scaled to arena height
        tall_fan = (-0.52, -0.26, 0.0, 0.26, 0.52) if self.h >= 12 else (-0.34, 0.0, 0.34)
        for e in self.enemies:
            if e[2] <= 0:
                continue
            kind = e[5]
            if kind == "boss":
                b_pol = self.beat_idx % 2
                spd = 18.0 + self.wave * 0.8 + (self.w - 60) * 0.08
                for ang in tall_fan:
                    vx = -spd * math.cos(ang)
                    vy = spd * 0.48 * math.sin(ang)
                    self.bullets.append([e[0] - 2.2, e[1], vx, vy, b_pol, False])
                e[4] = 1 - b_pol
                # Every 4th beat, boss telegraphs a full-lane polarity sweep beam!
                if self.beat_idx % 4 == 0 and len(self.sweeps) < 2:
                    sr = max(1, min(self.h - 1, int(round(self.py))))
                    self.sweeps.append([sr, b_pol, 0.72, 0.22])
            elif kind == "weaver" and (self.beat_idx % 2 == 0):
                dx = self.px - e[0]
                dy = self.py - e[1]
                d = math.hypot(dx * 0.5, dy) + 0.01
                spd = 17.5 + self.wave * 0.7
                self.bullets.append([e[0] - 1.0, e[1], (dx / d) * spd * 0.70, (dy / d) * spd * 0.44, e[4], False])
                self.bullets.append([e[0] - 1.0, e[1], -spd * 0.88, -2.0 if self.h >= 11 else 0.0, 1 - e[4], False])
                if self.h >= 12:
                    self.bullets.append([e[0] - 1.0, e[1], -spd * 0.88, 2.0, 1 - e[4], False])
            elif kind == "drone" and ((self.beat_idx + int(e[7])) % 2 == 0):
                spd = 17.0 + self.wave * 0.65
                vy = max(-5.0, min(5.0, (self.py - e[1]) * 0.65))
                self.bullets.append([e[0] - 1.0, e[1], -spd, vy, e[4], False])

    def _kill_enemy(self, e):
        self.kills += 1
        is_boss = e[5] == "boss"
        pts = 350 if is_boss else (95 if e[5] == "weaver" else 55)
        pts = int(pts * (1.0 + min(1.8, self.chain * 0.05)))
        self.score += pts
        col = _CYAN if e[4] == 0 else _CRIM
        hi = _CYAN_HI if e[4] == 0 else _CRIM_HI
        if is_boss:
            self.wave += 1
            self.hitstop_t = 0.060
            self._shake(0.30, 1.5)
            self.border_flash = 0.26
            self.border_flash_col = 226
            self._sparks(e[0], e[1], 24, (255, 250, 175), col)
            self.rings.append([e[0], e[1], 1.5, e[4], 0.40, 0.40])
            if not self.auto_mode:
                self.sfx.play("win")
                self._popup(e[0] - 6, max(1.2, e[1] - 1.0), f"BOSS +{pts}!", (255, 235, 95))
        else:
            self.hitstop_t = max(self.hitstop_t, 0.022)
            self._shake(0.10, 0.6)
            self._sparks(e[0], e[1], 9, hi, col)
            if not self.auto_mode:
                self.sfx.play("slash")
        if not self.auto_mode and int(self.score) > self.best:
            self.best = int(self.score)

    def _take_hit(self, download_done, label="POLARITY HIT!"):
        if self.invuln_t > 0:
            return
        if self.auto_mode:
            self._flip_polarity(False)
            self.invuln_t = 0.55
            return
        self.hp -= 1
        self.chain = 0
        self.invuln_t = 1.05
        self.hitstop_t = 0.052
        self._shake(0.26, 1.45)
        self.border_flash = 0.26
        self.border_flash_col = 196
        self._sparks(self.px, self.py, 16, (255, 240, 175), (255, 35, 75))
        if self.hp <= 0:
            self.best = max(self.best, int(self.score))
            self.crash_timer = 0.50
            self.sfx.play("crash")
            if download_done:
                self.crashed_after_done = True
            self._reset_run()
        else:
            self.sfx.play("deflect")
            self._popup(self.px + 2, max(1.2, self.py - 1.0), f"{label} HP {self.hp}", (255, 95, 115))

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.invuln_t = max(0.0, self.invuln_t - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.beat_flash = max(0.0, self.beat_flash - dt * 4.2)
        self.auto_flip_cd = max(0.0, self.auto_flip_cd - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0:
            self.shake_mag = 0.0

        if self.hitstop_t > 0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        # Advance 128 BPM beat clock
        prev_phase = self.beat_phase
        self.beat_phase = (self.beat_phase + dt / self.beat_period) % 1.0
        if self.crash_timer <= 0 and self.beat_phase < prev_phase:
            self._on_beat()

        self.beams = [[b[0], b[1], b[2] - dt, b[3]] for b in self.beams if b[2] - dt > 0]
        self.rings = [
            [r[0], r[1], r[2] + dt * 25.0, r[3], r[4] - dt, r[5]]
            for r in self.rings if r[4] - dt > 0
        ]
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

        mid_y = self._arena_mid_y()
        amp_y = max(1.5, (self.h - 2) * 0.36)

        # Autopilot: matches polarity to incoming cluster/sweep, weaves cleanly across full arena height
        if self.auto_mode:
            near_c, near_r = 0, 0
            threat_dy = 0.0
            absorb_target = None
            best_ad = 99.0
            for sw in self.sweeps:
                if abs(sw[0] - self.py) <= 1.2 and sw[2] < 0.28 and sw[1] != self.polarity and self.auto_flip_cd <= 0:
                    self._flip_polarity(False)
                    self.auto_flip_cd = 0.28
            for b in self.bullets:
                dx = b[0] - self.px
                dy = b[1] - self.py
                if -2.0 <= dx <= 12.0 and abs(dy) <= 2.2:
                    if b[4] == 0:
                        near_c += 1
                    else:
                        near_r += 1
                    if b[4] != self.polarity and -1.0 < dx < 7.5:
                        threat_dy += (-1.0 if dy >= 0 else 1.0) * (7.5 - dx)
                    elif b[4] == self.polarity and 0.5 < dx < best_ad:
                        best_ad = dx
                        absorb_target = b

            if self.auto_flip_cd <= 0:
                if self.polarity == 0 and near_r > near_c:
                    self._flip_polarity(False)
                    self.auto_flip_cd = 0.26
                elif self.polarity == 1 and near_c > near_r:
                    self._flip_polarity(False)
                    self.auto_flip_cd = 0.26

            v_lim = 10.5 + max(0, self.h - 7) * 0.75
            if abs(threat_dy) > 0.5:
                self.vy = max(-v_lim, min(v_lim, threat_dy * 2.8))
            elif absorb_target is not None:
                self.vy = max(-v_lim, min(v_lim, (absorb_target[1] - self.py) * 5.2))
            else:
                target_y = mid_y + amp_y * 0.85 * math.sin(self.t * 1.7)
                self.vy = (target_y - self.py) * 4.0

            home_x = self.w * 0.22 + min(8.0, self.w * 0.08) * math.sin(self.t * 1.1)
            self.vx = (home_x - self.px) * 3.0
            if self.burst_charge >= 0.90 and self.enemies:
                self._fire_counter_burst(False)

        self.px = max(3.0, min(float(self.w * 0.64), self.px + self.vx * dt))
        self.py = max(1.25, min(float(self.h - 1.2), self.py + self.vy * dt))
        self.vx *= 0.80
        self.vy *= 0.78

        # Update telegraphed polarity sweep lanes (match polarity to absorb for huge bonus!)
        kept_sw = []
        for sw in self.sweeps:
            if sw[2] > 0:
                sw[2] -= dt
                kept_sw.append(sw)
            else:
                sw[3] -= dt
                if abs(self.py - sw[0]) <= 0.85:
                    if sw[1] == self.polarity:
                        self.score += 140
                        self.chain += 4
                        self.burst_charge = 1.0
                        self._sparks(self.px, self.py, 10, _CYAN_HI if sw[1] == 0 else _CRIM_HI, _CYAN if sw[1] == 0 else _CRIM)
                        if not self.auto_mode:
                            self.sfx.play("boost")
                            self._popup(self.px + 2, max(1.2, self.py - 1.0), "BEAM ABSORB +140!", (255, 240, 115))
                        continue  # Consumed the beam!
                    else:
                        self._take_hit(download_done, "BEAM HIT!")
                        if self.crash_timer > 0:
                            return
                if sw[3] > 0:
                    kept_sw.append(sw)
        self.sweeps = kept_sw

        # Update player shots
        kept_shots = []
        for s in self.shots:
            s[0] += s[2] * dt
            if s[0] >= self.w - 1:
                continue
            hit = False
            for e in self.enemies:
                if e[2] <= 0:
                    continue
                rx = 2.8 if e[5] == "boss" else 1.7
                ry = 1.25 if e[5] == "boss" else 0.90
                if abs(e[0] - s[0]) <= rx and abs(e[1] - s[1]) <= ry:
                    dmg = 2 if e[4] != s[3] else 1
                    e[2] -= dmg
                    col = _CYAN if s[3] == 0 else _CRIM
                    self._sparks(s[0], s[1], 4, (255, 255, 255), col)
                    hit = True
                    break
            if not hit:
                kept_shots.append(s)
        self.shots = kept_shots

        # Update enemy movement & deaths scaled to full arena height
        alive_e = []
        for e in self.enemies:
            if e[2] <= 0:
                self._kill_enemy(e)
                continue
            e[7] += dt * (2.1 if e[5] == "weaver" else 1.45)
            if e[5] == "boss":
                target_x = self.w - 9.0
                e[0] += (target_x - e[0]) * dt * 2.5
                e[1] = mid_y + amp_y * 0.92 * math.sin(e[7] * 0.85)
            else:
                e[0] = max(self.w * 0.56, min(self.w - 4.0, e[0] - dt * 1.4 + math.sin(e[7]) * dt * 3.0))
                e[1] = max(1.3, min(self.h - 1.3, e[1] + math.cos(e[7] * 1.2) * dt * (2.6 + (self.h - 7) * 0.25)))
            alive_e.append(e)
        self.enemies = alive_e

        # Spawn waves scaled to arena size
        max_e = min(9, 4 + max(0, self.h - 7) // 3)
        self.spawn_t -= dt
        if self.spawn_t <= 0 and len(self.enemies) < max_e:
            has_boss = any(e[5] == "boss" for e in self.enemies)
            if self.kills > 0 and self.kills % 6 == 0 and not has_boss:
                bhp = 14 + self.wave * 3
                self.enemies.append([float(self.w - 4), mid_y, bhp, bhp, 0, "boss", 0.5, 0.0])
            else:
                pol = random.randint(0, 1)
                kind = "weaver" if random.random() < 0.38 else "drone"
                hp = 4 if kind == "weaver" else 2
                sy = random.uniform(1.4, self.h - 1.4)
                sx = float(self.w - 3)
                self.enemies.append([sx, sy, hp, hp, pol, kind, 0.5, random.uniform(0, 6.28)])
            self.spawn_t = max(0.62, 1.50 - self.wave * 0.07 - max(0, self.h - 7) * 0.03)

        # Update bullets: ABSORB matching polarity, GRAZE near-miss opposite, HIT on opposite impact!
        kept_b = []
        for b in self.bullets:
            b[0] += b[2] * dt
            b[1] += b[3] * dt
            if b[0] < 0.5 or b[0] >= self.w - 0.5 or b[1] < 1.0 or b[1] >= self.h - 0.2:
                continue

            dx = abs(b[0] - self.px)
            dy = abs(b[1] - self.py)
            if b[4] == self.polarity and dx <= 2.4 and dy <= 1.1:
                self.chain += 1
                self.max_chain = max(self.max_chain, self.chain)
                gain = 15 + min(12, self.chain) * 5
                self.score += gain
                self.burst_charge = min(1.0, self.burst_charge + 0.14)
                col = _CYAN if self.polarity == 0 else _CRIM
                hi = _CYAN_HI if self.polarity == 0 else _CRIM_HI
                self._sparks(b[0], b[1], 5, hi, col)
                if self.chain % 5 == 0:
                    self.hitstop_t = max(self.hitstop_t, 0.024)
                    self._shake(0.10, 0.65)
                    if not self.auto_mode:
                        self._popup(self.px + 2, max(1.2, self.py - 1.0), f"CHAIN x{self.chain}!", hi)
                if not self.auto_mode:
                    self.sfx.play("coin")
                continue

            if b[4] != self.polarity:
                if dx <= 1.25 and dy <= 0.68 and self.invuln_t <= 0:
                    self._take_hit(download_done, "POLARITY HIT!")
                    if self.crash_timer > 0:
                        return
                    continue
                if not b[5] and dx <= 2.9 and dy <= 1.45:
                    b[5] = True
                    self.score += 12
                    self.burst_charge = min(1.0, self.burst_charge + 0.04)
                    self._sparks(self.px, self.py, 2, (255, 240, 140), (140, 95, 35))

            kept_b.append(b)
        self.bullets = kept_b

        if not self.auto_mode and int(self.score) > self.best:
            self.best = int(self.score)

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]

        # Synthwave beat-pulsing grid floor across all rows 1..h-1
        bf = self.beat_flash * 0.48
        ptint = (0, 8, 14) if self.polarity == 0 else (14, 3, 7)
        grid_step_r = 3 if h >= 11 else 2
        bgs = []
        for r in range(h):
            if r == 0:
                bgs.append([[9, 10, 20] for _ in range(w)])
            else:
                row_bg = []
                for c in range(w):
                    grid_b = 3 if (c % 10 == 0 or r % grid_step_r == 0) else 0
                    row_bg.append([
                        _clamp(7 + grid_b + ptint[0] * (0.25 + bf)),
                        _clamp(8 + grid_b + ptint[1] * (0.25 + bf)),
                        _clamp(14 + min(10, r // 2) + grid_b + ptint[2] * (0.25 + bf)),
                    ])
                bgs.append(row_bg)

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

        # Faint synthwave lane dots
        for r in range(1, h, 2 if h >= 12 else 1):
            for c in range(4, w, 10):
                put(r, c, "·", (34, 46, 68), shake=False)

        # Telegraphed Polarity Sweep Beams!
        for sr, pol, warn_t, fire_t in self.sweeps:
            if not (1 <= sr < h):
                continue
            col = _CYAN if pol == 0 else _CRIM
            hi = _CYAN_HI if pol == 0 else _CRIM_HI
            if warn_t > 0:
                blink = int(self.t * 18) % 2 == 0
                for c in range(1, w - 1):
                    if c % 3 == 0:
                        put(sr, c, "─" if blink else "·", col, shake=False)
                tag = "«CYAN BEAM»" if pol == 0 else "«CRIM BEAM»"
                tc = max(1, w - len(tag) - 2)
                for i, ch in enumerate(tag):
                    put(sr, tc + i, ch, hi if blink else col, shake=False)
            else:
                for c in range(1, w - 1):
                    put(sr, c, "█" if c % 2 == 0 else "═", hi)
                    if c % 4 == 0:
                        add_glow(sr, c, col, 1, 3, 0.42)

        # Polarity shock rings
        for ox, oy, rad, pol, ttl, mttl in self.rings:
            sf = ttl / max(0.01, mttl)
            col = _lerp_rgb(_CYAN_LO if pol == 0 else _CRIM_LO, _CYAN_HI if pol == 0 else _CRIM_HI, sf)
            glow = _CYAN if pol == 0 else _CRIM
            for ai in range(24):
                a = 2.0 * math.pi * ai / 24.0
                rc = int(round(ox + rad * math.cos(a)))
                rr = int(round(oy + rad * 0.46 * math.sin(a)))
                if 1 <= rr < h and 0 <= rc < w:
                    put(rr, rc, "○" if sf > 0.45 else "·", col)
                    if ai % 3 == 0:
                        add_glow(rr, rc, glow, 1, 2, 0.22 * sf)

        # Counter-laser beams
        for pts, pol, ttl, mttl in self.beams:
            af = ttl / max(0.01, mttl)
            col = _lerp_rgb(_CYAN if pol == 0 else _CRIM, (255, 255, 255), af)
            glow = _CYAN if pol == 0 else _CRIM
            for idx, (lx, ly) in enumerate(pts):
                if 1 <= ly < h and 0 <= lx < w:
                    put(ly, lx, ("═", "╱", "╲")[idx % 3], col)
                    if idx % 2 == 0:
                        add_glow(ly, lx, glow, 1, 2, 0.36 * af)

        # Player beat shots
        for sx, sy, _, pol, _ in self.shots:
            r, c = int(round(sy)), int(round(sx))
            col = _CYAN_HI if pol == 0 else _CRIM_HI
            put(r, c, "─" if pol == 0 else "═", col)
            add_glow(r, c, _CYAN if pol == 0 else _CRIM, 1, 2, 0.18)

        # Enemy bullets (distinct glyphs for plain mode + strong TrueColor polarity)
        for bx, by, _, _, pol, _ in self.bullets:
            r, c = int(round(by)), int(round(bx))
            if pol == 0:
                add_glow(r, c, _CYAN, 1, 2, 0.26)
                put(r, c, "●" if self.polarity == 0 else "◦", _CYAN_HI if self.polarity == 0 else _CYAN)
            else:
                add_glow(r, c, _CRIM, 1, 2, 0.26)
                put(r, c, "◆" if self.polarity == 1 else "×", _CRIM_HI if self.polarity == 1 else _CRIM)

        # Enemies & Multi-row Boss on tall canvases
        pulse = 0.5 + 0.5 * math.sin(self.t * 11.0)
        for ex, ey, hp, mhp, pol, kind, _, _ in self.enemies:
            r, c = int(round(ey)), int(round(ex))
            col = _CYAN if pol == 0 else _CRIM
            hi = _CYAN_HI if pol == 0 else _CRIM_HI
            if kind == "boss":
                add_glow(r, c, col, 2, 6, 0.42 + 0.14 * pulse)
                for i, ch in enumerate("◢╬◉╬◣"):
                    put(r, c - 2 + i, ch, (255, 240, 115) if i == 2 else col)
                if h >= 10:
                    if r - 1 >= 1:
                        for i, ch in enumerate("◤▀◈▀◥"):
                            put(r - 1, c - 2 + i, ch, hi if i == 2 else col)
                    if r + 1 < h:
                        hp_n = max(0, min(5, int(round((hp / max(1, mhp)) * 5))))
                        bar = ("█" * hp_n) + ("░" * (5 - hp_n))
                        for i, ch in enumerate(bar):
                            put(r + 1, c - 2 + i, ch, (255, 230, 95) if i < hp_n else (55, 65, 90))
            elif kind == "weaver":
                add_glow(r, c, col, 1, 3, 0.28)
                put(r, c - 1, "◂", hi)
                put(r, c, "◈" if pol == 0 else "◆", col)
            else:
                add_glow(r, c, col, 1, 2, 0.22)
                put(r, c, "◁" if pol == 0 else "◀", hi)

        # Sparks
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            frac = 1.0 - ttl / max(0.01, mttl)
            put(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, frac))

        # Player @ with glowing polarity shield & wings on tall screens
        pr, pc = int(round(self.py)), int(round(self.px))
        if self.crash_timer > 0:
            add_glow(pr, pc, (255, 45, 75), 2, 4, 0.55)
            for i, ch in enumerate("✦✕✦"):
                put(pr, pc - 1 + i, ch, (255, 85, 105))
        else:
            pcol = _CYAN if self.polarity == 0 else _CRIM
            phi = _CYAN_HI if self.polarity == 0 else _CRIM_HI
            blink = self.invuln_t > 0 and (int(self.t * 16) % 2 == 1)
            add_glow(pr, pc, pcol, 2, 4, 0.38 + 0.14 * self.beat_flash)
            if not blink:
                put(pr, pc - 1, "(", pcol)
                put(pr, pc, "@", (255, 255, 255))
                put(pr, pc + 1, ")", pcol)
                if h >= 11:
                    if pr - 1 >= 1:
                        put(pr - 1, pc, "▀", pcol)
                    if pr + 1 < h:
                        put(pr + 1, pc, "▄", pcol)
            else:
                put(pr, pc, "@", phi)

        # Popups
        for px, py, txt, ttl, rgb in self.popups:
            ri = max(1, min(h - 1, int(round(py))))
            ci = int(round(px))
            col = _lerp_rgb((35, 40, 62), rgb, min(1.0, ttl * 2.2))
            for i, ch in enumerate(txt):
                put(ri, ci + i, ch, col, shake=False)

        # Row 0 HUD
        hearts = ("♥" * self.hp) + ("·" * (3 - self.hp))
        pol_tag = "CYAN" if self.polarity == 0 else "CRIM"
        chg_pct = int(self.burst_charge * 100)
        left_h = f"{hearts} [{pol_tag}] x{self.chain} · PWR {chg_pct:3d}%"
        pcol = _CYAN if self.polarity == 0 else _CRIM
        for i, ch in enumerate(left_h):
            if i < 3:
                col = (255, 75, 105) if i < self.hp else (65, 45, 58)
            elif 4 <= i <= 9:
                col = pcol
            elif i < 15:
                col = (255, 230, 95) if self.chain >= 5 else (175, 200, 230)
            else:
                col = (255, 145, 245) if self.burst_charge >= 0.45 else (120, 140, 175)
            put(0, 1 + i, ch, col, shake=False)

        right_h = f"AUTO · {int(self.score):04d}" if self.auto_mode else f"W{self.wave} · {int(self.score):05d}"
        rx = max(len(left_h) + 2, w - len(right_h) - 1)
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

        # Bottom Row (index h): Kinetic Beat Pulse Rail
        mid = w // 2
        span = max(4, mid - 2)
        travel = int(round((1.0 - self.beat_phase) * span))
        lc = max(0, mid - travel)
        rc = min(w - 1, mid + travel)
        chg_half = int(round(self.burst_charge * (mid - 2)))
        rail_chars = ["─"] * w
        for c in range(w):
            if abs(c - mid) <= chg_half:
                rail_chars[c] = "━"
        rail_chars[lc] = "▸"
        rail_chars[rc] = "◂"
        rail_chars[mid] = "◆" if self.beat_flash > 0.35 else "◇"
        if mid - 1 >= 0 and lc != mid - 1:
            rail_chars[mid - 1] = "┤"
        if mid + 1 < w and rc != mid + 1:
            rail_chars[mid + 1] = "├"

        if not use_color:
            rows.append("".join(rail_chars))
            return rows

        pcol = _CYAN if self.polarity == 0 else _CRIM
        phi = _CYAN_HI if self.polarity == 0 else _CRIM_HI
        out, cur_fg, cur_bg = [], None, None
        for c in range(w):
            ch = rail_chars[c]
            d_mid = abs(c - mid)
            if c == mid:
                fg = (255, 250, 160) if self.beat_flash > 0.3 else phi
                bg = (
                    _clamp(25 + pcol[0] * (0.25 + 0.4 * self.beat_flash)),
                    _clamp(25 + pcol[1] * (0.25 + 0.4 * self.beat_flash)),
                    _clamp(35 + pcol[2] * (0.25 + 0.4 * self.beat_flash)),
                )
            elif c == lc or c == rc:
                fg = (255, 255, 255)
                bg = (
                    _clamp(18 + pcol[0] * 0.35),
                    _clamp(18 + pcol[1] * 0.35),
                    _clamp(26 + pcol[2] * 0.35),
                )
            elif d_mid <= chg_half:
                fg = pcol
                bg = (
                    _clamp(10 + pcol[0] * 0.08),
                    _clamp(12 + pcol[1] * 0.08),
                    _clamp(20 + pcol[2] * 0.08),
                )
            else:
                fg = (52, 66, 94)
                bg = (9, 11, 20)
            if fg != cur_fg or bg != cur_bg:
                codes = []
                if bg != cur_bg:
                    codes.append(f"48;2;{bg[0]};{bg[1]};{bg[2]}")
                    cur_bg = bg
                if fg != cur_fg:
                    codes.append(f"38;2;{fg[0]};{fg[1]};{fg[2]}")
                    cur_fg = fg
                out.append(f"\x1b[{';'.join(codes)}m")
            out.append(ch)
        out.append("\x1b[0m")
        rows.append("".join(out))
        return rows
