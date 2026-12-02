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
    TITLE = "CYBER RUNNER"
    CONTROLS = "[Space/↑] Прыжок×2 · [→/z] Рывок · [↓] Слайд · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # dynamic 7..20 playfield rows (row 0 = HUD)
        self.sfx = sfx
        self.ground = height - 1
        self.player_x = min(16, max(10, width // 7))
        self.y = 0.0
        self.vy = 0.0
        self.on_surface = True
        self.jumps_used = 0
        self.coyote_t = 0.0
        self.jump_buf_t = 0.0
        self.duck_timer = 0.0
        self.drop_through_t = 0.0
        self.slam_active = False
        self.boost_flash = 0.0

        # Plasma Dash-Boost ([→] / action)
        self.dash_charge = 1.0
        self.dash_t = 0.0
        self.dash_invuln_t = 0.0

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
        self.skyline_phase = 0.0
        self.next_spawn = 16.0
        self.next_rail = 14.0

        # Obstacles: [x, kind, elev]  (elev = height above ground, 0 = floor)
        self.obstacles = [
            [float(max(26, min(width - 28, 34))), "spike", 0],
            [float(max(46, min(width - 8, 56))), "pad", 0],
        ]
        # Elevated neon sky-rails (for tall viewports h >= 11): [x, width, elev, tier]
        self.rails = []
        # Gems: [x, row, high_bonus]
        self.gems = [
            [float(max(27, min(width - 27, 35))), max(1, self.ground - 3), False],
            [float(max(50, min(width - 5, 61))), max(1, self.ground - 4), False],
            [float(max(53, min(width - 2, 64))), max(1, self.ground - 4), False],
        ]
        if self.h >= 11:
            t1_elev = 4 if self.h >= 13 else 3
            rx0 = float(max(38, min(width - 14, 52)))
            self.rails.append([rx0, 14, t1_elev, 1])
            for k_i in range(4):
                arc_h = 2 + (1 if k_i in (1, 2) else 0)
                self.gems.append([rx0 + 2.0 + k_i * 3.0, max(1, self.ground - t1_elev - arc_h), True])

        # particles: [x, y, vx, vy, ch, ttl, max_ttl, rgb0, rgb1]
        self.particles = []
        # popups: [x, row, txt, ttl, rgb]
        self.popups = []
        # trail: [x, row, ttl, max_ttl, rgb]
        self.trail = []
        # Fever speedlines: [x, row, length, speed_mult, rgb]
        self.speedlines = [
            [
                random.uniform(0, width),
                random.randint(1, max(1, self.ground - 1)),
                random.randint(4, 9),
                random.uniform(2.0, 3.0),
                random.choice([(255, 215, 75), (70, 235, 255), (255, 115, 225)]),
            ]
            for _ in range(max(6, (width * height) // 130))
        ]

        # Sparse upper-sky stars (rows 1+ so Top HUD stays spotless!)
        star_max_r = 2 if height < 11 else min(4, max(2, height // 4))
        self.stars = [
            (
                random.uniform(0, width),
                random.randint(1, star_max_r),
                random.choice(["·", "·", "∙", "✦"]),
                random.choice([(95, 120, 175), (140, 115, 185), (110, 165, 195)]),
                random.uniform(0.0, 6.28),
            )
            for _ in range(max(10, width // 6))
        ]

        # Distant cyber-horizon skyline silhouette ONLY in upper background rows (h >= 10)
        self.sky_len = max(160, width * 2)
        self.skyline = []
        self._build_skyline()

    def _build_skyline(self):
        self.skyline = []
        if self.h < 10:
            return
        max_bldg_h = max(2, min(6, (self.h - 6) // 2 + 1))
        x = 0
        while x < self.sky_len:
            bw = random.randint(3, 7)
            bh = random.randint(1, max_bldg_h)
            spire = random.random() < 0.32
            win_seed = random.randint(0, 999)
            self.skyline.append((x, bw, bh, spire, win_seed))
            x += bw + random.randint(1, 3)

    def _sparks(self, x, y, count, rgb0, rgb1=(95, 22, 42)):
        for _ in range(count):
            ttl = random.uniform(0.18, 0.48)
            self.particles.append([
                x + random.uniform(-0.8, 0.8),
                y + random.uniform(-0.2, 0.5),
                random.uniform(-15.0, 9.0),
                random.uniform(0.5, 9.5),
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
            self.dash_charge = 1.0
            self.crash_timer = 0.0

    def on_key(self, action):
        if action == "jump":
            self._take_control()
            self.jump_buf_t = 0.13
            self._try_jump(from_user=True)
        elif action in ("right", "action"):
            self._take_control()
            self._try_dash(from_user=True)
        elif action in ("down", "slow"):
            self._take_control()
            self._duck(from_user=True)

    def _try_jump(self, from_user=False):
        if self.crash_timer > 0:
            return False
        self.duck_timer = 0.0
        self.slam_active = False
        self.drop_through_t = 0.0
        tall_bonus = 1.6 if self.h >= 12 else 0.0
        if self.on_surface or self.y <= 0.10 or self.coyote_t > 0.0:
            self.vy = 16.8 + tall_bonus
            self.on_surface = False
            self.jumps_used = 1
            self.coyote_t = 0.0
            self.jump_buf_t = 0.0
            self._sparks(self.player_x - 1, self.y + 0.15, 5, (140, 255, 255), (25, 110, 175))
            if from_user:
                self.sfx.play("jump")
            return True
        if self.jumps_used < 2:
            self.vy = 14.8 + tall_bonus * 0.85
            self.jumps_used = 2
            self.jump_buf_t = 0.0
            self.boost_flash = 0.28
            self._sparks(self.player_x - 1, self.y, 8, (255, 245, 150), (255, 90, 35))
            if from_user:
                self.sfx.play("boost")
                self._popup(self.player_x + 2, max(1, self.ground - int(round(self.y)) - 1), "BOOST!", (255, 225, 85))
            return True
        return False

    def _try_dash(self, from_user=False):
        if self.crash_timer > 0 or self.dash_charge < 0.99 or self.dash_t > 0:
            return False
        self.dash_charge = 0.0
        self.dash_t = 0.30
        self.dash_invuln_t = 0.40
        self.duck_timer = 0.0
        self.slam_active = False
        self.vy = max(self.vy, 1.2)
        self.boost_flash = 0.32
        self._shake(0.14, 1.0)
        self.border_flash = 0.18
        self.border_flash_col = 51
        self._sparks(self.player_x + 2, self.y + 0.5, 12, (165, 255, 255), (45, 130, 255))
        if from_user:
            self.sfx.play("boost")
            self._popup(self.player_x + 3, max(1, self.ground - int(round(self.y)) - 2), "DASH!", (115, 250, 255))
        return True

    def _duck(self, from_user=False):
        if self.crash_timer > 0:
            return
        if self.y > 0.18:
            self.drop_through_t = 0.24
            self.on_surface = False
            self.vy = min(self.vy, -26.0)
            self.slam_active = True
            self._sparks(self.player_x, self.y, 5, (80, 235, 255), (25, 85, 165))
        else:
            self.duck_timer = 0.44
            self._sparks(self.player_x - 1.5, 0.1, 4, (255, 215, 80), (190, 75, 25))
            if from_user:
                self.sfx.play("jump")

    def _spawn_sky_rail(self):
        t1_elev = 4 if self.h >= 13 else 3
        can_t2 = self.h >= 15
        tier = 2 if (can_t2 and random.random() < 0.38) else 1
        elev = (min(self.h - 5, 8) if self.h >= 16 else 7) if tier == 2 else t1_elev
        rw = random.randint(12, 20)
        sx = float(self.w + 4)

        # If spawning Tier 2, ensure a stepping-stone Tier 1 rail or launch pad leads up!
        if tier == 2:
            step_x = sx - 13.0
            has_lead = any(abs(r[0] + r[1] - step_x) < 12 for r in self.rails)
            if not has_lead:
                self.rails.append([sx, 11, t1_elev, 1])
                for k_i in range(3):
                    self.gems.append([sx + 2.0 + k_i * 3.0, max(1, self.ground - t1_elev - 2), True])
                sx += 14.0

        self.rails.append([sx, rw, elev, tier])

        # High-altitude parabolic bonus gem arc above the sky-rail!
        num_g = random.randint(4, 6)
        step = max(2.2, (rw - 2.0) / max(1, num_g))
        for k_i in range(num_g):
            frac = k_i / max(1, num_g - 1)
            arc = math.sin(frac * math.pi) * (2.6 if self.h >= 14 else 1.8)
            grow = max(1, self.ground - elev - 1 - int(round(arc)))
            self.gems.append([sx + 1.5 + k_i * step, grow, True])

        # Occasional rail hazard near end of long rail (fairly telegraphed, smashable with Dash!)
        if rw >= 16 and random.random() < 0.45:
            h_kind = random.choice(["wall", "drone"])
            self.obstacles.append([sx + rw - 5.0, h_kind, elev])

        self.next_rail = float(rw) + random.uniform(14.0, 24.0)

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.stride_t += dt
        self.boost_flash = max(0.0, self.boost_flash - dt)
        self.duck_timer = max(0.0, self.duck_timer - dt)
        self.drop_through_t = max(0.0, self.drop_through_t - dt)
        self.dash_t = max(0.0, self.dash_t - dt)
        self.dash_invuln_t = max(0.0, self.dash_invuln_t - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.border_flash = max(0.0, self.border_flash - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0:
            self.shake_mag = 0.0

        if self.hitstop_t > 0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        if self.dash_t <= 0:
            self.dash_charge = min(1.0, self.dash_charge + dt * 0.42)

        if self.combo_timer > 0:
            self.combo_timer = max(0.0, self.combo_timer - dt)
            if self.combo_timer == 0:
                self.combo = 1

        self.stars = [
            ((sx - dt * (2.2 if sr == 0 else 4.6)) % self.w, sr, ch, rgb, ph)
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
            (tx - self.speed * dt * 0.62, tr, ttl - dt, mttl, rgb)
            for tx, tr, ttl, mttl, rgb in self.trail if ttl - dt > 0 and tx >= 0
        ]

        fever = self.combo >= 4
        if fever or self.dash_t > 0:
            spd_boost = 1.6 if self.dash_t > 0 else 1.0
            for sl in self.speedlines:
                sl[0] -= self.speed * sl[3] * spd_boost * dt
                if sl[0] + sl[2] < 0:
                    sl[0] = float(self.w + random.uniform(1, 10))
                    sl[1] = random.randint(1, max(1, self.ground - 1))

        if self.crash_timer > 0:
            return

        # Clean autopilot preview (rides sky-rails, smashes walls, dodges hazards!)
        if self.auto_mode:
            acted = False
            for ox, kind, elev in self.obstacles:
                dx = ox - self.player_x
                if kind == "pad" or abs(elev - self.y) > 1.4:
                    continue
                if 2.0 <= dx <= 8.5:
                    if kind == "wall" and self.dash_charge >= 0.99:
                        self._try_dash(False)
                    elif kind == "drone":
                        self._duck(False)
                    elif self.on_surface or self.y <= 0.15:
                        self._try_jump(False)
                    acted = True
                    break
            # Hop up onto elevated sky-rails in tall windows!
            if not acted and self.h >= 11 and self.on_surface:
                for rx, rw, relev, _tier in self.rails:
                    dx = rx - self.player_x
                    if 1.5 <= dx <= 7.5 and 1.5 <= relev - self.y <= 5.0:
                        self._try_jump(False)
                        break

        # Coyote time & jump buffer
        if self.on_surface or self.y <= 0.08:
            self.coyote_t = 0.09
        else:
            self.coyote_t = max(0.0, self.coyote_t - dt)
        if self.jump_buf_t > 0:
            self.jump_buf_t = max(0.0, self.jump_buf_t - dt)
            if self.on_surface or self.y <= 0.10:
                self._try_jump(from_user=not self.auto_mode)

        # Physics + one-way sky-rail landing
        prev_y = self.y
        was_air = not self.on_surface and self.y > 0.15
        if self.dash_t > 0:
            self.vy = max(0.0, self.vy * 0.72)
        else:
            self.vy -= 43.0 * dt
        self.y += self.vy * dt
        self.on_surface = False

        # Land on elevated neon sky-rails when descending
        if self.drop_through_t <= 0 and not self.slam_active and self.vy <= 0:
            for rx, rw, relev, _tier in self.rails:
                if rx - 1.2 <= self.player_x <= rx + rw + 0.8:
                    if prev_y >= relev - 0.45 and self.y <= relev + 0.10:
                        self.y = float(relev)
                        self.vy = 0.0
                        self.jumps_used = 0
                        self.on_surface = True
                        break

        if self.y <= 0.0:
            self.y = 0.0
            if was_air and self.slam_active:
                self.slam_active = False
                self._shake(0.11, 0.85)
                self._sparks(self.player_x, 0.15, 9, (150, 255, 255), (30, 120, 220))
            self.vy = 0.0
            self.jumps_used = 0
            self.on_surface = True
        elif self.y > self.ground - 1.2:
            self.y = self.ground - 1.2
            self.vy = min(self.vy, 0.0)

        # RGB fading speed afterimage
        if self.y > 0.25 or self.speed > 28.0 or fever or self.dash_t > 0:
            cur_r = max(1, self.ground - int(round(self.y)))
            if len(self.trail) < 9 and (not self.trail or abs(self.trail[-1][0] - (self.player_x - 1.8)) > 0.9):
                tr_col = (140, 255, 255) if self.dash_t > 0 else (
                    (255, 215, 80) if fever else ((255, 185, 65) if self.boost_flash > 0 else (45, 225, 255))
                )
                self.trail.append((float(self.player_x - 1.8), cur_r, 0.20, 0.20, tr_col))

        eff_speed = self.speed * (1.52 if self.dash_t > 0 else (1.12 if fever else 1.0))
        move = eff_speed * dt
        self.track_phase += move
        self.skyline_phase = (self.skyline_phase + move * 0.18) % max(1, self.sky_len)
        self.score += dt * (24.0 if self.dash_t <= 0 else 42.0) * (1.0 + 0.20 * (self.combo - 1))
        self.speed = min(42.0, 26.0 + self.score * 0.020)
        if not self.auto_mode and int(self.score) > self.best:
            self.best = int(self.score)

        self.obstacles = [[ox - move, k, ev] for ox, k, ev in self.obstacles if ox - move > -5]
        self.rails = [[rx - move, rw, ev, tr] for rx, rw, ev, tr in self.rails if rx + rw - move > -4]
        self.gems = [[gx - move, gr, hb] for gx, gr, hb in self.gems if gx - move > -2]

        # Spawn ground obstacles & pads
        self.next_spawn -= move
        if self.next_spawn <= 0:
            kind = random.choices(["spike", "wall", "drone", "pad"], weights=[34, 26, 22, 18])[0]
            sx = float(self.w + 3)
            self.obstacles.append([sx, kind, 0])
            if kind == "pad":
                arc_peak = 6 if self.h >= 13 else 4
                for k_i in range(4):
                    frac = k_i / 3.0
                    gh = int(round(3 + math.sin(frac * math.pi) * (arc_peak - 2)))
                    self.gems.append([sx + 5.0 + k_i * 3.2, max(1, self.ground - gh), gh >= 5])
                min_gap = max(23.0, self.speed * 0.82)
            else:
                if random.random() < 0.74:
                    grow = self.ground - 3 if kind != "drone" else self.ground - 4
                    self.gems.append([sx + 1.0, max(1, grow), False])
                min_gap = max(17.5, self.speed * 0.65)
            self.next_spawn = random.uniform(min_gap, min_gap + 10.0)

        # Spawn multi-tier sky-rails on tall viewports (h >= 11)
        if self.h >= 11:
            self.next_rail -= move
            if self.next_rail <= 0:
                self._spawn_sky_rail()

        py_row = self.ground - int(round(self.y))
        ducking = self.duck_timer > 0 and self.on_surface
        p_rows = {py_row} if ducking else {max(1, py_row - 1), min(self.ground, py_row)}
        p_cols = {self.player_x - 1, self.player_x, self.player_x + 1}

        # Collect glowing golden / high-altitude shards
        kept = []
        for gx, grow, high_bonus in self.gems:
            gc = int(round(gx))
            mag_x = 3 if self.dash_t > 0 else 2
            if (self.player_x - mag_x <= gc <= self.player_x + mag_x) and (
                grow in p_rows or (grow - 1) in p_rows or (grow + 1) in p_rows
            ):
                pts = (40 if high_bonus else 25) * self.combo
                self.score += pts
                self.combo = min(6, self.combo + 1)
                self.combo_timer = 3.8
                self.dash_charge = min(1.0, self.dash_charge + 0.16)
                if not self.auto_mode:
                    self.best = max(self.best, int(self.score))
                    self.border_flash = 0.16
                    self.border_flash_col = 51 if high_bonus else 220
                    self.sfx.play("coin")
                    tag = f"SKY +{pts}" if high_bonus and self.combo < 4 else (
                        f"FEVER +{pts}" if self.combo >= 4 else f"+{pts} x{self.combo}" if self.combo > 2 else f"+{pts}"
                    )
                    self._popup(gx, max(1, grow - 1), tag, (130, 255, 255) if high_bonus else (255, 240, 110))
                self._sparks(gx, self.ground - grow, 7, (170, 255, 255) if high_bonus else (255, 250, 160), (255, 130, 30))
            else:
                kept.append([gx, grow, high_bonus])
        self.gems = kept

        # Obstacles, launch pads & Dash-Boost Plasma Wall-Smash!
        hit = False
        kept_obs = []
        for obs in self.obstacles:
            ox, kind, elev = obs
            oc = int(round(ox))
            orow_base = self.ground - elev
            if kind == "pad":
                if abs(self.y - elev) <= 0.35 and (p_cols & {oc - 1, oc, oc + 1}):
                    self.vy = 24.8 if self.h >= 13 else (22.4 if self.h >= 11 else 20.8)
                    self.on_surface = False
                    self.jumps_used = 1
                    self.boost_flash = 0.36
                    self.hitstop_t = 0.032
                    self._shake(0.12, 0.9)
                    self._sparks(self.player_x, self.y + 0.2, 11, (140, 255, 165), (25, 150, 75))
                    if not self.auto_mode:
                        self.sfx.play("boost")
                        self._popup(self.player_x + 2, max(1, orow_base - 2), "SKY LAUNCH!", (120, 255, 145))
                kept_obs.append(obs)
                continue

            if kind == "spike":
                o_cols, o_rows = {oc - 1, oc, oc + 1}, {orow_base}
            elif kind == "wall":
                o_cols, o_rows = {oc, oc + 1}, {max(1, orow_base - 1), orow_base}
            else:
                o_cols, o_rows = {oc - 1, oc, oc + 1}, {max(1, orow_base - 1)}

            # Plasma Dash shockwave smashes walls & drones cleanly!
            dash_cols = {self.player_x - 1, self.player_x, self.player_x + 1, self.player_x + 2, self.player_x + 3, self.player_x + 4}
            if self.dash_t > 0 and (o_cols & dash_cols) and (o_rows & p_rows):
                pts = 120 * self.combo
                self.score += pts
                self.combo = min(6, self.combo + 1)
                self.combo_timer = 4.0
                self.hitstop_t = 0.042
                self._shake(0.18, 1.2)
                self.border_flash = 0.22
                self.border_flash_col = 51
                self._sparks(ox, elev + 0.6, 16, (180, 255, 255), (255, 90, 55))
                if not self.auto_mode:
                    self.best = max(self.best, int(self.score))
                    self.sfx.play("deflect")
                    self._popup(ox, max(1, orow_base - 2), f"SMASH +{pts}!", (125, 255, 255))
                continue

            kept_obs.append(obs)
            if self.dash_invuln_t <= 0 and (o_cols & p_cols) and (o_rows & p_rows):
                hit = True

        self.obstacles = kept_obs

        if hit:
            if self.auto_mode:
                self._try_jump(False)
            else:
                self.best = max(self.best, int(self.score))
                self.score = 0.0
                self.combo = 1
                self.combo_timer = 0.0
                self.speed = 26.0
                self.dash_charge = 1.0
                self.dash_t = 0.0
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
        base_bg = [
            [(9, 11, 21) if r == 0 else (_clamp(8 + r * 0.55), _clamp(10 + r * 0.55), _clamp(19 + r * 1.25)) for _ in range(w)]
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
                    bgs[r][c] = [_clamp(bg_override[0]), _clamp(bg_override[1]), _clamp(bg_override[2])]

        # Twinkling upper-sky stars
        for sx, sr, ch, rgb, ph in self.stars:
            tw = 0.55 + 0.45 * math.sin(self.stride_t * 4.5 + ph)
            put(sr, int(sx), ch, (_clamp(rgb[0] * tw), _clamp(rgb[1] * tw), _clamp(rgb[2] * tw)), shake=False)

        # Distant cyber-horizon skyline silhouette ONLY in upper background rows (ultra low-contrast indigo!)
        if self.h >= 10 and self.skyline:
            horizon_r = max(3, min(h - 6, int(h * 0.48)))
            shift_s = int(self.skyline_phase)
            sil_bg = (14, 17, 34)
            sil_edge = (24, 29, 54)
            win_col = (44, 54, 96)
            for bx, bw, bh, spire, wseed in self.skyline:
                for off in (0, -self.sky_len):
                    sx0 = bx - shift_s + off
                    if sx0 + bw < 0 or sx0 >= w:
                        continue
                    top_r = max(1, horizon_r - bh + 1)
                    if spire and top_r > 1:
                        sc = sx0 + bw // 2
                        if 0 <= sc < w:
                            put(top_r - 1, sc, "│" if not use_color else "╵", sil_edge, shake=False)
                    for rr in range(top_r, horizon_r + 1):
                        for cc in range(max(0, sx0), min(w, sx0 + bw)):
                            if use_color:
                                bgs[rr][cc] = [sil_bg[0], sil_bg[1], sil_bg[2]]
                                if rr == top_r:
                                    put(rr, cc, "▀", sil_edge, shake=False, bg_override=sil_bg)
                                elif (cc - sx0) % 2 == 1 and ((cc * 7 + rr * 13 + wseed) % 5 == 0):
                                    put(rr, cc, "·", win_col, shake=False, bg_override=sil_bg)
                                else:
                                    chars[rr][cc] = " "
                                    fgs[rr][cc] = None
                            else:
                                if rr == top_r:
                                    put(rr, cc, "_", None, shake=False)
                                elif cc == sx0 or cc == sx0 + bw - 1:
                                    put(rr, cc, "|", None, shake=False)

        # Fever Overdrive / Dash kinetic speedlines
        fever = self.combo >= 4
        if fever or self.dash_t > 0:
            for slx, slr, sllen, _, srgb in self.speedlines:
                c0 = int(round(slx))
                lcol = (95, 245, 255) if self.dash_t > 0 else srgb
                for k_i in range(sllen):
                    cc = c0 + k_i
                    if 0 <= cc < w and 1 <= slr < h:
                        fade = 1.0 - (k_i / max(1, sllen))
                        ch = "━" if k_i < 2 else ("─" if k_i < sllen - 2 else "·")
                        put(slr, cc, ch, _lerp_rgb((24, 30, 56), lcol, fade * 0.65), shake=False)

        pulse_f = 0.5 + 0.5 * math.sin(self.stride_t * 9.0)

        # Elevated neon sky-rails (multi-tier platforms; deck sits 1 row below runner feet at elev!)
        for rx, rw, elev, tier in self.rails:
            x0, x1 = int(round(rx)), int(round(rx + rw))
            rr = self.ground - elev + 1
            if not (2 <= rr <= self.ground):
                continue
            rail_rgb = (255, 85, 225) if tier == 2 else (60, 230, 255)
            rail_bg = (32, 14, 48) if tier == 2 else (14, 34, 56)
            add_glow(rr, (x0 + x1) // 2, rail_rgb, 1, max(3, rw // 2 + 1), 0.16)
            for cc in range(max(0, x0), min(w, x1)):
                if cc == x0:
                    ch = "╞"
                elif cc == x1 - 1:
                    ch = "╡"
                elif (cc - x0) % 4 == 2:
                    ch = "╦"
                else:
                    ch = "═"
                put(rr, cc, ch, _lerp_rgb(rail_rgb, (235, 255, 255), 0.35 if ch == "╦" else 0.0), bg_override=rail_bg)
                # Faint support strut glow one cell below node
                if ch == "╦" and rr + 1 < self.ground and chars[rr + 1][cc] == " ":
                    put(rr + 1, cc, "╵", _lerp_rgb((18, 22, 42), rail_rgb, 0.35))

        # Smooth RGB-fading afterimage trail
        for tx, tr, ttl, mttl, rgb in self.trail:
            frac = ttl / max(0.01, mttl)
            col = _lerp_rgb((24, 34, 58), rgb, frac)
            put(tr, int(round(tx)), "▓" if frac > 0.6 else ("▒" if frac > 0.3 else "░"), col)
            add_glow(tr, int(round(tx)), rgb, 1, 2, 0.16 * frac)

        # Spinning golden & high-altitude cyan-gold shards
        g_ch = "◆" if int(self.stride_t * 6) % 2 == 0 else "◇"
        for gx, grow, high_bonus in self.gems:
            gc = int(round(gx))
            if high_bonus:
                g_col = _lerp_rgb((95, 240, 255), (255, 250, 175), pulse_f)
                add_glow(grow, gc, (85, 235, 255), 1, 3, 0.24 + 0.10 * pulse_f)
                put(grow, gc, "❖" if int(self.stride_t * 7) % 2 == 0 else "◆", g_col)
            else:
                g_col = _lerp_rgb((255, 200, 50), (255, 250, 175), pulse_f)
                add_glow(grow, gc, (255, 195, 40), 1, 3, 0.22 + 0.10 * pulse_f)
                put(grow, gc, g_ch, g_col)

        # High-contrast glowing obstacles & wet-pavement ground reflections
        reflect = {}
        for ox, kind, elev in self.obstacles:
            c = int(round(ox))
            r_base = self.ground - elev
            if kind == "spike":
                add_glow(r_base, c, (255, 38, 72), 2, 4, 0.28 + 0.08 * pulse_f)
                tip_col = _lerp_rgb((255, 45, 78), (255, 165, 150), pulse_f)
                put(r_base, c - 1, "◢", (235, 38, 68))
                put(r_base, c, "▲", tip_col)
                put(r_base, c + 1, "◣", (235, 38, 68))
                if elev == 0:
                    for dc in (-2, -1, 0, 1, 2):
                        reflect[c + dc] = ((255, 45, 75) if abs(dc) <= 1 else (120, 24, 42), "╩" if abs(dc) <= 1 else None)
                    if c - 4 > self.player_x + 2:
                        reflect.setdefault(c - 4, ((255, 215, 70), "▴"))
            elif kind == "wall":
                add_glow(max(1, r_base - 1), c, (255, 75, 45), 2, 3, 0.28)
                top_c = _lerp_rgb((255, 130, 45), (255, 210, 95), pulse_f)
                put(max(1, r_base - 1), c, "▐", top_c)
                put(max(1, r_base - 1), c + 1, "▓", (255, 55, 70))
                put(r_base, c, "▐", (240, 45, 65))
                put(r_base, c + 1, "█", (215, 32, 58))
                if elev == 0:
                    reflect[c] = ((255, 65, 65), "╩")
                    reflect[c + 1] = ((255, 65, 65), "╩")
            elif kind == "drone":
                dr = max(1, r_base - 1)
                add_glow(dr, c, (255, 45, 215), 2, 4, 0.26)
                core_c = _lerp_rgb((255, 60, 225), (255, 220, 255), pulse_f)
                put(dr, c - 1, "◄", (230, 85, 255))
                put(dr, c, "◉" if pulse_f > 0.5 else "◈", core_c)
                put(dr, c + 1, "►", (230, 85, 255))
                for k_i in range(2, 6):
                    sc = c - k_i
                    if sc > self.player_x + 2 and 0 <= sc < w and chars[dr][sc] == " ":
                        fade = 1.0 - (k_i - 2) / 4.5
                        put(dr, sc, "·", (_clamp(240 * fade), _clamp(45 * fade), _clamp(125 * fade)))
            elif kind == "pad":
                add_glow(r_base, c, (45, 255, 120), 2, 4, 0.30 + 0.10 * pulse_f)
                pad_c = _lerp_rgb((55, 235, 115), (190, 255, 200), pulse_f)
                put(r_base, c - 1, "▄", (45, 220, 105))
                put(r_base, c, "▲", pad_c)
                put(r_base, c + 1, "▄", (45, 220, 105))
                if elev == 0:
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

        # Half-block TrueColor Cyber-Runner with visor, neon aura & Plasma Dash Shockwave
        px = self.player_x
        r_low = max(1, min(self.ground, self.ground - int(round(self.y))))
        r_top = max(1, r_low - 1)
        aura = (145, 255, 255) if self.dash_t > 0 else (
            (255, 215, 75) if fever else ((255, 195, 70) if self.boost_flash > 0 else (45, 235, 255))
        )
        body_c = (200, 255, 255) if self.dash_t > 0 else ((255, 245, 160) if fever else (65, 240, 255))
        visor_c = (255, 255, 255)

        if self.crash_timer > 0:
            add_glow(r_low, px, (255, 50, 70), 2, 5, 0.55)
            for i, ch in enumerate("✦✕✦"):
                put(r_low, px - 1 + i, ch, (255, 235, 180) if i == 1 else (255, 60, 85))
        elif self.dash_t > 0:
            df = self.dash_t / 0.30
            add_glow(r_low, px + 2, (95, 245, 255), 2, 6, 0.50 * df)
            put(r_top, px - 2, "═", (75, 210, 255))
            put(r_top, px - 1, "━", (150, 250, 255))
            put(r_top, px, "▀", visor_c, bg_override=body_c)
            put(r_top, px + 1, "▶", (255, 255, 255))
            put(r_top, px + 2, "╲", (165, 255, 255))
            put(r_top, px + 3, "▶", (255, 245, 150))
            put(r_low, px - 2, "─", (55, 175, 245))
            put(r_low, px - 1, "═", (110, 240, 255))
            put(r_low, px, "▀", body_c)
            put(r_low, px + 1, "═", (165, 255, 255))
            put(r_low, px + 2, "╱", (145, 250, 255))
            put(r_low, px + 3, "✦", (255, 255, 210))
            if self.y <= 0.2:
                for dc in (-1, 0, 1, 2, 3):
                    reflect[px + dc] = ((125, 250, 255), None)
        elif self.duck_timer > 0 and self.on_surface:
            add_glow(r_low, px, (255, 195, 60), 1, 4, 0.30)
            put(r_low, px - 2, "·", (255, 200, 65))
            put(r_low, px - 1, "▄", body_c)
            put(r_low, px, "▄", body_c)
            put(r_low, px + 1, "▀", visor_c, bg_override=body_c)
            if self.y <= 0.15:
                reflect.setdefault(px, (aura, None))
        elif not self.on_surface and self.y > 0.15:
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
            add_glow(r_low, px, aura, 2, 4, 0.25)
            stride = int(self.stride_t * 14) % 4
            low_sp = ("▀▛▘", "▀▚▖", "▀▜▖", "▀▞▘")[stride]
            put(r_top, px - 1, "▄", body_c)
            put(r_top, px, "▀", visor_c, bg_override=body_c)
            put(r_top, px + 1, "▄", body_c)
            for i, ch in enumerate(low_sp):
                put(r_low, px - 1 + i, ch, body_c)
            if self.y <= 0.15:
                for dc in (-1, 0, 1):
                    reflect.setdefault(px + dc, (aura, None))

        # Floating popups
        for pop_x, pop_r, txt, ttl, rgb in self.popups:
            ri = max(1, min(h - 1, int(round(pop_r))))
            ci = int(round(pop_x))
            fade = min(1.0, ttl * 2.2)
            col = _lerp_rgb((35, 42, 65), rgb, fade)
            for i, ch in enumerate(txt):
                put(ri, ci + i, ch, col, shake=False)

        # Clean unshaken Top HUD (row 0)
        spd_x = self.speed / 26.0
        d_fill = int(round(self.dash_charge * 5))
        dash_ready = self.dash_charge >= 0.99
        dash_tag = "DASH RDY!" if dash_ready else f"DASH {'━' * d_fill}{'─' * (5 - d_fill)}"
        left_tag = "FEVER OVERDRIVE" if fever else ("AUTO DEMO" if self.auto_mode else f"SPD {spd_x:.1f}x")
        left_rgb = (255, 215, 75) if fever else ((90, 195, 235) if self.auto_mode else (115, 215, 245))
        for i, ch in enumerate(left_tag):
            put(0, 1 + i, ch, left_rgb, shake=False)

        hud = f"{'x' + str(self.combo) + ' · ' if self.combo > 1 else ''}SCORE {int(self.score):05d}"
        hud_rgb = (255, 235, 100) if self.combo > 1 else (235, 200, 95)
        hx = max(len(left_tag) + 3, w - len(hud) - 1)
        mx = len(left_tag) + 3
        if mx + len(dash_tag) + 2 < hx:
            for i, ch in enumerate(dash_tag):
                if dash_ready:
                    dcol = _lerp_rgb((95, 240, 255), (235, 255, 255), pulse_f)
                elif i < 5:
                    dcol = (130, 170, 210)
                elif i < 5 + d_fill:
                    dcol = (85, 235, 255)
                else:
                    dcol = (48, 62, 92)
                put(0, mx + i, ch, dcol, shake=False)
        for i, ch in enumerate(hud):
            put(0, hx + i, ch, hud_rgb, shake=False)

        # Emit optimal 24-bit TrueColor ANSI rows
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
                        if fg is None:
                            codes.append("39")
                        else:
                            codes.append(f"38;2;{_clamp(fg[0])};{_clamp(fg[1])};{_clamp(fg[2])}")
                        cur_fg = fg
                    out.append(f"\x1b[{';'.join(codes)}m")
                out.append(ch)
            out.append("\x1b[0m")
            rows.append("".join(out))

        # Wet neon cyber-pavement ground rail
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
                fg = (_clamp(ref_rgb[0]), _clamp(ref_rgb[1]), _clamp(ref_rgb[2]))
                bg = (fg[0] // 5, fg[1] // 5, fg[2] // 5)
            elif (c + shift) % 10 == 0:
                ch = "▀"
                fg = (110, 250, 255) if self.dash_t > 0 else ((255, 215, 75) if fever else (70, 230, 255))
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
