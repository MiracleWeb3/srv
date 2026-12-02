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


HEAT_STOPS = [
    (-60.0, (10, 18, 58)),
    (-40.0, (20, 52, 128)),
    (-20.0, (32, 112, 168)),
    (-2.0, (44, 142, 132)),
    (12.0, (148, 128, 48)),
    (30.0, (220, 108, 30)),
    (55.0, (255, 165, 55)),
    (80.0, (255, 235, 155)),
]


def _temp_to_rgb(tc):
    if tc <= HEAT_STOPS[0][0]:
        return HEAT_STOPS[0][1]
    for i in range(len(HEAT_STOPS) - 1):
        t0, c0 = HEAT_STOPS[i]
        t1, c1 = HEAT_STOPS[i + 1]
        if tc <= t1:
            return _lerp_rgb(c0, c1, (tc - t0) / max(0.001, t1 - t0))
    return HEAT_STOPS[-1][1]


LAWS = [
    {"id": "shift", "name": "24H SHIFT", "desc": "+32 COAL / +20% DISC", "rgb": (255, 195, 85)},
    {"id": "rations", "name": "HOT RATIONS", "desc": "+22% HOPE -24% DISC (-16C)", "rgb": (115, 250, 175)},
    {"id": "martial", "name": "MARTIAL LAW", "desc": "-32% DISC / -14% HOPE", "rgb": (255, 110, 125)},
]

GEN_LABELS = ["0:OFF", "1:LOW", "2:HIGH", "3:OVERDRV"]


