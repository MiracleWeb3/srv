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


# Braille dot bit-map for 2x4 acoustic sonar arcs (U+2800..U+28FF)
_BRAILLE_BITS = (
    (0x01, 0x08),
    (0x02, 0x10),
    (0x04, 0x20),
    (0x40, 0x80),
)


class Game:
    TITLE = "DEPTH://000"
    CONTROLS = "[←→↑↓] Шаг · [Space] Факел/Взрыв · [c/x] Сонар · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # Dynamically scales 7..22+ playfield rows
        self.gh = max(4, height - 1)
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
        self.hitstop_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0

        self._reset_run()

    def _sight_radii(self):
        rx = max(14.5, min(26.0, self.w * 0.24))
        ry = max(3.4, min(7.8, self.gh * 0.44))
        return rx, ry

    def _reset_run(self):
        self.depth = 1
        self.hp = 3
        self.invuln_t = 0.0
        self.score = 0.0
        self.ore_count = 0
        self.torches = 7
        self.face = (1, 0)
        self.phys_t = 0.0
        self.bfs_t = 0.0
        self.auto_t = 0.24
        self.sonar_boost_t = 0.0
        self.particles = []
        self.popups = []
        self._gen_cavern()

    def _gen_cavern(self):
        gh, w = self.gh, self.w
        self.mat = [["#" for _ in range(w)] for _ in range(gh)]
        self.water = [[0.0] * w for _ in range(gh)]
        self.methane = [[0.0] * w for _ in range(gh)]
        self.fire = [[0.0] * w for _ in range(gh)]
        self.steam = [[0.0] * w for _ in range(gh)]
        self.ores = set()
        self.gas_vents = []
        self.water_drips = []

        # Primary winding cavern corridor
        cur_r = gh // 2
        for c in range(1, w - 1):
            if c % 5 == 0:
                cur_r = max(1, min(gh - 2, cur_r + random.choice((-1, 0, 1))))
            self.mat[cur_r][c] = "."
            if cur_r > 0:
                self.mat[cur_r - 1][c] = "."
            if cur_r + 1 < gh and (c % 3 != 0):
                self.mat[cur_r + 1][c] = "."

        # Multi-story upper & lower galleries on tall caverns (gh >= 10)!
        if gh >= 10:
            up_r = max(2, gh // 4)
            lo_r = min(gh - 3, (gh * 3) // 4)
            for c in range(4, w - 4):
                if c % 6 == 0:
                    up_r = max(1, min(gh // 2 - 1, up_r + random.choice((-1, 0, 1))))
                    lo_r = max(gh // 2 + 1, min(gh - 2, lo_r + random.choice((-1, 0, 1))))
                self.mat[up_r][c] = "."
                if up_r > 0:
                    self.mat[up_r - 1][c] = "."
                self.mat[lo_r][c] = "."
                if lo_r + 1 < gh:
                    self.mat[lo_r + 1][c] = "."
            # Connect upper, middle, and lower galleries with vertical shafts!
            for sc in range(max(8, w // 6), w - 6, max(12, w // 4)):
                for rr in range(1, gh - 1):
                    self.mat[rr][sc] = "."
                    if sc + 1 < w - 2:
                        self.mat[rr][sc + 1] = "."

        # Carve wider organic domes & basins
        num_chambers = 4 + (w // 30)
        for ci in range(num_chambers):
            cx = int(w * (0.14 + (ci / max(1, num_chambers)) * 0.74)) + random.randint(-2, 2)
            cx = max(4, min(w - 5, cx))
            cy = random.randint(max(1, gh // 4), max(1, gh - 2))
            rad_x = random.randint(4, 7)
            rad_y = max(2, min(4, gh // 3))
            for rr in range(max(0, cy - rad_y), min(gh, cy + rad_y + 1)):
                for cc in range(max(1, cx - rad_x), min(w - 1, cx + rad_x + 1)):
                    d = math.hypot((cc - cx) / max(1.0, float(rad_x)), (rr - cy) / max(1.0, float(rad_y)))
                    if d <= 1.05:
                        self.mat[rr][cc] = "."

        # Place destructible rubble pillars/supports (keep passages open)
        for c in range(8, w - 8, 9):
            for r in range(1, gh - 1):
                if self.mat[r][c] == "." and random.random() < 0.30:
                    open_rows = sum(1 for rr in range(gh) if self.mat[rr][c] == ".")
                    if open_rows >= 3:
                        self.mat[r][c] = "▒"

        # Player spawn (left) & Exit descent shaft (right)
        self.pr = gh // 2
        self.pc = 2
        for r in range(max(0, self.pr - 1), min(gh, self.pr + 2)):
            for c in range(1, 5):
                self.mat[r][c] = "."

        self.exit_r = gh // 2 if gh < 10 else random.choice((gh // 3, (gh * 2) // 3))
        self.exit_c = w - 3
        for r in range(max(0, self.exit_r - 1), min(gh, self.exit_r + 2)):
            for c in range(w - 5, w - 1):
                self.mat[r][c] = "."

        # Seed flowing blue water basins in lower pockets
        num_water = 2 + (w // 40)
        for wi in range(num_water):
            wc = int(w * (0.24 + (wi / max(1, num_water)) * 0.58)) + random.randint(-3, 3)
            wc = max(6, min(w - 7, wc))
            for dc in range(-4, 5):
                cc = wc + dc
                if 1 <= cc < w - 1:
                    placed = 0
                    for rr in range(gh - 1, -1, -1):
                        if self.mat[rr][cc] == ".":
                            self.water[rr][cc] = random.uniform(0.60, 0.98)
                            placed += 1
                            if placed >= (2 if gh >= 11 else 1):
                                break
            top_open = next((rr for rr in range(gh) if self.mat[rr][wc] == "."), 0)
            self.water_drips.append((top_open, wc))

        # Seed rising green methane gas pockets near cavern ceilings
        num_gas = 3 + (gh // 6)
        for gi in range(num_gas):
            gc = int(w * (0.18 + (gi / max(1, num_gas)) * 0.68)) + random.randint(-2, 2)
            gc = max(7, min(w - 6, gc))
            for dc in range(-4, 5):
                cc = gc + dc
                if 1 <= cc < w - 1:
                    placed = 0
                    for rr in range(0, gh):
                        if self.mat[rr][cc] == ".":
                            self.methane[rr][cc] = random.uniform(0.55, 0.98)
                            placed += 1
                            if placed >= (3 if gh >= 11 else 2):
                                break
            vent_r = next((rr for rr in range(gh - 1, -1, -1) if self.mat[rr][gc] == "."), gh // 2)
            self.gas_vents.append((vent_r, gc))

        # Seed glowing ore veins
        num_ore = 5 + gh // 3
        for _ in range(num_ore):
            for _try in range(24):
                rr = random.randint(0, gh - 1)
                cc = random.randint(6, w - 6)
                if self.mat[rr][cc] == "." and (rr, cc) != (self.pr, self.pc) and (rr, cc) != (self.exit_r, self.exit_c):
                    self.ores.add((rr, cc))
                    break

        # Monsters prowling beyond initial sightline: [r, c, hp, kind, step_cd]
        self.monsters = []
        mon_count = min(9, 2 + self.depth + gh // 5)
        for mi in range(mon_count):
            for _try in range(30):
                rr = random.randint(0, gh - 1)
                cc = random.randint(max(14, w // 3), w - 4)
                if self.mat[rr][cc] == "." and abs(cc - self.pc) > 11:
                    kind = "stalker" if mi % 2 == 0 else "crawler"
                    self.monsters.append([rr, cc, 2 if kind == "stalker" else 1, kind, random.uniform(0.4, 1.1)])
                    break

        self.torches_fly = []
        self.torch_spots = []
        self.bfs_queue = []
        self.shockwaves = []
        self.echoes = []

    def _sparks(self, x, y, count, rgb0, rgb1=(95, 30, 20)):
        for _ in range(count):
            ttl = random.uniform(0.18, 0.46)
            self.particles.append([
                x + random.uniform(-0.8, 0.8),
                y + random.uniform(-0.4, 0.4),
                random.uniform(-16.0, 16.0),
                random.uniform(-6.5, 6.5),
                random.choice(["✦", "✧", "*", "·", "°"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _popup(self, x, y, txt, rgb):
        x = max(1.0, min(float(self.w - len(txt) - 1), float(x)))
        y = max(1.1, min(float(self.h - 1.1), float(y)))
        self.popups.append([x, y, txt, 0.80, rgb])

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

    def _in_sight(self, r, c):
        rx, ry = self._sight_radii()
        dx = (c - self.pc) / rx
        dy = (r - self.pr) / ry
        return (dx * dx + dy * dy) <= 1.0

    def _ignite_cell(self, r, c, from_blast=False):
        if not (0 <= r < self.gh and 0 <= c < self.w):
            return
        if self.mat[r][c] == "#":
            return
        if self.mat[r][c] == "▒":
            self.mat[r][c] = "."
            self._sparks(c, r + 1, 6, (255, 200, 110), (145, 75, 35))
        if self.methane[r][c] > 0.10 or from_blast:
            gas = self.methane[r][c]
            self.methane[r][c] = 0.0
            self.fire[r][c] = max(self.fire[r][c], 0.88 + min(0.5, gas))
            if self.water[r][c] > 0.05:
                self.steam[r][c] = min(1.0, self.steam[r][c] + self.water[r][c])
                self.water[r][c] *= 0.3
            if gas > 0.12:
                self.bfs_queue.append((r, c))

    def _trigger_gas_explosion(self, r, c, from_user=False):
        self._ignite_cell(r, c, from_blast=True)
        for dr in (-1, 0, 1):
            for dc in (-1, 0, 1):
                nr, nc = r + dr, c + dc
                if 0 <= nr < self.gh and 0 <= nc < self.w and self.methane[nr][nc] > 0.10:
                    self.bfs_queue.append((nr, nc))
        self.shockwaves.append([float(c), float(r + 1), 1.0, 0.40, 0.40])
        self.hitstop_t = 0.050
        self._shake(0.28, 1.45)
        self.border_flash = 0.24
        self.border_flash_col = 208
        self._sparks(c, r + 1, 20, (255, 245, 165), (255, 75, 25))
        if from_user or not self.auto_mode:
            self.sfx.play("boost")
            self._popup(c - 4, max(1.2, r + 0.3), "GAS BLAST!", (255, 205, 85))

    def _throw_torch(self, from_user=False):
        if self.torches <= 0:
            self.torches = 3
        else:
            self.torches -= 1
        fx, fy = self.face
        if fx == 0 and fy == 0:
            fx = 1
        self.torches_fly.append([float(self.pc), float(self.pr), fx * 24.0, fy * 11.0, 0.46])
        self._sparks(self.pc, self.pr + 1, 5, (255, 230, 120), (255, 95, 35))
        if from_user:
            self.sfx.play("laser")
        for dr, dc in ((0, 0), (fy, fx), (-1, 0), (0, fx), (-1, fx)):
            nr, nc = self.pr + dr, self.pc + dc
            if 0 <= nr < self.gh and 0 <= nc < self.w and self.methane[nr][nc] > 0.16:
                self._trigger_gas_explosion(nr, nc, from_user=from_user)
                break

    def _ping_sonar(self, from_user=False):
        self.sonar_boost_t = 1.7
        self.shockwaves.append([float(self.pc), float(self.pr + 1), 1.0, 0.44, 0.44])
        for m in self.monsters:
            self.echoes.append([m[0], m[1], 1.0, 1.5, 1.5])
        if from_user:
            self.sfx.play("slowmo")
            self._popup(self.pc + 2, max(1.1, self.pr), "SONAR PING", (125, 225, 255))

    def _try_move(self, dr, dc, from_user=False):
        self.face = (dc, dr)
        nr, nc = self.pr + dr, self.pc + dc
        if not (0 <= nr < self.gh and 0 <= nc < self.w):
            return False
        if self.mat[nr][nc] == "#":
            return False
        if self.mat[nr][nc] == "▒":
            self.mat[nr][nc] = "."
            self._sparks(nc, nr + 1, 6, (215, 190, 145), (95, 75, 55))
            if from_user:
                self.sfx.play("slash")
            return True
        self.pr, self.pc = nr, nc
        if (nr, nc) in self.ores:
            self.ores.remove((nr, nc))
            self.ore_count += 1
            self.score += 65
            self._sparks(nc, nr + 1, 8, (255, 235, 115), (215, 135, 35))
            if from_user or not self.auto_mode:
                self.sfx.play("coin")
                self._popup(nc + 1, max(1.1, nr), "+65 ORE", (255, 225, 95))
        if (nr, nc) == (self.exit_r, self.exit_c):
            self.depth += 1
            pts = 180 + self.depth * 40
            self.score += pts
            self.hp = min(3, self.hp + 1)
            self.torches = min(9, self.torches + 3)
            self.border_flash = 0.24
            self.border_flash_col = 51
            self._sparks(nc, nr + 1, 20, (125, 255, 225), (35, 165, 255))
            if not self.auto_mode:
                self.sfx.play("win")
                self._popup(max(2, nc - 12), max(1.5, nr), f"DEPTH -{self.depth:03d}m +{pts}", (115, 255, 220))
            self._gen_cavern()
        if not self.auto_mode and int(self.score) > self.best:
            self.best = int(self.score)
        return True

    def on_key(self, action):
        self._take_control()
        if self.crash_timer > 0:
            return
        if action == "left":
            self._try_move(0, -1, from_user=True)
        elif action == "right":
            self._try_move(0, 1, from_user=True)
        elif action == "jump":
            self._try_move(-1, 0, from_user=True)
        elif action == "down":
            self._try_move(1, 0, from_user=True)
        elif action == "action":
            self._throw_torch(from_user=True)
        elif action == "slow":
            self._ping_sonar(from_user=True)

    def _step_physics(self):
        gh, w = self.gh, self.w
        for dr, dc in self.water_drips:
            if self.mat[dr][dc] == ".":
                self.water[dr][dc] = min(1.0, self.water[dr][dc] + 0.06)
        for gr, gc in self.gas_vents:
            if self.mat[gr][gc] == "." and self.fire[gr][gc] <= 0.05:
                self.methane[gr][gc] = min(0.96, self.methane[gr][gc] + 0.055)

        # Flowing Blue Water (gravity down, then lateral equalize)
        for r in range(gh - 1, -1, -1):
            for c in range(1, w - 1):
                amt = self.water[r][c]
                if amt < 0.04 or self.mat[r][c] != ".":
                    continue
                if r + 1 < gh and self.mat[r + 1][c] == "." and self.water[r + 1][c] < 0.96:
                    flow = min(amt, (1.0 - self.water[r + 1][c]) * 0.74)
                    self.water[r][c] -= flow
                    self.water[r + 1][c] += flow
                else:
                    for dc in (-1, 1):
                        nc = c + dc
                        if 1 <= nc < w - 1 and self.mat[r][nc] == "." and self.water[r][nc] + 0.05 < self.water[r][c]:
                            flow = (self.water[r][c] - self.water[r][nc]) * 0.28
                            self.water[r][c] -= flow
                            self.water[r][nc] += flow

        # Rising Green Methane (buoyancy upward, then ceiling spread)
        for r in range(gh):
            for c in range(1, w - 1):
                amt = self.methane[r][c]
                if amt < 0.04 or self.mat[r][c] != ".":
                    continue
                if r - 1 >= 0 and self.mat[r - 1][c] == "." and self.methane[r - 1][c] < 0.94:
                    rise = min(amt * 0.56, (0.96 - self.methane[r - 1][c]) * 0.66)
                    self.methane[r][c] -= rise
                    self.methane[r - 1][c] += rise
                else:
                    for dc in (-1, 1):
                        nc = c + dc
                        if 1 <= nc < w - 1 and self.mat[r][nc] == "." and self.methane[r][nc] + 0.06 < self.methane[r][c]:
                            diff = (self.methane[r][c] - self.methane[r][nc]) * 0.22
                            self.methane[r][c] -= diff
                            self.methane[r][nc] += diff

    def _step_bfs_fire(self):
        if not self.bfs_queue:
            return
        next_q = []
        gh, w = self.gh, self.w
        seen = set()
        for r, c in self.bfs_queue:
            for dr, dc in ((-1, 0), (1, 0), (0, -1), (0, 1)):
                nr, nc = r + dr, c + dc
                if not (0 <= nr < gh and 0 <= nc < w) or (nr, nc) in seen:
                    continue
                seen.add((nr, nc))
                if self.mat[nr][nc] == "▒":
                    self.mat[nr][nc] = "."
                    self._sparks(nc, nr + 1, 6, (255, 215, 120), (165, 75, 25))
                elif self.mat[nr][nc] == "." and self.methane[nr][nc] > 0.10:
                    self.methane[nr][nc] = 0.0
                    self.fire[nr][nc] = 1.0
                    next_q.append((nr, nc))
                    self._sparks(nc, nr + 1, 3, (255, 235, 135), (255, 65, 20))
                    if self.water[nr][nc] > 0.05:
                        self.steam[nr][nc] = min(1.0, self.steam[nr][nc] + 0.72)
                        self.water[nr][nc] *= 0.35
        self.bfs_queue = next_q

    def _auto_step(self):
        # Look in 4 cardinal directions for methane pocket to dramatically ignite!
        for dc, dr in ((1, 0), (0, -1), (0, 1), (-1, 0)):
            for step_i in range(2, 8):
                nr = self.pr + dr * step_i
                nc = self.pc + dc * step_i
                if not (0 <= nr < self.gh and 0 <= nc < self.w) or self.mat[nr][nc] == "#":
                    break
                if self.methane[nr][nc] > 0.28:
                    self.face = (dc, dr)
                    self._throw_torch(False)
                    return

        goal_set = set(self.ores) if self.ores else {(self.exit_r, self.exit_c)}
        goal_set.add((self.exit_r, self.exit_c))
        q = [(self.pr, self.pc, None)]
        seen = {(self.pr, self.pc)}
        head = 0
        best_step = None
        while head < len(q):
            r, c, first = q[head]
            head += 1
            if (r, c) in goal_set and first is not None:
                best_step = first
                break
            for dr, dc in ((0, 1), (-1, 0), (1, 0), (0, -1)):
                nr, nc = r + dr, c + dc
                if 0 <= nr < self.gh and 0 <= nc < self.w and (nr, nc) not in seen:
                    if self.mat[nr][nc] != "#" and self.fire[nr][nc] < 0.3:
                        seen.add((nr, nc))
                        q.append((nr, nc, (dr, dc) if first is None else first))
        if best_step is not None:
            self._try_move(best_step[0], best_step[1], False)
        else:
            self._try_move(0, 1, False)

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.invuln_t = max(0.0, self.invuln_t - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.sonar_boost_t = max(0.0, self.sonar_boost_t - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0:
            self.shake_mag = 0.0

        if self.hitstop_t > 0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        self.shockwaves = [
            [s[0], s[1], s[2] + dt * 28.0, s[3] - dt, s[4]]
            for s in self.shockwaves if s[3] - dt > 0
        ]
        self.echoes = [
            [e[0], e[1], e[2], e[3] - dt, e[4]]
            for e in self.echoes if e[3] - dt > 0
        ]
        self.torch_spots = [
            [ts[0], ts[1], ts[2] - dt]
            for ts in self.torch_spots if ts[2] - dt > 0
        ]
        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] < self.w and 1 <= p[1] < self.h
        ]
        self.popups = [
            [p[0], p[1] - dt * 1.15, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]

        if self.crash_timer > 0:
            return

        for r in range(self.gh):
            for c in range(self.w):
                if self.fire[r][c] > 0:
                    self.fire[r][c] = max(0.0, self.fire[r][c] - dt * 1.45)
                if self.steam[r][c] > 0:
                    self.steam[r][c] = max(0.0, self.steam[r][c] - dt * 0.95)

        self.phys_t += dt
        if self.phys_t >= 0.14:
            self.phys_t = 0.0
            self._step_physics()

        self.bfs_t += dt
        if self.bfs_t >= 0.055:
            self.bfs_t = 0.0
            self._step_bfs_fire()

        # Flying torches
        kept_tf = []
        for tf in self.torches_fly:
            tf[0] += tf[2] * dt
            tf[1] += tf[3] * dt
            tf[4] -= dt
            tc, tr = int(round(tf[0])), int(round(tf[1]))
            if not (0 <= tr < self.gh and 0 <= tc < self.w) or self.mat[tr][tc] == "#":
                self.torch_spots.append([max(0, min(self.gh - 1, tr)), max(1, min(self.w - 2, tc)), 2.4])
                continue
            # Check cell and immediate neighbors for methane ignition
            ignited = False
            for dr, dc in ((0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)):
                nr, nc = tr + dr, tc + dc
                if 0 <= nr < self.gh and 0 <= nc < self.w and self.methane[nr][nc] > 0.14:
                    self._trigger_gas_explosion(nr, nc, from_user=not self.auto_mode)
                    ignited = True
                    break
            if ignited:
                continue
            hit_m = False
            for m in self.monsters:
                if abs(m[1] - tc) <= 1 and abs(m[0] - tr) <= 1:
                    m[2] -= 1
                    self._sparks(m[1], m[0] + 1, 8, (255, 225, 115), (255, 65, 35))
                    hit_m = True
                    break
            if hit_m or tf[4] <= 0:
                self.torch_spots.append([tr, tc, 2.4])
                continue
            kept_tf.append(tf)
        self.torches_fly = kept_tf

        # Monsters: fire kills, multi-kill combo, acoustic footprints beyond sightline
        alive_m = []
        blast_kills = 0
        for m in self.monsters:
            mr, mc = m[0], m[1]
            if self.fire[mr][mc] > 0.22:
                m[2] -= 2
            if m[2] <= 0:
                blast_kills += 1
                pts = 120 if m[3] == "stalker" else 85
                self.score += pts
                self._sparks(mc, mr + 1, 12, (255, 240, 140), (255, 75, 45))
                if not self.auto_mode:
                    self.sfx.play("win")
                    self._popup(mc - 3, max(1.1, mr), f"BLAST +{pts}!", (255, 230, 95))
                continue

            m[4] -= dt
            if m[4] <= 0:
                m[4] = 0.65 if m[3] == "stalker" else 0.90
                if not self._in_sight(mr, mc):
                    intensity = 1.0 if m[3] == "stalker" else 0.6
                    self.echoes.append([mr, mc, intensity, 1.25, 1.25])
                dist_p = abs(mc - self.pc) + abs(mr - self.pr) * 2
                if dist_p < 22:
                    dr = 0 if mr == self.pr else (1 if self.pr > mr else -1)
                    dc = 0 if mc == self.pc else (1 if self.pc > mc else -1)
                    cands = [(dr, dc), (0, dc), (dr, 0)]
                else:
                    cands = [random.choice(((0, -1), (0, 1), (-1, 0), (1, 0)))]
                for dr, dc in cands:
                    nr, nc = mr + dr, mc + dc
                    if 0 <= nr < self.gh and 0 <= nc < self.w and self.mat[nr][nc] == "." and self.fire[nr][nc] < 0.2:
                        m[0], m[1] = nr, nc
                        break

            if m[0] == self.pr and m[1] == self.pc and self.invuln_t <= 0:
                if self.auto_mode:
                    self._throw_torch(False)
                    self.invuln_t = 0.9
                else:
                    self.hp -= 1
                    self.invuln_t = 1.05
                    self.hitstop_t = 0.050
                    self._shake(0.25, 1.35)
                    self.border_flash = 0.26
                    self.border_flash_col = 196
                    self._sparks(self.pc, self.pr + 1, 14, (255, 220, 165), (255, 45, 75))
                    if self.hp <= 0:
                        self.best = max(self.best, int(self.score))
                        self.crash_timer = 0.50
                        self.sfx.play("crash")
                        if download_done:
                            self.crashed_after_done = True
                        self._reset_run()
                        return
                    else:
                        self.sfx.play("deflect")
                        self._popup(self.pc + 1, max(1.1, self.pr), f"AMBUSH! HP {self.hp}", (255, 95, 115))
            alive_m.append(m)
        if blast_kills >= 2:
            self.score += 150
            self.hitstop_t = max(self.hitstop_t, 0.055)
            if not self.auto_mode:
                self._popup(self.pc + 2, max(1.2, self.pr), "CHAIN BLAST +150!", (255, 245, 120))
        self.monsters = alive_m

        if self.auto_mode:
            self.auto_t -= dt
            if self.auto_t <= 0:
                self.auto_t = 0.24
                self._auto_step()

        if not self.auto_mode and int(self.score) > self.best:
            self.best = int(self.score)

    def render(self, use_color):
        w, h = self.w, self.h
        gh = self.gh
        rx, ry = self._sight_radii()
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [[[8, 10, 16] if r == 0 else [5, 6, 11] for _ in range(w)] for r in range(h)]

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

        flicker = 0.88 + 0.12 * math.sin(self.t * 17.0)

        # Scaled torchlight radial glow around player and lit torch spots
        add_glow(self.pr + 1, self.pc, (165, 105, 48), int(round(ry)), int(round(rx)), 0.34 * flicker)
        for tr, tc, ttl in self.torch_spots:
            add_glow(tr + 1, tc, (220, 130, 50), 3, 9, 0.38 * min(1.0, ttl))

        wave_tick = int(self.t * 5.0)
        for gr in range(gh):
            sr = gr + 1
            for c in range(w):
                dx = (c - self.pc) / rx
                dy = (gr - self.pr) / ry
                d_pl = math.sqrt(dx * dx + dy * dy)
                vis = max(0.0, 1.0 - d_pl * 0.88)
                for tr, tc, ttl in self.torch_spots:
                    dt_d = math.hypot((c - tc) / 8.5, (gr - tr) / 2.6)
                    if dt_d < 1.0:
                        vis = max(vis, (1.0 - dt_d) * min(1.0, ttl))
                if self.fire[gr][c] > 0.08:
                    vis = 1.0
                if self.sonar_boost_t > 0:
                    vis = max(vis, 0.40)

                mat = self.mat[gr][c]
                if mat == "#":
                    if vis > 0.08:
                        above_open = gr > 0 and self.mat[gr - 1][c] == "."
                        below_open = gr + 1 < gh and self.mat[gr + 1][c] == "."
                        ch = "▀" if (below_open and not above_open) else ("▄" if (above_open and not below_open) else "█")
                        col = _lerp_rgb((24, 28, 42), (104, 90, 78), vis)
                        put(sr, c, ch, col)
                    else:
                        put(sr, c, "░", (16, 20, 32))
                    continue
                if mat == "▒":
                    col = _lerp_rgb((36, 30, 26), (178, 138, 88), max(0.18, vis))
                    put(sr, c, "▒", col)
                    continue

                if self.fire[gr][c] > 0.08:
                    fv = min(1.0, self.fire[gr][c])
                    add_glow(sr, c, (255, 125, 30), 2, 4, 0.55 * fv)
                    ch = "▓" if fv > 0.6 else ("✦" if (c + wave_tick) % 2 == 0 else "░")
                    put(sr, c, ch, _lerp_rgb((255, 85, 25), (255, 245, 175), fv))
                    continue

                if self.methane[gr][c] > 0.14 and vis > 0.10:
                    mv = min(1.0, self.methane[gr][c])
                    add_glow(sr, c, (45, 235, 105), 1, 2, 0.28 * mv * vis)
                    ch = "░" if mv > 0.55 else ("·" if (c + wave_tick) % 2 == 0 else "°")
                    put(sr, c, ch, _lerp_rgb((25, 115, 55), (120, 255, 155), mv * vis))
                elif self.water[gr][c] > 0.10 and vis > 0.08:
                    wv = min(1.0, self.water[gr][c])
                    add_glow(sr, c, (35, 155, 255), 1, 2, 0.25 * wv * vis)
                    ch = "▄" if wv > 0.6 else ("≈" if (c + wave_tick) % 2 == 0 else "~")
                    put(sr, c, ch, _lerp_rgb((25, 85, 165), (105, 225, 255), wv * vis))
                elif self.steam[gr][c] > 0.12 and vis > 0.10:
                    put(sr, c, "⠐" if (c + wave_tick) % 2 == 0 else "⠂", _lerp_rgb((70, 85, 105), (215, 230, 245), self.steam[gr][c]))

                if (gr, c) in self.ores and vis > 0.12:
                    add_glow(sr, c, (255, 200, 55), 1, 2, 0.30 * vis)
                    put(sr, c, "◆", _lerp_rgb((110, 85, 25), (255, 230, 105), vis))
                elif (gr, c) == (self.exit_r, self.exit_c):
                    add_glow(sr, c, (55, 245, 215), 2, 3, 0.38)
                    put(sr, c, "▼", (130, 255, 235))

        # Pressure Shockwave rings
        for ox, oy, rad, ttl, mttl in self.shockwaves:
            sf = ttl / max(0.01, mttl)
            scol = _lerp_rgb((105, 165, 245), (255, 240, 175), sf)
            for ai in range(26):
                a = 2.0 * math.pi * ai / 26.0
                rc = int(round(ox + rad * math.cos(a)))
                rr = int(round(oy + rad * 0.45 * math.sin(a)))
                if 1 <= rr < h and 0 <= rc < w:
                    put(rr, rc, "○" if sf > 0.45 else "·", scol)
                    if ai % 3 == 0:
                        add_glow(rr, rc, (255, 175, 75), 1, 2, 0.24 * sf)

        # Braille Acoustic Sonar Arcs (~ ≈ + U+2800..U+28FF) dynamically scaled to sightline boundary!
        ring_c = max(10.5, rx * 0.80)
        ring_r = max(2.4, ry * 0.78)
        braille_mask = {}
        for mr, mc, inten, ttl, mttl in self.echoes:
            ef = ttl / max(0.01, mttl)
            ang = math.atan2((mr - self.pr) * 2.1, (mc - self.pc))
            arc_col = _lerp_rgb((65, 95, 185), (175, 240, 255) if inten < 0.8 else (245, 145, 255), ef)
            for da in (-0.42, -0.21, 0.0, 0.21, 0.42):
                a = ang + da
                ac = int(round(self.pc + ring_c * math.cos(a)))
                ar = int(round((self.pr + 1) + ring_r * math.sin(a)))
                if 1 <= ar < h and 0 <= ac < w:
                    if abs(da) < 0.05:
                        put(ar, ac, "≈" if inten >= 0.8 else "~", arc_col)
                        add_glow(ar, ac, (135, 175, 255), 1, 2, 0.30 * ef)
                    else:
                        # Curved directional Braille wave dots following the arc tangent!
                        ca, sa = abs(math.cos(a)), abs(math.sin(a))
                        if sa > ca * 1.15:
                            by = 0 if math.sin(a) < 0 else 3
                            mask = _BRAILLE_BITS[by][0] | _BRAILLE_BITS[by][1]
                        elif ca > sa * 1.15:
                            bx = 1 if math.cos(a) >= 0 else 0
                            mask = _BRAILLE_BITS[0][bx] | _BRAILLE_BITS[1][bx] | _BRAILLE_BITS[2][bx] | _BRAILLE_BITS[3][bx]
                        else:
                            bx = 1 if math.cos(a) >= 0 else 0
                            by = 0 if math.sin(a) < 0 else 2
                            mask = _BRAILLE_BITS[by][bx] | _BRAILLE_BITS[by + 1][bx] | _BRAILLE_BITS[by][1 - bx]
                        prev = braille_mask.get((ar, ac))
                        braille_mask[(ar, ac)] = ((prev[0] | mask) if prev else mask, arc_col, ef)
        for (ar, ac), (mask, acol, ef) in braille_mask.items():
            put(ar, ac, chr(0x2800 + mask), acol)
            add_glow(ar, ac, (115, 165, 255), 1, 1, 0.20 * ef)

        # Visible Monsters
        for mr, mc, mhp, kind, _ in self.monsters:
            if self._in_sight(mr, mc) or self.sonar_boost_t > 0.2 or self.fire[mr][mc] > 0.1:
                sr = mr + 1
                add_glow(sr, mc, (255, 55, 115), 1, 2, 0.34)
                put(sr, mc, "Ψ" if kind == "stalker" else "M", (255, 110, 150))

        # Flying Torches
        for tf in self.torches_fly:
            sr, sc = int(round(tf[1])) + 1, int(round(tf[0]))
            add_glow(sr, sc, (255, 200, 65), 1, 3, 0.50)
            put(sr, sc, "✦", (255, 250, 185))

        # Sparks
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            frac = 1.0 - ttl / max(0.01, mttl)
            put(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, frac))

        # Player @ + subtle facing indicator
        pr_s, pc_s = self.pr + 1, self.pc
        if self.crash_timer > 0:
            add_glow(pr_s, pc_s, (255, 45, 75), 2, 4, 0.55)
            for k, ch in enumerate("✦✕✦"):
                put(pr_s, pc_s - 1 + k, ch, (255, 85, 105))
        else:
            p_rgb = (255, 245, 210) if (self.invuln_t <= 0 or int(self.t * 16) % 2 == 0) else (255, 85, 105)
            add_glow(pr_s, pc_s, (255, 195, 85), 1, 3, 0.35)
            put(pr_s, pc_s, "@", p_rgb)

        # Popups
        for px, py, txt, ttl, rgb in self.popups:
            ri = max(1, min(h - 1, int(round(py))))
            ci = int(round(px))
            col = _lerp_rgb((35, 42, 65), rgb, min(1.0, ttl * 2.1))
            for i, ch in enumerate(txt):
                put(ri, ci + i, ch, col, shake=False)

        # Row 0 HUD
        hearts = ("♥" * self.hp) + ("·" * (3 - self.hp))
        left_h = f"{hearts} -{self.depth:03d}m · TORCH:{self.torches} · ORE:{self.ore_count}"
        for i, ch in enumerate(left_h):
            if i < 3:
                col = (255, 75, 105) if i < self.hp else (65, 45, 58)
            elif i < 11:
                col = (105, 235, 255)
            elif i < 22:
                col = (255, 195, 75)
            else:
                col = (255, 235, 115)
            put(0, 1 + i, ch, col, shake=False)

        right_h = f"AUTO · {int(self.score):04d}" if self.auto_mode else f"SCORE {int(self.score):05d}"
        rx_h = max(len(left_h) + 2, w - len(right_h) - 1)
        for i, ch in enumerate(right_h):
            put(0, rx_h + i, ch, (255, 225, 95) if not self.auto_mode else (105, 205, 245), shake=False)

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

        # Bottom Row (index h): Cavern Atmosphere & Sonar Rail
        gas_sum = sum(self.methane[r][c] for r in range(gh) for c in range(w))
        gas_pct = min(99, int((gas_sum / max(1.0, gh * w * 0.14)) * 100.0))
        echo_n = len(self.echoes)
        left_r = f" CH4:{gas_pct:2d}% · ECHO:{echo_n} "
        prog_w = max(8, w - len(left_r) - 1)
        pos_f = int(round((self.pc / max(1, w - 1)) * prog_w))
        bar = "".join("━" if i <= pos_f else "─" for i in range(prog_w))
        rail_text = f"{left_r}{bar}▼"
        if len(rail_text) < w:
            rail_text += "─" * (w - len(rail_text))
        else:
            rail_text = rail_text[:w]

        if not use_color:
            rows.append(rail_text)
            return rows

        out, cur_fg, cur_bg = [], None, None
        for c in range(w):
            ch = rail_text[c]
            if c < 9:
                fg = (110, 255, 145) if gas_pct >= 20 else (75, 145, 95)
                bg = (10, 22, 14)
            elif c < len(left_r):
                fg = (155, 215, 255) if echo_n > 0 else (95, 115, 150)
                bg = (10, 14, 24)
            elif c == w - 1:
                fg, bg = (125, 255, 230), (10, 24, 26)
            elif ch == "━":
                fg, bg = (255, 185, 75), (22, 16, 10)
            else:
                fg, bg = (48, 58, 82), (8, 10, 18)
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
