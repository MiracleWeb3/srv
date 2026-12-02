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


_SECTORS = (
    ("BELT-4", "ORE", 75, 195),
    ("NEXUS-7", "MED", 95, 245),
    ("RUST-IX", "FUEL", 65, 185),
    ("HELIX-3", "CELL", 110, 280),
    ("DRIFT-0", "ORE", 80, 215),
    ("VEGA-2", "MED", 90, 255),
)

_ROOM_NAMES = ("REACTOR", "CARGO", "ENGINE", "AIRLOCK")


class Game:
    TITLE = "CARGO & RUST"
    CONTROLS = "[←→] Отсек · [Space] Ремонт/Шлюз · [↑] Торг · [↓] Прыжок · [c/x] Охлажд. · [m] Звук"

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
        self.hitstop_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0

        self.stars = [
            [random.uniform(0, width - 1), random.uniform(0.0, 1.0), random.uniform(4.0, 14.0), random.choice(("·", "·", "✦"))]
            for _ in range(max(14, width // 4))
        ]
        self._reset_run()

    def _roll_market(self, idx, guaranteed_boom=None):
        name, base_good, lo, hi = _SECTORS[idx % len(_SECTORS)]
        prices = {
            "ORE": random.randint(70, 195),
            "MED": random.randint(85, 245),
            "FUEL": random.randint(60, 180),
            "CELL": random.randint(100, 275),
        }
        # Local cheap export
        prices[base_good] = random.randint(max(45, lo - 15), lo + 20)
        if guaranteed_boom is not None:
            prices[guaranteed_boom] = random.randint(hi - 15, hi + 45)
        return name, base_good, prices

    def _reset_run(self):
        self.hull = 100.0
        self.credits = 600
        self.profit_total = 0
        self.score = 0.0
        self.streak = 0
        self.jumps = 0
        self.selected = 0
        self.venting = False
        self.coolant_cd = 0.0
        self.warp_t = 0.0
        self.hazard_t = 3.2
        self.auto_t = 0.35

        # Rooms: REACTOR(0), CARGO(1), ENGINE(2), AIRLOCK(3)
        self.rooms = [
            {"name": "REACTOR", "o2": 98.0, "temp": 44.0, "fire": 0.0, "breach": 0.0, "warn": 0.0, "warn_kind": ""},
            {"name": "CARGO", "o2": 99.0, "temp": 22.0, "fire": 0.0, "breach": 0.0, "warn": 0.0, "warn_kind": ""},
            {"name": "ENGINE", "o2": 96.0, "temp": 52.0, "fire": 0.0, "breach": 0.0, "warn": 0.0, "warn_kind": ""},
            {"name": "AIRLOCK", "o2": 100.0, "temp": 18.0, "fire": 0.0, "breach": 0.0, "warn": 0.0, "warn_kind": ""},
        ]
        # Start with one active telegraph so ship feels alive immediately
        self.rooms[0]["warn"] = 1.4
        self.rooms[0]["warn_kind"] = "FIRE"

        self.sector_idx = 0
        self.sector_name, self.cheap_good, self.prices = self._roll_market(0)
        self.next_idx = 1
        self.boom_good = self.cheap_good
        self.next_name, _, self.next_prices = self._roll_market(1, guaranteed_boom=self.boom_good)
        self.cargo_cap = 6
        self.cargo_good = None
        self.cargo_qty = 0
        self.cargo_avg = 0

        self.particles = []
        self.popups = []

    def _sparks(self, x, y, count, rgb0, rgb1=(95, 35, 25)):
        for _ in range(count):
            ttl = random.uniform(0.18, 0.44)
            self.particles.append([
                x + random.uniform(-1.0, 1.0),
                y + random.uniform(-0.4, 0.4),
                random.uniform(-16.0, 16.0),
                random.uniform(-6.0, 6.0),
                random.choice(["✦", "✧", "*", "·", "°"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _popup(self, x, y, txt, rgb):
        x = max(1.0, min(float(self.w - len(txt) - 1), float(x)))
        y = max(1.1, min(float(self.h - 1.5), float(y)))
        self.popups.append([x, y, txt, 0.85, rgb])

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

    def _room_center(self, idx):
        span = max(8, (self.w - 2) // 4)
        cx = 1 + idx * span + span // 2
        cy = max(2, self.h // 2)
        return cx, cy

    def _act_on_room(self, from_user=False):
        idx = self.selected
        rm = self.rooms[idx]
        cx, cy = self._room_center(idx)

        if idx == 3:
            # AIRLOCK: Toggle Vacuum Vent -> INSTANTLY SNUFFS ALL FIRES!
            self.venting = not self.venting
            if self.venting:
                snuffed = 0
                for r in self.rooms:
                    if r["fire"] > 0.05:
                        snuffed += 1
                        r["fire"] = 0.0
                        r["temp"] = max(12.0, r["temp"] - 110.0)
                    r["warn"] = 0.0 if r["warn_kind"] == "FIRE" else r["warn"]
                    r["o2"] = max(8.0, r["o2"] - 32.0)
                self.hitstop_t = 0.045
                self._shake(0.24, 1.3)
                self.border_flash = 0.22
                self.border_flash_col = 51
                for i in range(4):
                    rx, ry = self._room_center(i)
                    self._sparks(rx, ry, 6, (175, 250, 255), (45, 145, 255))
                if snuffed > 0:
                    bonus = snuffed * 65
                    self.score += bonus
                    if from_user or not self.auto_mode:
                        self.sfx.play("boost")
                        self._popup(cx - 7, cy - 1, f"VAC SNUFF +{bonus}!", (125, 255, 255))
                elif from_user:
                    self.sfx.play("boost")
                    self._popup(cx - 5, cy - 1, "AIRLOCK OPEN!", (115, 235, 255))
            else:
                if from_user:
                    self.sfx.play("select")
                    self._popup(cx - 5, cy - 1, "SEALED · O2+", (95, 255, 170))
            return

        # Repair / Extinguish on REACTOR / CARGO / ENGINE
        did = False
        if rm["fire"] > 0.05:
            rm["fire"] = max(0.0, rm["fire"] - 0.65)
            rm["temp"] = max(25.0, rm["temp"] - 65.0)
            did = True
            if rm["fire"] <= 0.05:
                rm["fire"] = 0.0
                self.score += 55
                self._sparks(cx, cy, 10, (145, 245, 255), (45, 155, 235))
                if from_user:
                    self.sfx.play("deflect")
                    self._popup(cx - 4, cy - 1, "FIRE OUT +55", (125, 245, 255))
            elif from_user:
                self.sfx.play("slash")
        if rm["breach"] > 0.05:
            rm["breach"] = max(0.0, rm["breach"] - 0.70)
            did = True
            if rm["breach"] <= 0.05:
                rm["breach"] = 0.0
                self.hull = min(100.0, self.hull + 4.0)
                self.score += 65
                self._sparks(cx, cy, 10, (255, 235, 130), (225, 145, 35))
                if from_user:
                    self.sfx.play("deflect")
                    self._popup(cx - 4, cy - 1, "SEALED +65!", (255, 230, 105))
            elif from_user:
                self.sfx.play("slash")
        if rm["warn"] > 0:
            rm["warn"] = 0.0
            rm["warn_kind"] = ""
            self.score += 35
            did = True
            self._sparks(cx, cy, 7, (125, 255, 175), (35, 165, 105))
            if from_user:
                self.sfx.play("deflect")
                self._popup(cx - 4, cy - 1, "PREVENTED +35", (115, 255, 165))
        if not did:
            # Routine hull & cooling tune-up
            rm["temp"] = max(20.0, rm["temp"] - 18.0)
            rm["o2"] = min(100.0, rm["o2"] + 8.0)
            self.hull = min(100.0, self.hull + 2.5)
            self._sparks(cx, cy, 4, (120, 230, 255), (40, 95, 165))
            if from_user:
                self.sfx.play("select")

    def _trade_action(self, from_user=False):
        cx, cy = self._room_center(1)
        # Smart arbitrage: sell if holding cargo profitable here (or if cargo full), else buy cheap export!
        cur_val = self.prices.get(self.cargo_good, 0) if self.cargo_good else 0
        if self.cargo_qty > 0 and (cur_val > self.cargo_avg or self.cargo_qty >= self.cargo_cap):
            revenue = cur_val * self.cargo_qty
            net = (cur_val - self.cargo_avg) * self.cargo_qty
            self.credits += revenue
            if net > 0:
                self.streak += 1
                bonus = int(net * (1.0 + min(1.5, (self.streak - 1) * 0.25)))
                self.profit_total += bonus
                self.score += bonus
                self.border_flash = 0.22
                self.border_flash_col = 226
                self._sparks(cx, cy, 16, (255, 245, 130), (245, 155, 35))
                if from_user or not self.auto_mode:
                    self.sfx.play("win" if self.streak >= 2 else "coin")
                    tag = f"+{bonus}CR x{self.streak}!" if self.streak >= 2 else f"+{bonus} CR!"
                    self._popup(cx - 4, cy - 1, tag, (255, 235, 95))
            else:
                self.streak = 0
                if from_user:
                    self.sfx.play("coin")
                    self._popup(cx - 4, cy - 1, f"SOLD {revenue}CR", (185, 210, 235))
            self.cargo_good = None
            self.cargo_qty = 0
            self.cargo_avg = 0
        else:
            # Buy the commodity with highest projected arbitrage spread to next sector!
            best_g = max(self.prices.keys(), key=lambda g: self.next_prices[g] - self.prices[g])
            price = self.prices[best_g]
            space = self.cargo_cap - self.cargo_qty
            if self.cargo_good is not None and self.cargo_good != best_g:
                best_g = self.cargo_good
                price = self.prices[best_g]
            can_buy = min(space, self.credits // max(1, price))
            if can_buy > 0:
                total_cost = self.cargo_avg * self.cargo_qty + price * can_buy
                self.credits -= price * can_buy
                self.cargo_qty += can_buy
                self.cargo_good = best_g
                self.cargo_avg = total_cost // self.cargo_qty
                self._sparks(cx, cy, 8, (115, 255, 195), (35, 145, 115))
                if from_user:
                    self.sfx.play("coin")
                    self._popup(cx - 4, cy - 1, f"BUY {can_buy} {best_g}", (115, 255, 190))
            elif from_user:
                self.sfx.play("select")

    def _jump_sector(self, from_user=False):
        if self.warp_t > 0.15:
            return
        if self.rooms[2]["fire"] > 0.65:
            cx, cy = self._room_center(2)
            if from_user:
                self.sfx.play("deflect")
                self._popup(cx - 5, cy - 1, "ENG ON FIRE!", (255, 95, 75))
            return
        self.jumps += 1
        self.warp_t = 0.65
        self.sector_idx = self.next_idx
        self.sector_name = self.next_name
        self.prices = self.next_prices
        self.cheap_good = _SECTORS[self.sector_idx % len(_SECTORS)][1]

        self.next_idx = (self.sector_idx + random.randint(1, 3)) % len(_SECTORS)
        self.boom_good = self.cheap_good
        self.next_name, _, self.next_prices = self._roll_market(self.next_idx, guaranteed_boom=self.boom_good)

        self.score += 45
        self.border_flash = 0.20
        self.border_flash_col = 51
        self._shake(0.16, 0.85)
        if from_user:
            self.sfx.play("jump")
            self._popup(self.w // 2 - 7, max(2, self.h // 2 - 1), f"JUMP -> {self.sector_name}!", (125, 245, 255))

        # Sector jump can trigger a telegraphed space hazard
        if random.random() < 0.72:
            self._spawn_hazard()

    def _coolant_flush(self, from_user=False):
        if self.coolant_cd > 0:
            return
        self.coolant_cd = 7.0
        for r in self.rooms:
            r["temp"] = max(18.0, r["temp"] - 55.0)
            if r["fire"] > 0:
                r["fire"] = max(0.0, r["fire"] - 0.45)
        self.border_flash = 0.16
        self.border_flash_col = 45
        for i in range(4):
            rx, ry = self._room_center(i)
            self._sparks(rx, ry, 5, (145, 245, 255), (35, 135, 225))
        if from_user:
            self.sfx.play("slowmo")
            self._popup(self.w // 2 - 6, max(2, self.h // 2 - 1), "COOLANT FLUSH!", (125, 245, 255))

    def _spawn_hazard(self):
        cands = [i for i in range(3) if self.rooms[i]["fire"] < 0.2 and self.rooms[i]["breach"] < 0.2 and self.rooms[i]["warn"] <= 0]
        if not cands:
            return
        idx = random.choice(cands)
        kind = "FIRE" if random.random() < 0.65 else "BREACH"
        self.rooms[idx]["warn"] = 1.55
        self.rooms[idx]["warn_kind"] = kind

    def on_key(self, action):
        self._take_control()
        if self.crash_timer > 0:
            return
        if action == "left":
            self.selected = (self.selected - 1) % 4
            self.sfx.play("select")
        elif action == "right":
            self.selected = (self.selected + 1) % 4
            self.sfx.play("select")
        elif action == "action":
            self._act_on_room(from_user=True)
        elif action == "jump":
            self._trade_action(from_user=True)
        elif action == "down":
            self._jump_sector(from_user=True)
        elif action == "slow":
            self._coolant_flush(from_user=True)

    def _auto_step(self):
        fires = [i for i in range(3) if self.rooms[i]["fire"] > 0.15]
        breaches = [i for i in range(3) if self.rooms[i]["breach"] > 0.15]
        warns = [i for i in range(3) if self.rooms[i]["warn"] > 0.0]

        # If venting and all fires out -> reseal airlock!
        if self.venting and not fires:
            self.selected = 3
            self._act_on_room(False)
            return
        # If 2+ fires raging -> vent airlock to snuff them dramatically!
        if len(fires) >= 2 and not self.venting:
            self.selected = 3
            self._act_on_room(False)
            return
        # Fix single fire, breach, or warning
        if fires:
            self.selected = fires[0]
            self._act_on_room(False)
            return
        if breaches:
            self.selected = breaches[0]
            self._act_on_room(False)
            return
        if warns:
            self.selected = warns[0]
            self._act_on_room(False)
            return
        # Trade & Jump arbitrage cycle
        if self.cargo_qty > 0 and self.prices.get(self.cargo_good, 0) > self.cargo_avg + 20:
            self._trade_action(False)
        elif self.cargo_qty == 0:
            self._trade_action(False)
        elif self.warp_t <= 0:
            self._jump_sector(False)

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.coolant_cd = max(0.0, self.coolant_cd - dt)
        self.warp_t = max(0.0, self.warp_t - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0:
            self.shake_mag = 0.0

        # Parallax deep-space stars
        warp_mul = 7.0 if self.warp_t > 0 else 1.0
        for st in self.stars:
            st[0] -= st[2] * warp_mul * dt
            if st[0] < 0:
                st[0] = float(self.w - 1)
                st[1] = random.uniform(0.0, 1.0)

        if self.hitstop_t > 0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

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

        # Periodic hazards
        self.hazard_t -= dt
        if self.hazard_t <= 0:
            self._spawn_hazard()
            self.hazard_t = max(2.6, 5.2 - self.jumps * 0.14)

        # Simulate room O2, temperature, fire spread, breach vacuum, and hull damage
        total_o2 = 0.0
        for i, rm in enumerate(self.rooms):
            # Telegraphed hazard trigger
            if rm["warn"] > 0:
                rm["warn"] -= dt
                if rm["warn"] <= 0:
                    if rm["warn_kind"] == "FIRE":
                        rm["fire"] = 0.85
                        rm["temp"] = max(rm["temp"], 165.0)
                    elif rm["warn_kind"] == "BREACH":
                        rm["breach"] = 0.85
                    rm["warn_kind"] = ""
                    cx, cy = self._room_center(i)
                    self._sparks(cx, cy, 8, (255, 165, 65), (255, 35, 65))

            if self.venting:
                rm["o2"] = max(0.0, rm["o2"] - dt * (30.0 if i == 3 else 20.0))
                rm["temp"] = max(4.0, rm["temp"] - dt * 28.0)
                if rm["o2"] < 15.0:
                    rm["fire"] = 0.0
            else:
                if rm["breach"] > 0.05:
                    rm["o2"] = max(0.0, rm["o2"] - dt * 24.0 * rm["breach"])
                    rm["temp"] = max(5.0, rm["temp"] - dt * 14.0)
                    self.hull = max(0.0, self.hull - dt * 2.4 * rm["breach"])
                elif rm["fire"] > 0.05:
                    rm["o2"] = max(0.0, rm["o2"] - dt * 13.0 * rm["fire"])
                    rm["temp"] = min(420.0, rm["temp"] + dt * 52.0 * rm["fire"])
                    rm["fire"] = min(1.0, rm["fire"] + dt * 0.07)
                    self.hull = max(0.0, self.hull - dt * 4.2 * rm["fire"])
                    if rm["o2"] <= 2.0:
                        rm["fire"] = max(0.0, rm["fire"] - dt * 0.5)
                    # Fire spreads to adjacent room if superheated!
                    if rm["temp"] > 295.0 and i < 2 and self.rooms[i + 1]["fire"] <= 0.05:
                        self.rooms[i + 1]["fire"] = 0.55
                else:
                    # Life support regenerates O2 and cools back to nominal
                    base_t = 44.0 if i == 0 else (50.0 if i == 2 else 21.0)
                    rm["o2"] = min(100.0, rm["o2"] + dt * 15.0)
                    rm["temp"] += (base_t - rm["temp"]) * min(1.0, dt * 1.4)
            total_o2 += rm["o2"]

        avg_o2 = total_o2 * 0.25
        if avg_o2 < 12.0:
            self.hull = max(0.0, self.hull - dt * 6.0)

        # Autopilot
        if self.auto_mode:
            self.auto_t -= dt
            if self.auto_t <= 0:
                self.auto_t = 0.42
                self._auto_step()

        # Hull destruction check
        if self.hull <= 0.1:
            if self.auto_mode:
                self.hull = 75.0
                for rm in self.rooms:
                    rm["fire"] = 0.0
                    rm["breach"] = 0.0
                    rm["o2"] = 85.0
                self.venting = False
            else:
                self.best = max(self.best, int(self.score))
                self.crash_timer = 0.55
                self.sfx.play("crash")
                self.border_flash = 0.30
                self.border_flash_col = 196
                if download_done:
                    self.crashed_after_done = True
                self._reset_run()

        if not self.auto_mode and int(self.score) > self.best:
            self.best = int(self.score)

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [[[9, 11, 18] if r == 0 else [7, 9, 15 + min(8, r // 2)] for _ in range(w)] for r in range(h)]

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

        def put_str(r, c, s, fg, shake=True):
            for i, ch in enumerate(s):
                put(r, c + i, ch, fg, shake=shake)

        pulse = 0.5 + 0.5 * math.sin(self.t * 9.0)

        # Dynamic vertical layout scaling seamlessly from h=7 up to h=22+!
        has_header = h >= 11
        has_radar = h >= 14
        room_top = 3 if has_header else 1
        radar_rows = 3 if has_radar else 0
        room_bot = max(room_top + 4, h - 2 - radar_rows)

        # Exterior Starfield + Power/Coolant Conduit Bus when tall (h >= 11)
        if has_header:
            for st in self.stars:
                sr = 1 if st[1] < 0.5 else 2
                sc = int(st[0]) % w
                if self.warp_t > 0:
                    put_str(sr, max(0, sc - 2), "━━━", (110, 235, 255), shake=False)
                else:
                    put(sr, sc, st[3], (85, 115, 160), shake=False)
            # Glowing POWER BUS & COOLANT LOOP line on row 2
            pipe_c = int(self.t * 18.0) % max(1, w - 4)
            for c in range(2, w - 2):
                is_pkt = ((c - pipe_c) % 10 == 0)
                ch = "●" if is_pkt else ("═" if c % 2 == 0 else "─")
                col = (255, 225, 115) if is_pkt else (55, 140, 175)
                put(2, c, ch, col, shake=False)
            put_str(2, 3, "[PWR BUS]", (255, 195, 75), shake=False)
            cool_lbl = "[COOL:OK]" if self.coolant_cd <= 0.05 else f"[COOL:{int(math.ceil(self.coolant_cd))}s]"
            put_str(2, max(14, w - len(cool_lbl) - 3), cool_lbl, (95, 235, 255) if self.coolant_cd <= 0.05 else (95, 125, 155), shake=False)

        # 4 Equal-Width Ship Rooms linked by pressurized bulkhead ducts across width w
        rw = max(10, (w - 5) // 4)
        step_x = rw + 1
        total_w = rw * 4 + 3
        start_x = max(0, (w - total_w) // 2)
        room_h = room_bot - room_top + 1

        for idx, rm in enumerate(self.rooms):
            rx = start_x + idx * step_x
            cx = rx + rw // 2
            cy = room_top + room_h // 2
            sel = (idx == self.selected)
            on_fire = rm["fire"] > 0.05
            breached = rm["breach"] > 0.05
            warning = rm["warn"] > 0.0

            # Room radial glow by state
            if on_fire:
                add_glow(cy, cx, (255, 95, 25), max(2, room_h // 2), max(4, rw // 2), 0.45 + 0.14 * pulse)
            elif breached:
                add_glow(cy, cx, (145, 75, 255), max(2, room_h // 2), max(4, rw // 2), 0.42 + 0.12 * pulse)
            elif self.venting:
                add_glow(cy, cx, (65, 225, 255), max(2, room_h // 2), max(4, rw // 2), 0.34)
            elif warning:
                add_glow(cy, cx, (255, 210, 45), max(2, room_h // 2), max(4, rw // 2), 0.32 * (0.4 + 0.6 * pulse))
            elif sel:
                add_glow(cy, cx, (55, 210, 255), max(2, room_h // 2), max(4, rw // 2), 0.24)

            # Frame characters & border colors
            if sel:
                tl, tr, bl, br, hz, vt = "╔", "╗", "╚", "╝", "═", "║"
                bcol = (255, 235, 105) if not on_fire else (255, 115, 75)
            else:
                tl, tr, bl, br, hz, vt = "┌", "┐", "└", "┘", "─", "│"
                bcol = (255, 95, 55) if on_fire else ((175, 110, 255) if breached else (70, 100, 138))

            # Top border with room name
            title = rm["name"][: max(3, rw - 4)]
            pad_l = max(0, (rw - 2 - len(title)) // 2)
            pad_r = max(0, rw - 2 - len(title) - pad_l)
            top_line = tl + (hz * pad_l) + title + (hz * pad_r) + tr
            put_str(room_top, rx, top_line[:rw], bcol)
            # Highlight title text brighter
            tcol = (255, 250, 160) if sel else ((255, 145, 95) if on_fire else (155, 225, 255))
            put_str(room_top, rx + 1 + pad_l, title, tcol)

            # Side walls + Bottom border
            for rr in range(room_top + 1, room_bot):
                put(rr, rx, vt, bcol)
                put(rr, rx + rw - 1, vt, bcol)
            put_str(room_bot, rx, (bl + (hz * max(0, rw - 2)) + br)[:rw], bcol)

            # Pressurized bulkhead duct between adjacent rooms (with venting suction arrows!)
            door_r = room_top + max(2, room_h // 2)
            if idx < 3:
                if self.venting:
                    put(door_r, rx + rw - 1, "»", (145, 250, 255))
                    put(door_r, rx + rw, "»", (145, 250, 255))
                else:
                    put(door_r, rx + rw - 1, "╢", bcol)
                    put(door_r, rx + rw, "═", (75, 115, 155))
            if idx > 0:
                if self.venting:
                    put(door_r, rx, "»", (145, 250, 255))
                else:
                    put(door_r, rx, "╟", bcol)

            # Interior Telemetry (always fits rw >= 10 and room_h >= 5!)
            in_w = max(6, rw - 2)
            o2_i = int(round(rm["o2"]))
            tmp_i = int(round(rm["temp"]))
            o2_col = (255, 70, 95) if o2_i < 30 else ((255, 210, 80) if o2_i < 65 else (90, 240, 200))
            t_col = (255, 80, 45) if tmp_i >= 120 else ((255, 205, 85) if tmp_i >= 70 else (150, 195, 230))

            # Row 1 inside: O2% + mini bar when room is wide
            if in_w >= 13:
                bars = int(round((rm["o2"] / 100.0) * 4))
                o2_s = f"O2 {o2_i:3d}% {'█' * bars}{'░' * (4 - bars)}"
            else:
                o2_s = f"O2 {o2_i:3d}%"
            put_str(room_top + 1, rx + 1, o2_s[:in_w], o2_col)

            # Row 2 inside: TEMP + pressure/heat bar
            if in_w >= 13:
                tbar = min(4, int(rm["temp"] / 85.0))
                tmp_s = f"T {tmp_i:3d}C {'▓' * tbar}{'·' * (4 - tbar)}"
            else:
                tmp_s = f"T {tmp_i:3d}C"
            put_str(room_top + 2, rx + 1, tmp_s[:in_w], t_col)

            # Row 3 inside (and extra cutaway art rows when room_h > 5!): Visual Status / Equipment
            art_top = room_top + 3
            art_bot = room_bot - 1
            for ar in range(art_top, art_bot + 1):
                mid_art = (ar == (art_top + art_bot) // 2)
                if on_fire:
                    fl = "".join(("▲", "▓", "✦", "░")[(c + int(self.t * 10) + ar) % 4] for c in range(in_w))
                    put_str(ar, rx + 1, fl, (255, 195, 75) if (ar + int(self.t * 8)) % 2 == 0 else (255, 85, 35))
                    if mid_art:
                        lbl = "!! FIRE !!"[:in_w]
                        put_str(ar, rx + 1 + max(0, (in_w - len(lbl)) // 2), lbl, (255, 250, 185))
                elif breached:
                    br_s = "".join(("╳", "░", "·")[(c + ar + int(self.t * 7)) % 3] for c in range(in_w))
                    put_str(ar, rx + 1, br_s, (185, 125, 255))
                    if mid_art:
                        lbl = "BREACH!"[:in_w]
                        put_str(ar, rx + 1 + max(0, (in_w - len(lbl)) // 2), lbl, (245, 215, 255))
                elif self.venting:
                    shift = int(self.t * 16) % 3
                    wind = "".join(("»" if (c - shift) % 3 == 0 else "─") for c in range(in_w))
                    put_str(ar, rx + 1, wind, (135, 245, 255))
                    if mid_art and idx == 3:
                        lbl = "VENTING"[:in_w]
                        put_str(ar, rx + 1 + max(0, (in_w - len(lbl)) // 2), lbl, (255, 255, 255))
                elif warning and mid_art:
                    lbl = f"!{rm['warn_kind']}!"[:in_w]
                    put_str(ar, rx + 1 + max(0, (in_w - len(lbl)) // 2), lbl, (255, 235, 85) if pulse > 0.4 else (255, 130, 55))
                elif mid_art:
                    # Nominal interior equipment graphic
                    if idx == 0:
                        core = "◈CORE◈" if pulse > 0.5 else "◇CORE◇"
                        lbl = core[:in_w]
                        put_str(ar, rx + 1 + max(0, (in_w - len(lbl)) // 2), lbl, (255, 195, 85))
                    elif idx == 1:
                        if self.cargo_qty > 0:
                            lbl = f"{self.cargo_good}x{self.cargo_qty}"[:in_w]
                            put_str(ar, rx + 1 + max(0, (in_w - len(lbl)) // 2), lbl, (125, 255, 185))
                        else:
                            lbl = "EMPTY"[:in_w]
                            put_str(ar, rx + 1 + max(0, (in_w - len(lbl)) // 2), lbl, (95, 120, 150))
                    elif idx == 2:
                        thr = "≡≡◉»" if self.warp_t > 0 else ("≡◉»" if pulse > 0.5 else "─◉▸")
                        lbl = thr[:in_w]
                        put_str(ar, rx + 1 + max(0, (in_w - len(lbl)) // 2), lbl, (115, 230, 255))
                    else:
                        lbl = "SEALED"[:in_w]
                        put_str(ar, rx + 1 + max(0, (in_w - len(lbl)) // 2), lbl, (110, 210, 170))
                elif room_h >= 7 and ar == art_top:
                    # Subtle structural ribs in tall cutaway mode
                    if idx == 0:
                        s = ("┬" + "─" * max(0, in_w - 2) + "┬")[:in_w]
                        put_str(ar, rx + 1, s, (115, 85, 45))
                    elif idx == 1:
                        crates = ("▪" * self.cargo_qty + "·" * (self.cargo_cap - self.cargo_qty))[:in_w]
                        put_str(ar, rx + 1 + max(0, (in_w - len(crates)) // 2), crates, (95, 215, 165))
                    elif idx == 2:
                        coils = ("═" * min(in_w, 6))
                        put_str(ar, rx + 1 + max(0, (in_w - len(coils)) // 2), coils, (65, 145, 205))
                    else:
                        lock = "┃┃ · ┃┃"[:in_w]
                        put_str(ar, rx + 1 + max(0, (in_w - len(lock)) // 2), lock, (75, 135, 145))

        # Tall-mode Star-Map & Relativistic Arbitrage Panel (when h >= 14)
        if has_radar:
            r0 = room_bot + 1
            best_g = max(self.prices.keys(), key=lambda g: self.next_prices[g] - self.prices[g])
            spread = self.next_prices[best_g] - self.prices[best_g]
            sig = f" [INTERCEPT] {self.next_name}: {best_g} DEMAND! {self.prices[best_g]}c -> ~{self.next_prices[best_g]}c (+{spread}c/u)"
            put_str(r0, 1, sig[: w - 2], (125, 245, 210), shake=False)
            # Local vs Next price board on r0 + 1
            board_parts = []
            for g in ("ORE", "MED", "FUEL", "CELL"):
                board_parts.append(f"{g}:{self.prices[g]}->{self.next_prices[g]}")
            board_s = "  " + "  │  ".join(board_parts)
            put_str(r0 + 1, 1, board_s[: w - 2], (165, 195, 230), shake=False)
            if r0 + 2 < h - 1:
                if self.cargo_qty > 0:
                    cur_v = self.prices[self.cargo_good]
                    diff = (cur_v - self.cargo_avg) * self.cargo_qty
                    sign = "+" if diff >= 0 else ""
                    hold_s = f" HOLD: {self.cargo_qty}/{self.cargo_cap} {self.cargo_good} (avg {self.cargo_avg}c · now {cur_v}c · {sign}{diff} CR)"
                    put_str(r0 + 2, 1, hold_s[: w - 2], (255, 225, 105) if diff >= 0 else (255, 125, 115), shake=False)
                else:
                    hold_s = f" HOLD: EMPTY (0/{self.cargo_cap}) · PRESS [↑] TO LOAD {best_g} AT {self.prices[best_g]}c"
                    put_str(r0 + 2, 1, hold_s[: w - 2], (130, 175, 210), shake=False)

        # Row h-1: Compact Market & Arbitrage Ticker (ALWAYS visible, even at h=7!)
        best_g = max(self.prices.keys(), key=lambda g: self.next_prices[g] - self.prices[g])
        if self.cargo_qty > 0:
            cur_v = self.prices[self.cargo_good]
            diff = cur_v - self.cargo_avg
            act = f"SELL {self.cargo_good} @{cur_v}c ({'+' if diff >= 0 else ''}{diff})" if diff > 0 else f"HOLD {self.cargo_good}x{self.cargo_qty}"
            t_col = (120, 255, 165) if diff > 0 else (255, 215, 95)
        else:
            act = f"BUY {best_g} @{self.prices[best_g]}c"
            t_col = (115, 235, 255)
        ticker = f" {self.sector_name}: [↑]{act} │ [↓]{self.next_name} ({best_g}~{self.next_prices[best_g]}c)"
        put_str(h - 1, 0, ticker[:w], t_col, shake=False)

        # Sparks (keep clear of room header borders for razor-sharp titles) & Popups
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            pr_i = int(round(py))
            if pr_i != room_top:
                frac = 1.0 - ttl / max(0.01, mttl)
                put(pr_i, int(round(px)), ch, _lerp_rgb(rgb0, rgb1, frac))
        for px, py, txt, ttl, rgb in self.popups:
            ri = max(1, min(h - 2, int(round(py))))
            ci = int(round(px))
            col = _lerp_rgb((35, 42, 65), rgb, min(1.0, ttl * 2.1))
            put_str(ri, ci, txt, col, shake=False)

        if self.crash_timer > 0:
            msg = "!! HULL BREACHED - SHIP LOST !!"
            mc = max(1, (w - len(msg)) // 2)
            add_glow(h // 2, w // 2, (255, 40, 65), 2, 12, 0.55)
            put_str(h // 2, mc, msg[: w - 2], (255, 230, 225), shake=False)

        # Row 0 HUD
        hull_i = int(round(self.hull))
        left_h = f"HULL {hull_i:3d}% · {self.credits}CR · BAY {self.cargo_qty}/{self.cargo_cap}"
        hcol = (255, 70, 95) if hull_i < 35 else ((255, 205, 75) if hull_i < 70 else (95, 250, 165))
        for i, ch in enumerate(left_h):
            if i < 9:
                col = hcol
            elif i < 19:
                col = (255, 230, 95)
            else:
                col = (115, 225, 255)
            put(0, 1 + i, ch, col, shake=False)

        right_h = f"AUTO · {int(self.score):04d}" if self.auto_mode else f"x{max(1, self.streak)} · {int(self.score):05d}"
        rx_h = max(len(left_h) + 2, w - len(right_h) - 1)
        put_str(0, rx_h, right_h, (255, 225, 95) if not self.auto_mode else (105, 205, 245), shake=False)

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

        # Bottom Row (index h): Ship Hull + Avg O2 Gauge Rail
        avg_o2 = int(round(sum(rm["o2"] for rm in self.rooms) * 0.25))
        tag = f" O2:{avg_o2:3d}% │ {'VENT' if self.venting else 'SEAL'} "
        bar_w = max(8, w - len(tag))
        fill = int(round((self.hull / 100.0) * bar_w))
        rail_s = ("━" * fill) + ("─" * (bar_w - fill)) + tag
        rail_s = rail_s[:w] if len(rail_s) >= w else rail_s + ("─" * (w - len(rail_s)))

        if not use_color:
            rows.append(rail_s)
            return rows

        out, cur_fg, cur_bg = [], None, None
        for c in range(w):
            ch = rail_s[c]
            if c < fill:
                fg = hcol
                bg = (16, 26, 20) if hull_i >= 70 else ((28, 22, 12) if hull_i >= 35 else (32, 12, 16))
            elif c < bar_w:
                fg, bg = (48, 60, 88), (9, 11, 20)
            else:
                fg = (130, 245, 255) if self.venting else ((95, 240, 185) if avg_o2 >= 50 else (255, 95, 110))
                bg = (12, 22, 30) if self.venting else (10, 14, 22)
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