class Game:
    TITLE = "ASHEN_COLONY"
    CONTROLS = "[↑/↓] Реактор · [←/→] Рабочие · [Space] Закон · [c] Выбор"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # dynamically scales 7..22 rows, 52..112 cols
        self.sfx = sfx

        self.auto_mode = True
        self.ever_played = False
        self.last_input_t = 0.0
        self.crashed_after_done = False
        self.crash_timer = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 208

        self.score = 0.0
        self.best = 0
        self.t = 0.0
        self.hitstop_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.particles = []
        self.popups = []

        self.bw = 0
        self.bh = 0
        self.temp = []
        self._reset_colony()

    def _compute_grid_size(self):
        nbh = max(5, self.h - 2)
        nbw = max(24, min(self.w - 28, int(self.w * 0.56)))
        if nbw != self.bw or nbh != self.bh:
            self.bw, self.bh = nbw, nbh
            self.gr = self.bh // 2
            self.gc = self.bw // 2
            span = max(5, self.bw // 4)
            self.mine_c = max(3, self.gc - span)
            self.home_c = min(self.bw - 4, self.gc + span)
            self.temp = [[-15.0 for _ in range(self.bw)] for _ in range(self.bh)]
            for _ in range(48):
                self._heat_step(0.05)

    def _reset_colony(self):
        self.day = 1
        self.day_t = 0.0
        self.coal = 78.0
        self.gen_lvl = 2          # 0=OFF, 1=LOW, 2=HIGH, 3=OVERDRIVE
        self.gen_stress = 0.0     # 0..100
        self.total_crew = 10
        self.miners = 6           # remaining (total_crew - miners) insulate walls
        self.insul = 0.35         # 0.0..1.0 (at 1.0 cuts wall heat loss by 5x!)
        self.hope = 72.0          # 0..100
        self.discontent = 24.0    # 0..100 (>=90 triggers STRIKE!)
        self.strike = False
        self.blizzard = False
        self.ext_temp = -45.0
        self.shift_boost_t = 0.0
        self.law_idx = 0
        self.law_cd = 0.0
        self.freeze_death_t = 0.0
        self.net_coal_rate = 0.0
        self.event_msg = "DAY 1 · BALANCE REACTOR, COAL & WALL INSULATION"
        self.event_rgb = (130, 225, 250)
        self.auto_ai_t = 0.45

        self.bw = 0
        self.bh = 0
        self._compute_grid_size()

    def _heat_step(self, dt):
        """Real 2D explicit finite-difference heat diffusion step with flux-conserving insulated walls."""
        bh, bw = self.bh, self.bw
        gr, gc = self.gr, self.gc
        ext_t = self.ext_temp
        # Wall insulation cuts thermal conductivity across outer frost walls by 5x!
        k_wall = 0.075 * (1.0 - 0.80 * self.insul)
        k_int = 0.20  # 4 * 0.20 = 0.80 < 1.0 -> strictly stable FTCS!

        # Central generator + radial steam-pipe heating scaled cleanly to bunker span
        gen_q_map = [0.0, 26.0, 52.0, 82.0]
        gen_q = gen_q_map[self.gen_lvl]
        rx = max(2, bw // 8)
        ry = max(1, bh // 5)
        pipe_span = max(5, bw // 3)
        has_relays = (bh >= 9 and self.insul >= 0.35 and self.gen_lvl >= 2)
        relay_r1 = max(2, bh // 4)
        relay_r2 = min(bh - 3, bh - bh // 4 - 1)
        substeps = 3 if bw >= 42 else 2

        cur = self.temp
        for _ in range(substeps):
            nxt = [[0.0] * bw for _ in range(bh)]
            for r in range(bh):
                row_c = cur[r]
                row_n = nxt[r]
                is_r_edge = (r == 0 or r == bh - 1)
                for c in range(bw):
                    tc = row_c[c]
                    is_edge = is_r_edge or (c == 0 or c == bw - 1)
                    if is_edge:
                        # Boundary frost wall conducting against -45C / -60C exterior
                        in_r = 1 if r == 0 else (bh - 2 if r == bh - 1 else r)
                        in_c = 1 if c == 0 else (bw - 2 if c == bw - 1 else c)
                        val = tc + 0.22 * (ext_t - tc) + k_wall * (cur[in_r][in_c] - tc)
                    else:
                        # Flux-conserving neighbors: use insulated k_wall when touching an outer frost wall!
                        k_up = k_wall if r - 1 == 0 else k_int
                        k_dn = k_wall if r + 1 == bh - 1 else k_int
                        k_lf = k_wall if c - 1 == 0 else k_int
                        k_rt = k_wall if c + 1 == bw - 1 else k_int
                        flux = (
                            k_up * (cur[r - 1][c] - tc)
                            + k_dn * (cur[r + 1][c] - tc)
                            + k_lf * (row_c[c - 1] - tc)
                            + k_rt * (row_c[c + 1] - tc)
                        )
                        val = tc + flux - 0.004 * (1.0 - 0.70 * self.insul) * (tc - ext_t)
                        # Central Generator elliptical hearth
                        dr_n = (r - gr) / float(ry)
                        dc_n = (c - gc) / float(rx)
                        d2 = dr_n * dr_n + dc_n * dc_n
                        if d2 <= 1.35:
                            val += gen_q * (1.0 / (1.0 + d2 * 1.1)) * 0.14
                        elif r == gr and abs(c - gc) <= pipe_span:
                            # Underground steam conduit warming Mine & Homes wings
                            frac = 1.0 - abs(c - gc) / float(pipe_span + 2)
                            val += gen_q * frac * 0.085
                        elif has_relays and abs(c - gc) <= 2 and (r == relay_r1 or r == relay_r2):
                            val += gen_q * 0.07
                    row_n[c] = max(-65.0, min(88.0, val))
            cur = nxt
        self.temp = cur

    def _sparks(self, x, y, count, rgb0, rgb1=(255, 75, 35)):
        for _ in range(count):
            ttl = random.uniform(0.18, 0.50)
            self.particles.append([
                x + random.uniform(-0.8, 0.8),
                y + random.uniform(-0.3, 0.3),
                random.uniform(-10.0, 10.0),
                random.uniform(-4.5, 4.5),
                random.choice(["✦", "✧", "*", "·", "°"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _popup(self, x, y, txt, rgb):
        self.popups.append([float(x), float(y), txt, 0.95, rgb])

    def _take_control(self):
        self.last_input_t = time.monotonic()
        if self.auto_mode:
            self.auto_mode = False
            self.ever_played = True
            self.score = 0.0
            self.crash_timer = 0.0
            self._reset_colony()

    def on_key(self, action):
        self._take_control()
        if self.crash_timer > 0:
            return
        if action == "jump":
            if self.gen_lvl < 3 and self.coal > 0.5:
                self.gen_lvl += 1
                self.sfx.play("boost" if self.gen_lvl == 3 else "select")
                if self.gen_lvl == 3:
                    self.border_flash = 0.20
                    self.border_flash_col = 208
                    self.event_msg = "GENERATOR OVERDRIVE! +HEAT, HEAVY COAL & STRESS!"
                    self.event_rgb = (255, 165, 65)
            else:
                self.sfx.play("deflect")
        elif action == "down":
            if self.gen_lvl > 0:
                self.gen_lvl -= 1
                self.sfx.play("select")
        elif action == "left":
            if self.miners < self.total_crew:
                self.miners += 1
                self.sfx.play("select")
        elif action == "right":
            if self.miners > 0:
                self.miners -= 1
                self.sfx.play("select")
        elif action == "slow":
            self.law_idx = (self.law_idx + 1) % len(LAWS)
            self.sfx.play("select")
        elif action == "action":
            self._enact_law(from_user=True)

    def _enact_law(self, from_user=False):
        if self.law_cd > 0:
            if from_user:
                self.sfx.play("deflect")
            return
        law = LAWS[self.law_idx]
        lid = law["id"]
        gx, gy = 1 + self.gc, 1 + self.gr

        if lid == "shift":
            self.coal = min(199.0, self.coal + 32.0)
            self.shift_boost_t = 5.5
            self.discontent = min(100.0, self.discontent + 20.0)
            self.law_cd = 4.5
            self.border_flash = 0.22
            self.border_flash_col = 214
            self._sparks(1 + self.mine_c, gy, 12, (255, 225, 115), (225, 115, 40))
            self.event_msg = "LAW: 24H SHIFT ENACTED! +32 COAL, DISCONTENT +20%"
            self.event_rgb = (255, 200, 95)
            if from_user:
                self.sfx.play("coin")
                self._popup(gx, max(1.2, gy - 1.0), "24H SHIFT! +32C", (255, 215, 95))
        elif lid == "rations":
            if self.coal < 16.0:
                self.event_msg = "NEED 16 COAL FOR HOT RATIONS!"
                self.event_rgb = (255, 105, 115)
                if from_user:
                    self.sfx.play("deflect")
                return
            self.coal -= 16.0
            self.hope = min(100.0, self.hope + 22.0)
            self.discontent = max(0.0, self.discontent - 24.0)
            self.strike = False
            self.law_cd = 4.5
            self.border_flash = 0.24
            self.border_flash_col = 82
            self._sparks(1 + self.home_c, gy, 14, (130, 255, 180), (65, 220, 235))
            self.event_msg = "LAW: HOT RATIONS! HOPE +22%, DISCONTENT -24%"
            self.event_rgb = (125, 255, 175)
            if from_user:
                self.sfx.play("win")
                self._popup(gx, max(1.2, gy - 1.0), "HOT RATIONS!", (125, 255, 175))
        elif lid == "martial":
            self.discontent = max(0.0, self.discontent - 32.0)
            self.hope = max(0.0, self.hope - 14.0)
            self.strike = False
            self.law_cd = 4.5
            self.border_flash = 0.24
            self.border_flash_col = 196
            self.shake_t = 0.20
            self.shake_mag = 1.0
            self._sparks(gx, gy, 12, (255, 130, 125), (185, 35, 55))
            self.event_msg = "LAW: MARTIAL ORDER! STRIKE CRUSHED, HOPE -14%"
            self.event_rgb = (255, 115, 125)
            if from_user:
                self.sfx.play("slash")
                self._popup(gx, max(1.2, gy - 1.0), "MARTIAL LAW!", (255, 110, 120))

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self._compute_grid_size()
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.law_cd = max(0.0, self.law_cd - dt)
        self.shift_boost_t = max(0.0, self.shift_boost_t - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0:
            self.shake_mag = 0.0

        if self.hitstop_t > 0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] < self.w and 1 <= p[1] < self.h
        ]
        self.popups = [
            [p[0], p[1] - dt * 0.85, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]

        # Day & Blizzard weather cycle (6.5s per day; every 3rd day is a -60C Blizzard!)
        self.day_t += dt
        if self.day_t >= 6.5:
            self.day_t -= 6.5
            self.day += 1
            self.blizzard = (self.day % 3 == 0)
            self.ext_temp = -60.0 if self.blizzard else (-42.0 - min(10.0, self.day * 1.1))
            self.score += 120 + int(max(0.0, self.hope))
            if not self.auto_mode:
                self.best = max(self.best, int(self.score))
                self.sfx.play("coin")
            if self.blizzard:
                self.border_flash = 0.28
                self.border_flash_col = 39
                self.event_msg = f"DAY {self.day}: WHITE-OUT BLIZZARD ({int(self.ext_temp)}C)! BOOST GENERATOR!"
                self.event_rgb = (110, 215, 255)
            else:
                self.event_msg = f"DAY {self.day} SURVIVED · STORM EASES ({int(self.ext_temp)}C)"
                self.event_rgb = (135, 245, 185)

        # Coal mining & generator quadratic fuel burn
        t_mine = self.temp[self.gr][self.mine_c]
        t_home = self.temp[self.gr][self.home_c]
        cold_pen = 0.65 if t_mine < -18.0 else 1.0
        shift_m = 1.65 if self.shift_boost_t > 0 else 1.0
        coal_in = 0.0 if self.strike else (self.miners * 0.78 * cold_pen * shift_m)
        coal_burn = [0.0, 1.35, 3.30, 6.80][self.gen_lvl]
        self.net_coal_rate = coal_in - coal_burn
        self.coal = max(0.0, min(199.0, self.coal + self.net_coal_rate * dt))

        if self.coal <= 0.1 and self.gen_lvl > 0:
            self.gen_lvl = 0
            self.border_flash = 0.26
            self.border_flash_col = 39
            self.event_msg = "COAL DEPLETED! GENERATOR SHUTDOWN!"
            self.event_rgb = (255, 95, 110)
            if not self.auto_mode:
                self.sfx.play("crash")

        # Insulation workers fortify walls; blizzards slowly erode unmaintained walls
        insul_crew = self.total_crew - self.miners
        erosion = 0.022 if self.blizzard else 0.009
        self.insul = max(0.05, min(1.0, self.insul + (insul_crew * 0.009 - erosion) * dt))

        # Generator Overdrive stress & steam blowout!
        if self.gen_lvl == 3:
            self.gen_stress = min(100.0, self.gen_stress + dt * 15.5)
            if random.random() < 0.35:
                self._sparks(1 + self.gc, 1 + self.gr, 1, (255, 235, 130), (255, 95, 30))
            if self.gen_stress >= 100.0:
                self.gen_stress = 35.0
                self.gen_lvl = 1
                self.hitstop_t = 0.052
                self.shake_t = 0.30
                self.shake_mag = 1.5
                self.border_flash = 0.30
                self.border_flash_col = 208
                self._sparks(1 + self.gc, 1 + self.gr, 18, (255, 245, 190), (255, 75, 35))
                self.event_msg = "OVERDRIVE BLOWOUT! REACTOR DROPPED TO LOW!"
                self.event_rgb = (255, 115, 75)
                if not self.auto_mode:
                    self.sfx.play("crash")
                    self._popup(2 + self.gc, max(1.2, self.gr), "BLOWOUT!", (255, 135, 65))
        else:
            self.gen_stress = max(0.0, self.gen_stress - dt * 18.0)

        # Ambient blizzard frost crystals along walls
        if self.blizzard and random.random() < 0.30:
            fx = random.choice([1, self.bw])
            fy = random.uniform(1.0, float(self.bh))
            self.particles.append([float(fx), fy, random.uniform(-2.0, 2.0), random.uniform(1.5, 3.5), "·", 0.55, 0.55, (185, 235, 255), (55, 115, 210)])

        # Run real 2D Finite-Difference thermal PDE update!
        self._heat_step(dt)

        # Hope & Discontent political dynamics based on REAL simulated Home Temp!
        t_home = self.temp[self.gr][self.home_c]
        if t_home >= 4.0:
            self.hope = min(100.0, self.hope + dt * 2.2)
            self.discontent = max(0.0, self.discontent - dt * 2.8)
            self.freeze_death_t = max(0.0, self.freeze_death_t - dt * 2.0)
        elif t_home >= -12.0:
            self.hope = max(0.0, self.hope - dt * 0.6)
            self.discontent = min(100.0, self.discontent + dt * 1.4)
            self.freeze_death_t = max(0.0, self.freeze_death_t - dt)
        else:
            # Freezing shelter!
            self.hope = max(0.0, self.hope - dt * 5.2)
            self.discontent = min(100.0, self.discontent + dt * 6.0)
            self.freeze_death_t += dt

        if self.discontent >= 90.0 and not self.strike:
            self.strike = True
            self.border_flash = 0.28
            self.border_flash_col = 196
            self.event_msg = "MINER STRIKE! COAL HALTED! ENACT RATIONS OR MARTIAL LAW!"
            self.event_rgb = (255, 85, 105)
            if not self.auto_mode:
                self.sfx.play("crash")
        elif self.strike and self.discontent <= 68.0:
            self.strike = False
            self.event_msg = "STRIKE ENDED · MINERS RETURNED TO SHAFTS"
            self.event_rgb = (130, 250, 175)

        # Continuous survival score
        if t_home > -8.0 and not self.auto_mode:
            self.score += dt * (8.0 + self.day * 2.0)
            self.best = max(self.best, int(self.score))

        # Smart Governor Autopilot in demo mode
        if self.auto_mode:
            self.auto_ai_t -= dt
            if self.auto_ai_t <= 0:
                self.auto_ai_t = 0.42
                if self.strike or self.discontent >= 74.0:
                    self.law_idx = 1 if self.coal >= 20.0 else 2
                    self._enact_law(from_user=False)
                elif self.coal < 22.0 and self.law_cd <= 0 and self.discontent < 65.0:
                    self.law_idx = 0
                    self._enact_law(from_user=False)
                elif self.blizzard and t_home < 6.0 and self.coal > 18.0 and self.gen_stress < 70.0:
                    self.gen_lvl = 3
                elif t_home < 2.0 and self.coal > 8.0:
                    self.gen_lvl = 2
                elif self.gen_stress > 78.0 or (t_home > 16.0 and self.gen_lvl == 3):
                    self.gen_lvl = 2
                elif self.coal < 15.0:
                    self.gen_lvl = 1

                if self.coal < 40.0:
                    self.miners = min(self.total_crew, self.miners + 1)
                elif self.insul < 0.72 and self.coal > 55.0:
                    self.miners = max(2, self.miners - 1)

        # Colony Collapse check
        if self.hope <= 0.0 or self.freeze_death_t >= 5.5:
            if self.auto_mode:
                self._reset_colony()
            else:
                self.best = max(self.best, int(self.score))
                self.score = 0.0
                self.hitstop_t = 0.055
                self.shake_t = 0.30
                self.shake_mag = 1.5
                self.border_flash = 0.34
                self.border_flash_col = 196
                self.crash_timer = 0.48
                self.sfx.play("crash")
                if download_done:
                    self.crashed_after_done = True
                self._reset_colony()

    def render(self, use_color):
        w, h = self.w, self.h
        self._compute_grid_size()
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [[[8, 10, 18] if r == 0 else [7, 9, 16] for _ in range(w)] for r in range(h)]

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0
        sh_y = int(round(random.uniform(-0.5 * self.shake_mag, 0.5 * self.shake_mag))) if self.shake_t > 0 else 0

        def put(r, c, ch, fg, shake=True, bg_override=None):
            if shake:
                r += sh_y
                c += sh_x
            if 0 <= r < h and 0 <= c < w:
                chars[r][c] = ch
                fgs[r][c] = fg
                if bg_override is not None:
                    bgs[r][c] = list(bg_override)

        def put_str(r, c, txt, fg, shake=False, bg_override=None):
            for i, ch in enumerate(txt):
                if c + i < w - 1:
                    put(r, c + i, ch, fg, shake=shake, bg_override=bg_override)

        pulse = 0.5 + 0.5 * math.sin(self.t * (11.0 if self.gen_lvl == 3 else 5.0))
        bh, bw = self.bh, self.bw
        gr, gc = self.gr, self.gc

        # Wall glyph reflects real wall insulation density (░ -> ▒ -> ▓ -> █)!
        wall_ch = "█" if self.insul >= 0.80 else ("▓" if self.insul >= 0.55 else ("▒" if self.insul >= 0.30 else "░"))
        has_relays = (bh >= 9 and self.insul >= 0.40 and self.gen_lvl >= 2)
        relay_r1 = max(2, bh // 4)
        relay_r2 = min(bh - 3, bh - bh // 4 - 1)

        # Render LIVE 2D FINITE-DIFFERENCE TRUECOLOR HEATMAP (rows 1..bh, cols 1..bw)
        for r in range(bh):
            for c in range(bw):
                tc = self.temp[r][c]
                bg_rgb = _temp_to_rgb(tc)
                is_edge = (r == 0 or r == bh - 1 or c == 0 or c == bw - 1)
                if is_edge:
                    fg_rgb = _lerp_rgb(bg_rgb, (165, 225, 255), 0.45 if self.blizzard else 0.28)
                    ch = wall_ch
                else:
                    # Subtle isotherm texture dots in plain or colored mode
                    if tc > 35.0:
                        ch = "▒" if not use_color else "·"
                        fg_rgb = _lerp_rgb(bg_rgb, (255, 245, 190), 0.35)
                    elif tc > 5.0:
                        ch = "·" if (r + c) % 3 == 0 else " "
                        fg_rgb = _lerp_rgb(bg_rgb, (255, 220, 140), 0.25)
                    elif tc < -25.0:
                        ch = "░" if not use_color else ("·" if (r + c) % 4 == 0 else " ")
                        fg_rgb = _lerp_rgb(bg_rgb, (150, 215, 255), 0.35)
                    else:
                        ch = " "
                        fg_rgb = bg_rgb
                put(1 + r, 1 + c, ch, fg_rgb, bg_override=bg_rgb)

        # Overlay Bunker Districts right onto the live heatmap!
        # 1. Central Generator
        gen_bg = _temp_to_rgb(self.temp[gr][gc])
        if self.gen_lvl == 0:
            g_ch, g_fg = "○", (140, 175, 215)
        elif self.gen_lvl == 3:
            g_ch = "◉" if pulse > 0.4 else "◈"
            g_fg = _lerp_rgb((255, 235, 130), (255, 255, 255), pulse)
        else:
            g_ch, g_fg = "◈", (255, 240, 175)
        put(1 + gr, 1 + gc, g_ch, g_fg, bg_override=gen_bg)
        if gc > 2 and gc < bw - 3:
            put(1 + gr, gc, "[", (255, 215, 120), bg_override=_temp_to_rgb(self.temp[gr][gc - 1]))
            put(1 + gr, 2 + gc, "]", (255, 215, 120), bg_override=_temp_to_rgb(self.temp[gr][gc + 1]))

        # 2. Coal Mine (West Wing)
        m_ch = "!" if self.strike else "M"
        m_fg = (255, 75, 95) if self.strike else (255, 235, 155)
        for dx, ch in [(-1, "["), (0, m_ch), (1, "]")]:
            mc = self.mine_c + dx
            if 1 <= mc < bw - 1:
                put(1 + gr, 1 + mc, ch, m_fg, bg_override=_temp_to_rgb(self.temp[gr][mc]))

        # 3. Homes / Shelter (East Wing)
        t_home = self.temp[gr][self.home_c]
        h_fg = (150, 255, 195) if t_home >= 4.0 else ((255, 220, 120) if t_home >= -12.0 else (175, 230, 255))
        for dx, ch in [(-1, "["), (0, "H"), (1, "]")]:
            hc = self.home_c + dx
            if 1 <= hc < bw - 1:
                put(1 + gr, 1 + hc, ch, h_fg, bg_override=_temp_to_rgb(self.temp[gr][hc]))

        # 4. Steam Relays on tall bunkers
        if has_relays:
            for rr in (relay_r1, relay_r2):
                put(1 + rr, 1 + gc, "+", (255, 225, 140), bg_override=_temp_to_rgb(self.temp[rr][gc]))

        # Animated tiny worker shuttle between Generator and Mine/Wall
        if not self.strike and self.miners > 0:
            wx = int(round(self.mine_c + (gc - self.mine_c) * (0.5 + 0.5 * math.sin(self.t * 2.8))))
            if 1 <= wx < bw - 1 and wx != gc and abs(wx - self.mine_c) > 1:
                put(1 + gr, 1 + wx, "•", (255, 245, 200), bg_override=_temp_to_rgb(self.temp[gr][wx]))

        # Right-Side Colony Politics, Crew & Laws Panel (cols px0 .. w-2)
        px0 = bw + 3
        avail = max(20, w - 1 - px0)

        def bar(val, width_b=8):
            f = int(round((max(0.0, min(100.0, val)) / 100.0) * width_b))
            return ("█" * f) + ("░" * (width_b - f))

        insul_crew = self.total_crew - self.miners
        bw_bar = 10 if avail >= 32 else 6
        gen_c = (255, 130, 65) if self.gen_lvl == 3 else ((255, 210, 95) if self.gen_lvl == 2 else (130, 195, 235))
        home_c_rgb = (125, 255, 175) if t_home >= 4.0 else ((255, 215, 95) if t_home >= -12.0 else (115, 215, 255))
        rate_s = f"{self.net_coal_rate:+.1f}/s"
        law = LAWS[self.law_idx]
        law_ready = f"CD:{self.law_cd:.0f}s" if self.law_cd > 0 else "[Space]"

        if bh <= 7:
            # Compact 5..7 row Politics Panel
            coal_line = (
                f"H:{t_home:+3.0f}C C:{int(self.coal):3d}({self.net_coal_rate:+.1f})"
                if avail < 26
                else f"HOME:{t_home:+3.0f}C · COAL:{int(self.coal):3d}({rate_s})"
            )
            lines = [
                (f"GEN:{GEN_LABELS[self.gen_lvl]} STR:{int(self.gen_stress):2d}%", gen_c),
                (coal_line, home_c_rgb),
                (f"CREW M:{self.miners} I:{insul_crew} · WALL:{int(self.insul * 100):2d}%", (155, 215, 245)),
                (f"HOPE:{bar(self.hope, bw_bar)} {int(self.hope):2d}%", (115, 245, 175) if self.hope > 30 else (255, 85, 105)),
                (f"DISC:{bar(self.discontent, bw_bar)} {int(self.discontent):2d}%" + ("!" if self.strike else ""), (255, 85, 105) if self.discontent >= 75 else (255, 195, 95)),
            ]
            if bh >= 6:
                lines.append((f"LAW:{law['name']} {law_ready}", law["rgb"]))
            if bh >= 7:
                lines.append((f"   {law['desc']}", (150, 170, 200)))
            for li, (txt, col) in enumerate(lines):
                if 1 + li < h - 1:
                    put_str(1 + li, px0, txt[:avail], col)
        else:
            # Expansive Multi-Row Frostpunk Telemetry + Full Laws Board (bh >= 8)!
            t_gen = self.temp[gr][gc]
            t_mine = self.temp[gr][self.mine_c]
            lines = [
                (f"GEN [↑/↓]: {GEN_LABELS[self.gen_lvl]} ({int(self.gen_stress):2d}% STR)", gen_c),
                (f"COAL  : {int(self.coal):3d} ({rate_s})" + (" STRIKE!" if self.strike else ""), (255, 85, 105) if self.strike or self.coal < 15 else (255, 225, 125)),
                (f"TEMPS : H:{t_home:+3.0f}C M:{t_mine:+3.0f}C G:{t_gen:+3.0f}C", home_c_rgb),
                (f"CREW [←/→]: MINE {self.miners:2d} │ INSUL {insul_crew:2d}", (165, 225, 250)),
                (f"WALL  : {bar(self.insul * 100, bw_bar)} {int(self.insul * 100):3d}%", (115, 220, 245)),
                (f"HOPE  : {bar(self.hope, bw_bar)} {int(self.hope):3d}%", (115, 250, 175) if self.hope > 30 else (255, 85, 105)),
                (f"DISC  : {bar(self.discontent, bw_bar)} {int(self.discontent):3d}%", (255, 85, 105) if self.discontent >= 75 else (255, 195, 95)),
                ("─" * min(avail, 34), (44, 62, 88)),
                (f"LAWS ([c] pick · {law_ready}):", (230, 210, 155)),
            ]
            law_start = len(lines)
            for l_item in LAWS:
                sel = (l_item is law)
                pref = "▸" if sel else " "
                lines.append((
                    f"{pref}{l_item['name']:<11s} {l_item['desc']}",
                    l_item["rgb"] if sel else (125, 140, 168),
                ))
            for li, (txt, col) in enumerate(lines):
                rr = 1 + li
                if rr >= h - 1:
                    break
                is_sel_law = (li >= law_start and (li - law_start) == self.law_idx)
                put_str(rr, px0, txt[:avail], col, bg_override=(28, 34, 48) if is_sel_law else None)

            # Live TrueColor Thermal Scale Legend below laws if space remains!
            leg_r = 1 + len(lines) + (1 if bh >= 15 else 0)
            if leg_r < h - 1 and avail >= 22:
                put_str(leg_r, px0, "-55C ", (95, 175, 255))
                sw_w = min(16, avail - 11)
                for i in range(sw_w):
                    tc_s = -55.0 + (i / max(1, sw_w - 1)) * 125.0
                    rgb_s = _temp_to_rgb(tc_s)
                    put(leg_r, px0 + 5 + i, "█", rgb_s, shake=False, bg_override=rgb_s)
                put_str(leg_r, px0 + 6 + sw_w, "+70C", (255, 220, 125))

        # Particles & popups
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            put(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))
        for px, py, txt, ttl, rgb in self.popups:
            ri = max(1, min(h - 2, int(round(py))))
            ci = max(1, min(w - len(txt) - 1, int(round(px))))
            col = _lerp_rgb((25, 32, 48), rgb, min(1.0, ttl * 2.0))
            for i, ch in enumerate(txt):
                put(ri, ci + i, ch, col, shake=False)

        # Bottom playfield row (h - 1): Colony event log
        put_str(h - 1, 1, self.event_msg[: max(1, w - 2)], self.event_rgb)

        # Row 0: Top HUD
        w_tag = "BLIZZARD" if self.blizzard else "FROST"
        left_h = (
            f"ASHEN_COLONY · DAY {self.day:02d} · {int(self.ext_temp)}C {w_tag}"
            if not self.auto_mode
            else f"AUTO DEMO · ASHEN DAY {self.day:02d} ({int(self.ext_temp)}C)"
        )
        right_h = f"COAL {int(self.coal):03d} · HOPE {int(self.hope):2d}% · BEST {self.best}"
        if len(left_h) + len(right_h) + 3 > w:
            right_h = f"C:{int(self.coal):03d} H:{int(self.hope):2d}% B:{self.best}"
            left_h = left_h[: max(8, w - len(right_h) - 3)]
        put_str(0, 1, left_h, (115, 215, 255) if self.blizzard else (255, 185, 95))
        rhx = max(len(left_h) + 2, w - len(right_h) - 1)
        for i, ch in enumerate(right_h):
            if rhx + i < w:
                put(0, rhx + i, ch, (255, 230, 120), shake=False)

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

        # Bottom rail (row height + 1): Thermal Comfort Gradient Rail reflecting T_home!
        warm_frac = max(0.0, min(1.0, (t_home + 45.0) / 70.0))
        fill = int(round(warm_frac * w))
        if not use_color:
            rows.append(("━" * fill) + ("─" * (w - fill)))
            return rows
        rail = []
        if fill > 0:
            rc = _temp_to_rgb(t_home + 18.0)
            rail.append(f"\x1b[38;2;{rc[0]};{rc[1]};{rc[2]};48;2;24;16;12m{'━' * fill}")
        if fill < w:
            rail.append(f"\x1b[38;2;45;85;145;48;2;10;14;28m{'─' * (w - fill)}")
        rail.append("\x1b[0m")
        rows.append("".join(rail))
        return rows
