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
    TITLE = "GEOMETRY DASH"
    CONTROLS = "[Space/↑] Прыжок / Орб / Полёт · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # dynamic 7..20 rows
        self.sfx = sfx
        self.ground = height - 1
        self.ceil_y = float(max(3, height - 4))
        self.px = min(16, max(10, width // 7))
        self.y = 0.0
        self.vy = 0.0
        self.on_ground = True
        self.coyote_t = 0.0
        self.jump_buf_t = 0.0
        self.rot_phase = 0.0

        # GD modes: "cube" | "wave" (ship/wave flight), grav_dir: 1 (floor) | -1 (ceiling)
        self.mode = "cube"
        self.grav_dir = 1
        self.spawn_mode = "cube"
        self.spawn_grav = 1
        self.pat_idx = 0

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
        self.portal_flash_t = 0.0
        self.portal_flash_rgb = (255, 70, 230)
        self.crash_timer = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 220
        self.auto_mode = True
        self.ever_played = False
        self.last_input_t = 0.0
        self.crashed_after_done = False
        self.track_phase = 0.0
        self.t = 0.0

        # blocks: [x, w, y_bot, y_top]
        self.blocks = []
        # spikes: [x, y, dir]  dir: 1 (upward) | -1 (ceiling downward)
        self.spikes = []
        # orbs: [x, y, used, kind]  kind: "gold" | "cyan"
        self.orbs = []
        # pads: [x, y, dir]
        self.pads = []
        # portals: [x, y_mid, kind, triggered]  kind: "grav_inv"|"grav_norm"|"wave"|"cube"
        self.portals = []
        # particles: [x, y, vx, vy, ch, ttl, max_ttl, rgb0, rgb1]
        self.particles = []
        self.popups = []
        # trail: [x, y, ttl, max_ttl, rgb]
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
        self.mode = "cube"
        self.grav_dir = 1
        self.spawn_mode = "cube"
        self.spawn_grav = 1
        self.pat_idx = 0
        self.progress = 0.0
        self.speed = 27.0
        self.trail = []
        self.portals = []

        if self.h >= 12:
            # Tall showcase opener: launch pad -> stepped towers -> golden orb chain -> Gravity Flip portal!
            b1_x = float(max(32, min(self.w - 36, 40)))
            self.spikes = [
                [float(max(22, b1_x - 14)), 0, 1],
                [b1_x + 9.5, 0, 1],
            ]
            self.pads = [[b1_x - 3.5, 0, 1]]
            self.blocks = [
                [b1_x, 8, 0, 3],
                [b1_x + 12, 9, 0, min(5, int(self.ceil_y) - 2)],
            ]
            self.orbs = [
                [b1_x + 10.0, 4.4, False, "gold"],
            ]
            self.next_pattern = b1_x + 26.0
        else:
            self.blocks = [
                [float(max(36, min(self.w - 30, 44))), 8, 0, 2],
            ]
            self.spikes = [
                [float(max(24, min(self.w - 44, 28))), 0, 1],
                [float(max(50, min(self.w - 14, 58))), 0, 1],
            ]
            self.orbs = [
                [float(max(51, min(self.w - 12, 59))), 2.8, False, "gold"],
            ]
            self.pads = [
                [float(max(32, min(self.w - 34, 40))), 0, 1],
            ]
            self.next_pattern = float(max(64, self.w + 2))

    def _sparks(self, x, y, count, rgb0, rgb1=(90, 20, 45), chs=("✦", "✧", "*", "▪", "▫")):
        for _ in range(count):
            ttl = random.uniform(0.22, 0.55)
            self.particles.append([
                x + random.uniform(-1.0, 1.0),
                y + random.uniform(0.0, 1.3),
                random.uniform(-16.0, 12.0),
                random.uniform(-4.0, 12.0),
                random.choice(chs),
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

        # Ship / Wave flight tap-thrust
        if self.mode == "wave":
            self.vy = 13.8
            self.on_ground = False
            self.jump_buf_t = 0.0
            self._sparks(self.px - 1.5, self.y + 0.3, 4, (255, 235, 110), (255, 115, 35))
            if from_user:
                self.sfx.play("jump")
            return True

        # 1. Check glowing jump orbs ◎ first (generous rhythm window!)
        for orb in self.orbs:
            if not orb[2] and abs(orb[0] - self.px) <= 4.6 and abs(orb[1] - (self.y + 0.9)) <= 2.5:
                orb[2] = True
                if orb[3] == "cyan":
                    # Gravity-flipping cyan orb!
                    self.grav_dir *= -1
                    self.vy = 14.5 * self.grav_dir
                    ocol = (95, 250, 255)
                    lbl = "FLIP ORB!"
                else:
                    self.vy = 18.8 * self.grav_dir
                    ocol = (255, 240, 105)
                    lbl = "ORB!"
                self.on_ground = False
                self.coyote_t = 0.0
                self.jump_buf_t = 0.0
                self.hitstop_t = 0.036
                self._shake(0.11, 0.9)
                self.orb_ring_t = 0.24
                self.orb_ring_pos = (orb[0], orb[1])
                self.border_flash = 0.16
                self.border_flash_col = 51 if orb[3] == "cyan" else 226
                self._sparks(orb[0], orb[1], 10, (255, 250, 165), (255, 130, 30))
                if from_user:
                    self.sfx.play("boost")
                    self._popup(self.px + 2, max(1, self.ground - int(round(self.y)) - 2), lbl, ocol)
                return True

        # 2. Ground / Ceiling or Coyote-Time jump
        if self.on_ground or self.coyote_t > 0.0:
            self.vy = 18.4 * self.grav_dir
            self.on_ground = False
            self.coyote_t = 0.0
            self.jump_buf_t = 0.0
            self._sparks(self.px - 1, self.y + (0.0 if self.grav_dir > 0 else 1.5), 5, (140, 255, 255), (30, 120, 220))
            if from_user:
                self.sfx.play("jump")
            return True
        return False

    def _spawn_pattern(self, start_x):
        self.pat_idx += 1
        tall = self.h >= 11
        max_h = max(3, min(6, int(self.ceil_y) - 2))

        # --- SHIP / WAVE FLIGHT TUNNEL PATTERNS (tall viewports only) ---
        if self.spawn_mode == "wave":
            if self.pat_idx % 3 == 0:
                # Return to Cube portal!
                mid_y = self.ceil_y * 0.5
                self.portals.append([start_x + 4.0, mid_y, "cube", False])
                self.spawn_mode = "cube"
                self.spawn_grav = 1
                return 22.0
            # Floating neon laser gate pillars with generous safe vertical corridor
            gap_h = max(4, min(6, int(self.ceil_y * 0.50)))
            gap_bot = random.randint(1, max(1, int(self.ceil_y) - gap_h))
            gap_top = gap_bot + gap_h
            if gap_bot >= 1:
                self.blocks.append([start_x + 4.0, 5, 0, gap_bot])
            if gap_top < int(self.ceil_y) + 1:
                self.blocks.append([start_x + 4.0, 5, gap_top, int(self.ceil_y) + 2])
            # Second staggered gate
            gap_bot2 = max(1, min(int(self.ceil_y) - gap_h, gap_bot + random.choice([-2, 2])))
            gap_top2 = gap_bot2 + gap_h
            if gap_bot2 >= 1:
                self.blocks.append([start_x + 22.0, 5, 0, gap_bot2])
            if gap_top2 < int(self.ceil_y) + 1:
                self.blocks.append([start_x + 22.0, 5, gap_top2, int(self.ceil_y) + 2])
            return 38.0

        # --- INVERTED CEILING GRAVITY PATTERNS (tall viewports only) ---
        if self.spawn_grav == -1:
            ceil_sp_y = int(self.ceil_y) + 1
            if self.pat_idx % 3 == 0:
                # Return to normal floor gravity portal!
                self.portals.append([start_x + 4.0, self.ceil_y * 0.55, "grav_norm", False])
                self.spawn_grav = 1
                return 24.0
            pat = random.choice(["ceil_spikes", "ceil_orb_vault", "ceil_step"])
            if pat == "ceil_spikes":
                self.spikes.append([start_x + 2.0, ceil_sp_y, -1])
                self.spikes.append([start_x + 4.5, ceil_sp_y, -1])
                self.spikes.append([start_x + 17.0, ceil_sp_y, -1])
                return 28.0
            if pat == "ceil_orb_vault":
                for i in range(3):
                    self.spikes.append([start_x + 2.0 + i * 2.5, ceil_sp_y, -1])
                self.orbs.append([start_x + 6.0, max(2.5, self.ceil_y - 2.6), False, "gold"])
                return 26.0
            # Ceiling suspended drop slab
            slab_bot = max(3, int(self.ceil_y) - 2)
            self.blocks.append([start_x + 4.0, 10, slab_bot, int(self.ceil_y) + 2])
            self.spikes.append([start_x + 18.0, ceil_sp_y, -1])
            return 30.0

        # --- NORMAL GRAVITY CUBE PATTERNS ---
        # Periodically introduce Gravity Flip or Ship/Wave Flight Portals on tall screens!
        if tall and self.pat_idx % 4 == 2:
            portal_kind = "grav_inv" if (self.pat_idx // 4) % 2 == 0 else "wave"
            self.portals.append([start_x + 4.0, min(self.ceil_y - 1.5, 3.0), portal_kind, False])
            if portal_kind == "grav_inv":
                self.spawn_grav = -1
            else:
                self.spawn_mode = "wave"
            return 22.0

        choices = ["spike_pair", "staircase", "orb_pit", "pad_vault", "platform_hop"]
        if tall:
            choices.extend(["sky_towers", "orb_chain"])
        pat = random.choice(choices)

        if pat == "spike_pair":
            self.spikes.append([start_x, 0, 1])
            self.spikes.append([start_x + 2.5, 0, 1])
            return 22.0
        if pat == "staircase":
            h1, h2, h3 = 1, min(3, max_h), min(5 if tall else 3, max_h)
            self.blocks.append([start_x, 7, 0, h1])
            self.blocks.append([start_x + 11, 8, 0, h2])
            self.spikes.append([start_x + 8.5, 0, 1])
            self.blocks.append([start_x + 23, 8, 0, h3])
            self.spikes.append([start_x + 20.5, 0, 1])
            return 41.0
        if pat == "sky_towers":
            # Tall 2 -> 4 -> 5 stepped neon towers with high floating bridge!
            t1 = 2
            t2 = min(4, max_h)
            t3 = min(5, max_h)
            self.pads.append([start_x - 2.0, 0, 1])
            self.blocks.append([start_x + 3.0, 8, 0, t1])
            self.spikes.append([start_x + 12.5, 0, 1])
            self.blocks.append([start_x + 15.0, 8, 0, t2])
            self.orbs.append([start_x + 25.5, float(t2) + 1.8, False, "gold"])
            self.blocks.append([start_x + 29.0, 10, max(0, t3 - 2), t3])
            self.spikes.append([start_x + 25.0, 0, 1])
            self.spikes.append([start_x + 27.5, 0, 1])
            return 48.0
        if pat == "orb_chain":
            # Ascending multi-orb chain across a spike canyon!
            for i in range(7):
                self.spikes.append([start_x + i * 2.5, 0, 1])
            o1 = 2.6
            o2 = min(self.ceil_y - 1.5, 5.2)
            o3 = min(self.ceil_y - 1.0, 7.6)
            self.orbs.append([start_x + 3.0, o1, False, "gold"])
            self.orbs.append([start_x + 9.5, o2, False, "gold"])
            if self.h >= 15:
                self.orbs.append([start_x + 16.0, o3, False, "gold"])
                self.blocks.append([start_x + 21.0, 9, max(0, int(o3) - 3), min(max_h + 1, int(o3) - 1)])
                return 38.0
            self.blocks.append([start_x + 16.5, 9, 0, min(4, max_h)])
            return 34.0
        if pat == "orb_pit":
            for i in range(4):
                self.spikes.append([start_x + i * 2.5, 0, 1])
            self.orbs.append([start_x + 4.5, 2.7, False, "gold"])
            self.blocks.append([start_x + 13, 7, 0, 2])
            return 30.0
        if pat == "pad_vault":
            self.pads.append([start_x, 0, 1])
            for i in range(3):
                self.spikes.append([start_x + 4.5 + i * 2.5, 0, 1])
            self.blocks.append([start_x + 14, 9, 0, min(4 if tall else 3, max_h)])
            return 34.0
        self.blocks.append([start_x, 10, 0, 2])
        self.spikes.append([start_x + 4.5, 2, 1])
        self.pads.append([start_x - 3.5, 0, 1])
        return 26.0

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.orb_ring_t = max(0.0, self.orb_ring_t - dt)
        self.portal_flash_t = max(0.0, self.portal_flash_t - dt)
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
            (tx - self.speed * dt * 0.65, ty, ttl - dt, mttl, rgb)
            for tx, ty, ttl, mttl, rgb in self.trail if ttl - dt > 0 and tx >= 0
        ]

        if self.crash_timer > 0:
            self.crash_timer = max(0.0, self.crash_timer - dt)
            if self.crash_timer == 0 and not (download_done and self.crashed_after_done):
                self._reset_course()
            return

        # Smart Autopilot preview (handles Cube, Inverted Ceiling Gravity, Orbs, AND Ship/Wave Flight!)
        if self.auto_mode:
            if self.mode == "wave":
                # Find upcoming gate corridor center
                target_y = self.ceil_y * 0.5
                ahead_low = [b[3] for b in self.blocks if -2.0 <= b[0] - self.px <= 14.0 and b[2] == 0]
                ahead_high = [b[2] for b in self.blocks if -2.0 <= b[0] - self.px <= 14.0 and b[2] > 0]
                lo = max(ahead_low) if ahead_low else 1.0
                hi = min(ahead_high) - 2.0 if ahead_high else (self.ceil_y - 1.0)
                target_y = (lo + hi) * 0.5
                if self.y < target_y - 0.35 and self.vy < 4.5:
                    self._try_jump(False)
            else:
                for orb in self.orbs:
                    if not orb[2] and abs(orb[0] - self.px) <= 2.8 and abs(orb[1] - (self.y + 0.9)) <= 2.3:
                        self._try_jump(False)
                        break
                if self.on_ground:
                    for sx, sy, sdir in self.spikes:
                        if 1.8 <= sx - self.px <= 6.2:
                            if sdir == 1 and self.grav_dir == 1 and abs(sy - self.y) <= 0.8:
                                self._try_jump(False)
                                break
                            if sdir == -1 and self.grav_dir == -1 and abs(sy - (self.y + 1.0)) <= 1.2:
                                self._try_jump(False)
                                break
                    for bx, bw, bbot, btop in self.blocks:
                        if 1.8 <= bx - self.px <= 6.2:
                            if self.grav_dir == 1 and self.y < btop - 0.1 and self.y + 1.8 > bbot:
                                self._try_jump(False)
                                break
                            if self.grav_dir == -1 and self.y + 1.8 > bbot + 0.1 and self.y < btop:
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

        # Physics
        prev_y = self.y
        if self.mode == "wave":
            self.vy -= 34.0 * dt
            self.vy = max(-15.0, min(15.0, self.vy))
            self.y += self.vy * dt
            self.on_ground = False
            if self.y <= 0.0:
                self.y = 0.0
                self.vy = max(0.0, self.vy)
            elif self.y >= self.ceil_y:
                self.y = self.ceil_y
                self.vy = min(0.0, self.vy)
        else:
            self.vy -= 52.0 * self.grav_dir * dt
            self.y += self.vy * dt
            self.on_ground = False
            if self.grav_dir == 1:
                if self.y <= 0.0:
                    self.y = 0.0
                    self.vy = 0.0
                    self.on_ground = True
                elif self.y > self.ceil_y:
                    self.y = self.ceil_y
                    self.vy = min(0.0, self.vy)
            else:
                if self.y >= self.ceil_y:
                    self.y = self.ceil_y
                    self.vy = 0.0
                    self.on_ground = True
                elif self.y < 0.0:
                    self.y = 0.0
                    self.vy = max(0.0, self.vy)

        if not self.on_ground and self.mode == "cube":
            self.rot_phase += dt * 13.5 * self.grav_dir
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

        # Glowing ribbon trail behind cube / wave ship
        tr_rgb = (255, 225, 75) if self.mode == "wave" else ((255, 85, 235) if self.grav_dir < 0 else (65, 240, 255))
        if len(self.trail) < 10 and (not self.trail or abs(self.trail[-1][0] - (self.px - 1.5)) > 0.85):
            self.trail.append((float(self.px - 1.5), self.y, 0.24, 0.24, tr_rgb))

        self.blocks = [[b[0] - move, b[1], b[2], b[3]] for b in self.blocks if b[0] + b[1] - move > -4]
        self.spikes = [[s[0] - move, s[1], s[2]] for s in self.spikes if s[0] - move > -4]
        self.orbs = [[o[0] - move, o[1], o[2], o[3]] for o in self.orbs if o[0] - move > -4]
        self.pads = [[p[0] - move, p[1], p[2]] for p in self.pads if p[0] - move > -4]
        self.portals = [[pt[0] - move, pt[1], pt[2], pt[3]] for pt in self.portals if pt[0] - move > -4]

        self.next_pattern -= move
        if self.next_pattern <= self.w + 6:
            sx = max(float(self.w + 4), self.next_pattern)
            adv = self._spawn_pattern(sx)
            self.next_pattern = sx + adv

        # Check Portals!
        for pt in self.portals:
            if not pt[3] and abs(pt[0] - self.px) <= 2.2:
                pt[3] = True
                kind = pt[2]
                self.hitstop_t = 0.032
                self._shake(0.14, 1.0)
                self.portal_flash_t = 0.26
                if kind == "grav_inv":
                    self.mode = "cube"
                    self.grav_dir = -1
                    self.vy = max(self.vy, 11.0)
                    self.on_ground = False
                    self.portal_flash_rgb = (255, 70, 230)
                    self.border_flash = 0.22
                    self.border_flash_col = 201
                    self._sparks(pt[0], self.y + 0.8, 12, (255, 125, 250), (140, 25, 195))
                    if not self.auto_mode:
                        self.sfx.play("boost")
                        self._popup(self.px + 2, max(2, self.ground - int(round(self.y)) - 1), "GRAVITY FLIP!", (255, 110, 245))
                elif kind == "grav_norm":
                    self.mode = "cube"
                    self.grav_dir = 1
                    self.vy = min(self.vy, -10.0)
                    self.on_ground = False
                    self.portal_flash_rgb = (65, 240, 255)
                    self.border_flash = 0.20
                    self.border_flash_col = 51
                    self._sparks(pt[0], self.y + 0.8, 12, (130, 255, 255), (35, 130, 230))
                    if not self.auto_mode:
                        self.sfx.play("boost")
                        self._popup(self.px + 2, max(2, self.ground - int(round(self.y)) - 1), "NORMAL GRAV!", (95, 245, 255))
                elif kind == "wave":
                    self.mode = "wave"
                    self.grav_dir = 1
                    self.vy = 6.0
                    self.portal_flash_rgb = (255, 225, 75)
                    self.border_flash = 0.22
                    self.border_flash_col = 226
                    self._sparks(pt[0], self.y + 0.8, 12, (255, 245, 140), (255, 120, 35))
                    if not self.auto_mode:
                        self.sfx.play("boost")
                        self._popup(self.px + 2, max(2, self.ground - int(round(self.y)) - 1), "SHIP FLIGHT!", (255, 235, 95))
                elif kind == "cube":
                    self.mode = "cube"
                    self.grav_dir = 1
                    self.portal_flash_rgb = (85, 245, 175)
                    self.border_flash = 0.20
                    self.border_flash_col = 82
                    self._sparks(pt[0], self.y + 0.8, 10, (125, 255, 180), (35, 165, 110))
                    if not self.auto_mode:
                        self.sfx.play("boost")
                        self._popup(self.px + 2, max(2, self.ground - int(round(self.y)) - 1), "CUBE MODE!", (115, 255, 175))

        # Solid platform landing vs front-wall collision
        hit = False
        cube_l, cube_r = self.px - 1.1, self.px + 1.1
        cube_h = 1.1 if self.mode == "wave" else 1.7
        for bx, bw, bbot, btop in self.blocks:
            if cube_r >= bx and cube_l <= bx + bw:
                if self.mode == "cube" and self.grav_dir == 1:
                    if prev_y >= btop - 0.42 and self.y <= btop and self.vy <= 0:
                        self.y = float(btop)
                        self.vy = 0.0
                        self.on_ground = True
                    elif self.y < btop - 0.45 and self.y + cube_h > bbot + 0.30:
                        hit = True
                        break
                elif self.mode == "cube" and self.grav_dir == -1:
                    if prev_y + 1.8 <= bbot + 0.45 and self.y + 1.8 >= bbot and self.vy >= 0:
                        self.y = max(0.0, float(bbot) - 1.8)
                        self.vy = 0.0
                        self.on_ground = True
                    elif self.y < btop - 0.35 and self.y + cube_h > bbot + 0.45:
                        hit = True
                        break
                else:
                    # Ship/Wave mode: colliding with gate pillar crashes!
                    if self.y < btop - 0.25 and self.y + cube_h > bbot + 0.25:
                        hit = True
                        break

        # Launch pads
        for px_pad, py_pad, pdir in self.pads:
            if abs(px_pad - self.px) <= 2.2 and abs(self.y - py_pad) <= 0.65:
                self.vy = (23.6 if self.h >= 12 else 22.2) * pdir
                self.on_ground = False
                self.hitstop_t = 0.030
                self._shake(0.10, 0.8)
                self._sparks(self.px, self.y, 9, (135, 255, 165), (25, 155, 75))
                if not self.auto_mode:
                    self.sfx.play("boost")
                    self._popup(self.px + 2, max(1, self.ground - int(round(self.y)) - 2), "LAUNCH!", (120, 255, 145))

        # Spike collisions (both floor & ceiling spikes!)
        if not hit:
            for sx, sy, sdir in self.spikes:
                if abs(sx - self.px) <= 1.38:
                    if sdir == 1:
                        if self.y < sy + 0.85 and self.y + cube_h > sy:
                            hit = True
                            break
                    else:
                        if self.y < sy + 0.45 and self.y + 1.75 > sy - 0.45:
                            hit = True
                            break

        if hit:
            if self.auto_mode:
                if self.mode == "wave":
                    self.y = self.ceil_y * 0.5
                    self.vy = 0.0
                elif self.grav_dir == 1:
                    self.y = min(self.ceil_y, max(self.y, 3.0))
                    self.vy = 14.0
                else:
                    self.y = max(1.0, min(self.y, self.ceil_y - 2.5))
                    self.vy = -14.0
            else:
                self.best = max(self.best, int(self.score))
                self.score = 0.0
                self.attempt += 1
                self.crash_timer = 0.44
                self.hitstop_t = 0.050
                self._shake(0.26, 1.5)
                self.border_flash = 0.30
                self.border_flash_col = 196
                self.sfx.play("crash")
                if download_done:
                    self.crashed_after_done = True
                # Detailed geometric cube shatter burst!
                self._sparks(self.px, self.y + 0.8, 18, (125, 250, 255), (25, 90, 210), ("▪", "▫", "◢", "◣", "◤", "◥"))
                self._sparks(self.px, self.y + 0.8, 14, (255, 235, 140), (245, 35, 75), ("◆", "✦", "*", "·"))

    def render(self, use_color):
        w, h = self.w, self.h
        beat = max(0.0, math.sin(self.t * 8.4)) ** 4
        b_add = int(beat * 7)
        inv = self.grav_dir < 0
        wave = self.mode == "wave"
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [
            [
                [
                    _clamp((18 if inv else 10) + r * 0.55 + (b_add if inv else 0)),
                    _clamp((9 if not wave else 13) + r * 0.55),
                    _clamp(22 + r * 1.15 + b_add),
                ]
                if r > 0 else [11, 10, 24]
                for _ in range(w)
            ]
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
                    bgs[r][c] = [_clamp(bg_override[0]), _clamp(bg_override[1]), _clamp(bg_override[2])]

        # Beat-synced subtle synthwave horizon grid (dim & crisp so foreground pops!)
        grid_shift = int(self.track_phase * 0.45)
        g_fg = _lerp_rgb((26, 24, 54), (72, 46, 128) if not inv else (128, 42, 118), 0.35 + 0.55 * beat)
        if use_color:
            r_start = 2 if (inv or wave) else 1
            row_step = 4 if h >= 12 else 3
            for rr in range(r_start, h):
                is_h = (h - 1 - rr) % row_step == 0 and rr > 1
                for cc in range(w):
                    is_v = (cc + grid_shift) % 12 == 0
                    if is_h and is_v:
                        put(rr, cc, "┼", g_fg, shake=False)
                    elif is_h and (cc + grid_shift) % 2 == 0:
                        put(rr, cc, "·", (g_fg[0] // 2 + 8, g_fg[1] // 2 + 6, g_fg[2] // 2 + 12), shake=False)
                    elif is_v and rr % 2 == 0:
                        put(rr, cc, "·", (g_fg[0] // 2 + 8, g_fg[1] // 2 + 6, g_fg[2] // 2 + 12), shake=False)

        # Neon Ceiling Rail when in Inverted Gravity or Ship/Wave Flight (or when ceiling spikes exist!)
        has_ceil = inv or wave or any(s[2] == -1 for s in self.spikes)
        if has_ceil and h >= 9:
            c_shift = int(self.track_phase)
            c_rgb = (255, 80, 225) if inv else (255, 215, 75)
            for cc in range(w):
                tick = (cc + c_shift) % 8 == 0
                put(1, cc, "▄" if use_color else "═", c_rgb if tick else (72, 42, 102), shake=False, bg_override=(18, 12, 34))

        # Subtle cube / wave motion ribbon
        for tx, ty, ttl, mttl, trgb in self.trail:
            frac = ttl / max(0.01, mttl)
            tr = max(2 if has_ceil else 1, min(self.ground, self.ground - int(round(ty))))
            tc = int(round(tx))
            col = _lerp_rgb((28, 36, 75), trgb, frac)
            ch = "━" if (wave and frac > 0.45) else ("═" if frac > 0.55 else ("─" if frac > 0.25 else "·"))
            put(tr, tc, ch, col)
            add_glow(tr, tc, trgb, 1, 2, 0.14 * frac)

        # 3D Beveled glowing neon platforms & multi-elevation towers
        for bx, bw, bbot, btop in self.blocks:
            x0, x1 = int(round(bx)), int(round(bx + bw))
            top_r = max(1, self.ground - btop + 1)
            bot_r = min(self.ground, self.ground - bbot)
            if top_r > bot_r:
                continue
            b_glow = (255, 85, 225) if bbot > 0 else (45, 190, 255)
            edge_top = (255, 140, 245) if bbot > 0 else (120, 245, 255)
            edge_side = (195, 75, 215) if bbot > 0 else (65, 165, 245)
            add_glow(top_r, (x0 + x1) // 2, b_glow, 1, max(3, bw // 2 + 2), 0.16 + 0.08 * beat)
            for c in range(x0, x1):
                for r in range(top_r, bot_r + 1):
                    if r == top_r:
                        ch = "╔" if c == x0 else ("╗" if c == x1 - 1 else "═")
                        put(r, c, ch, edge_top, bg_override=(36, 16, 62) if bbot > 0 else (16, 42, 74))
                    elif r == bot_r and bbot > 0:
                        ch = "╚" if c == x0 else ("╝" if c == x1 - 1 else "═")
                        put(r, c, ch, edge_top, bg_override=(32, 14, 54))
                    else:
                        if c == x0 or c == x1 - 1:
                            put(r, c, "║", edge_side, bg_override=(26, 14, 48) if bbot > 0 else (14, 28, 56))
                        else:
                            grid_ch = "┼" if (c - x0) % 3 == 1 else "─"
                            put(r, c, grid_ch, (82, 44, 132) if bbot > 0 else (42, 95, 165), bg_override=(14, 24, 48))

        pulse_f = 0.5 + 0.5 * math.sin(self.t * 10.0)

        # Gravity Flip Portals (║◎║ cyan/magenta) & Ship/Wave Flight Portals (║◈║ gold)
        for ptx, pty, kind, _trig in self.portals:
            pc = int(round(ptx))
            pr_mid = max(2, min(self.ground - 1, self.ground - int(round(pty))))
            if kind == "grav_inv":
                p_rgb, core_ch = (255, 75, 235), "◎"
            elif kind == "grav_norm":
                p_rgb, core_ch = (70, 240, 255), "◎"
            elif kind == "wave":
                p_rgb, core_ch = (255, 215, 65), "◈"
            else:
                p_rgb, core_ch = (85, 250, 170), "◎"
            add_glow(pr_mid, pc, p_rgb, 3, 4, 0.36 + 0.12 * pulse_f)
            core_rgb = _lerp_rgb(p_rgb, (255, 255, 255), 0.45 + 0.45 * pulse_f)
            for dr in (-2, -1, 0, 1, 2):
                rr = pr_mid + dr
                if (2 if has_ceil else 1) <= rr <= self.ground:
                    put(rr, pc - 1, "║", p_rgb)
                    put(rr, pc, core_ch if dr == 0 else ("◈" if abs(dr) == 1 else "·"), core_rgb)
                    put(rr, pc + 1, "║", p_rgb)

        # Pulsing Jump Orbs ◎ with expanding activation ring!
        for ox, oy, used, okind in self.orbs:
            if used:
                continue
            r = self.ground - int(round(oy))
            c = int(round(ox))
            base_c = (75, 240, 255) if okind == "cyan" else (255, 210, 45)
            add_glow(r, c, base_c, 2, 4, 0.34 + 0.14 * pulse_f)
            orb_c = _lerp_rgb(base_c, (255, 255, 215), pulse_f)
            put(r, c, "◎" if pulse_f > 0.45 else "◉", orb_c)
            put(r, c - 1, "·", base_c)
            put(r, c + 1, "·", base_c)

        if self.orb_ring_t > 0:
            orx, ory = self.orb_ring_pos
            rr = self.ground - int(round(ory))
            rc = int(round(orx))
            add_glow(rr, rc, (255, 245, 130), 2, 5, 0.48 * (self.orb_ring_t / 0.24))

        # Emerald launch pads
        reflect = {}
        for px_pad, py_pad, pdir in self.pads:
            c = int(round(px_pad))
            r = self.ground - int(round(py_pad))
            add_glow(r, c, (55, 255, 125), 2, 4, 0.32 + 0.10 * pulse_f)
            pad_c = _lerp_rgb((55, 235, 115), (195, 255, 205), pulse_f)
            ch = "▲" if pdir > 0 else "▼"
            put(r, c - 1, ch, (45, 220, 105))
            put(r, c, ch, pad_c)
            put(r, c + 1, ch, (45, 220, 105))
            if py_pad == 0:
                for dc in (-1, 0, 1):
                    reflect[c + dc] = ((65, 255, 130), "╩")

        # Crimson neon spikes (upward floor/platform spikes + inverted ceiling spikes!)
        for sx, sy, sdir in self.spikes:
            c = int(round(sx))
            r = self.ground - int(round(sy))
            add_glow(r, c, (255, 38, 78), 2, 3, 0.28 + 0.08 * pulse_f)
            tip_c = _lerp_rgb((255, 45, 82), (255, 175, 160), pulse_f)
            if sdir == 1:
                put(r, c - 1, "◢", (235, 38, 70))
                put(r, c, "▲", tip_c)
                put(r, c + 1, "◣", (235, 38, 70))
                if sy == 0:
                    for dc in (-1, 0, 1):
                        reflect[c + dc] = ((255, 45, 80), "╩")
            else:
                put(r, c - 1, "◥", (235, 38, 70))
                put(r, c, "▼", tip_c)
                put(r, c + 1, "◤", (235, 38, 70))

        # RGB-fading geometric shatter particles
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            frac = 1.0 - ttl / max(0.01, mttl)
            col = _lerp_rgb(rgb0, rgb1, frac)
            pr = self.ground - int(round(py))
            pc = int(round(px))
            put(pr, pc, ch, col)
            if ttl > mttl * 0.45:
                add_glow(pr, pc, rgb0, 1, 2, 0.22 * (1.0 - frac))

        # Iconic TrueColor Rotating Cube OR Ship/Wave Dart!
        if self.crash_timer <= 0:
            r_bot = max(2 if has_ceil else 1, min(self.ground, self.ground - int(round(self.y))))
            r_top = max(1, r_bot - 1)
            c = self.px
            if self.mode == "wave":
                add_glow(r_bot, c, (255, 225, 75), 2, 5, 0.34)
                nose_c = (255, 255, 210)
                wing_c = (255, 205, 65)
                tilt = 1 if self.vy > 2.5 else (-1 if self.vy < -2.5 else 0)
                if tilt > 0:
                    put(r_top, c, "◢", wing_c)
                    put(r_top, c + 1, "▶", nose_c)
                    put(r_bot, c - 1, "╱", (255, 130, 45))
                    put(r_bot, c, "▀", wing_c)
                elif tilt < 0:
                    put(r_top, c - 1, "╲", (255, 130, 45))
                    put(r_top, c, "▄", wing_c)
                    put(r_bot, c, "◥", wing_c)
                    put(r_bot, c + 1, "▶", nose_c)
                else:
                    put(r_bot, c - 1, "═", (255, 155, 50))
                    put(r_bot, c, "█", wing_c)
                    put(r_bot, c + 1, "▶", nose_c)
            else:
                edge_c = (255, 105, 240) if inv else (85, 245, 255)
                inner_bg = (58, 16, 72) if inv else (16, 62, 92)
                add_glow(r_bot, c, edge_c, 2, 4, 0.32)
                frame = int(abs(self.rot_phase)) % 4 if not self.on_ground else 0
                if frame == 0:
                    put(r_top, c - 1, "┏", edge_c, bg_override=inner_bg)
                    put(r_top, c, "◉", (255, 240, 105), bg_override=inner_bg)
                    put(r_top, c + 1, "┓", edge_c, bg_override=inner_bg)
                    put(r_bot, c - 1, "┗", edge_c, bg_override=inner_bg)
                    put(r_bot, c, "▄" if inv else "▀", (255, 225, 85), bg_override=edge_c)
                    put(r_bot, c + 1, "┛", edge_c, bg_override=inner_bg)
                elif frame == 1:
                    put(r_top, c - 1, "◢", edge_c, bg_override=inner_bg)
                    put(r_top, c, "◆", (255, 250, 145), bg_override=inner_bg)
                    put(r_top, c + 1, "◣", edge_c, bg_override=inner_bg)
                    put(r_bot, c - 1, "◥", edge_c, bg_override=inner_bg)
                    put(r_bot, c, "╱", (255, 225, 90), bg_override=inner_bg)
                    put(r_bot, c + 1, "◤", edge_c, bg_override=inner_bg)
                elif frame == 2:
                    put(r_top, c - 1, "╔", edge_c, bg_override=inner_bg)
                    put(r_top, c, "▀", (255, 225, 85), bg_override=edge_c)
                    put(r_top, c + 1, "╗", edge_c, bg_override=inner_bg)
                    put(r_bot, c - 1, "╚", edge_c, bg_override=inner_bg)
                    put(r_bot, c, "❖", (255, 240, 110), bg_override=inner_bg)
                    put(r_bot, c + 1, "╝", edge_c, bg_override=inner_bg)
                else:
                    put(r_top, c - 1, "◤", edge_c, bg_override=inner_bg)
                    put(r_top, c, "╲", (255, 225, 90), bg_override=inner_bg)
                    put(r_top, c + 1, "◥", edge_c, bg_override=inner_bg)
                    put(r_bot, c - 1, "◣", edge_c, bg_override=inner_bg)
                    put(r_bot, c, "◇", (255, 250, 150), bg_override=inner_bg)
                    put(r_bot, c + 1, "◢", edge_c, bg_override=inner_bg)
                if self.y <= 0.15 and not inv:
                    for dc in (-1, 0, 1):
                        reflect.setdefault(c + dc, (edge_c, None))

        # Floating popups
        for pop_x, pop_r, txt, ttl, rgb in self.popups:
            ri = max(1, min(h - 1, int(round(pop_r))))
            ci = int(round(pop_x))
            col = _lerp_rgb((35, 42, 75), rgb, min(1.0, ttl * 2.2))
            for i, ch in enumerate(txt):
                put(ri, ci + i, ch, col, shake=False)

        # Top HUD (Attempt + Mode tag + Progress Rail + Stage & Score)
        mode_tag = "SHIP" if wave else ("INV-G" if inv else "CUBE")
        left_h = f"ATT #{self.attempt} {mode_tag}" if not self.auto_mode else f"AUTO · {mode_tag}"
        for i, ch in enumerate(left_h):
            mcol = (255, 225, 85) if wave else ((255, 110, 245) if inv else ((145, 165, 205) if self.auto_mode else (95, 235, 255)))
            put(0, 1 + i, ch, mcol, shake=False)

        prog_w = 12 if w >= 72 else (8 if w >= 60 else 5)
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

        # Beat-pulsing neon floor rail
        shift = int(self.track_phase)
        if not use_color:
            rows.append("".join((reflect[c][1] or "═") if c in reflect else ("━" if (c + shift) % 8 == 0 else "═") for c in range(w)))
            return rows

        track = []
        cur_fg = None
        cur_bg = None
        beat_c = _lerp_rgb((205, 65, 235) if inv else (115, 75, 235), (255, 145, 255) if inv else (215, 115, 255), beat)
        for c in range(w):
            if c in reflect:
                ref_rgb, ch_ov = reflect[c]
                ch = ch_ov if ch_ov else "▀"
                fg = (_clamp(ref_rgb[0]), _clamp(ref_rgb[1]), _clamp(ref_rgb[2]))
                bg = (fg[0] // 5, fg[1] // 5, fg[2] // 5)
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
