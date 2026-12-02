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


_ROACH_SPECS = (
    ("CYBER", (85, 240, 255)),
    ("NITRO", (255, 195, 65)),
    ("VOID", (195, 115, 255)),
    ("APEX", (110, 255, 160)),
    ("RUST", (255, 105, 95)),
)


class Game:
    TITLE = "TURBO ROACH BETS"
    CONTROLS = "[↑/↓] Бегун · [Space] Ставка/Старт · [←/→] Сумма · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # Dynamically scales for height 7..22, width 56..112!
        self.sfx = sfx

        self.bankroll = 1000
        self.bet_tiers = (50, 100, 250, 500)
        self.bet_idx = 1
        self.best = 1000
        self.score = 1000.0

        self.sel_idx = 0
        self.backed_idx = None
        self.active_bet = 0
        self.locked_odds = 0.0
        self.heat_num = 0
        self.last_winner = -1
        self.recent_winners = []  # [(heat_num, name, odds, rgb)]

        self.state = "BETTING"  # BETTING | RACING | FINISH
        self.state_t = 0.0
        self.bot_bet_cd = 0.45
        self.runners = []
        self.pool = [0] * 5
        self.odds = [2.0] * 5
        self.finish_order = []
        self.commentary = "PICK RUNNER [↑/↓] · [Space] BET & START RACE"
        self.commentary_rgb = (130, 225, 250)

        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.crash_timer = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 82
        self.auto_mode = True
        self.ever_played = False
        self.last_input_t = 0.0
        self.crashed_after_done = False
        self.t = 0.0
        self.particles = []

        self._setup_heat(auto_start=True)

    def _track_layout(self):
        # Dynamic lane stride & Tote Board placement based on terminal height!
        if self.h >= 18:
            header_r = 1
            lane_top = 2
            lane_stride = 2  # Wide 2-row lanes with glowing skid rails!
            tote_top = lane_top + 10 + 1  # Row 13+
        elif self.h >= 12:
            header_r = 1
            lane_top = 2
            lane_stride = 1
            tote_top = lane_top + 6  # Row 8+
        else:
            header_r = None
            lane_top = 1
            lane_stride = 1
            tote_top = None
        return header_r, lane_top, lane_stride, tote_top

    def _lane_row(self, idx):
        _, lane_top, lane_stride, _ = self._track_layout()
        return lane_top + idx * lane_stride

    def _recalc_odds(self):
        tot = sum(self.pool)
        # Pari-Mutuel odds with 5% rake: Odds_i = (S_pool * 0.95) / S_i
        for i in range(5):
            raw = (tot * 0.95) / float(max(1, self.pool[i]))
            self.odds[i] = max(1.15, min(18.0, round(raw, 2)))

    def _setup_heat(self, auto_start=False):
        self.heat_num += 1
        self.runners = []
        self.pool = [0] * 5
        self.finish_order = []
        self.backed_idx = None
        self.active_bet = 0
        self.locked_odds = 0.0

        for idx, (name, rgb) in enumerate(_ROACH_SPECS):
            base_spd = random.uniform(16.5, 21.0)
            stamina = random.uniform(0.86, 1.06)
            stumble_p = random.uniform(0.06, 0.16)
            burst = random.uniform(1.18, 1.48)
            puddle_aff = random.uniform(0.45, 0.95)
            puddles = sorted(random.sample([22, 34, 48, 60, 72], random.randint(2, 3)))
            self.runners.append({
                "idx": idx,
                "name": name,
                "rgb": rgb,
                "base_spd": base_spd,
                "stamina": stamina,
                "stumble_p": stumble_p,
                "burst": burst,
                "puddle_aff": puddle_aff,
                "puddles": puddles,
                "pos": 0.0,
                "stumble_t": 0.0,
                "bursting": False,
                "in_puddle": False,
                "done_t": None,
            })
            rating = (base_spd - 14.0) * stamina * (1.0 - stumble_p * 0.6)
            hype = 1.35 if idx == self.last_winner else random.uniform(0.65, 1.55)
            self.pool[idx] = int(max(90, rating * hype * random.uniform(45.0, 95.0)))

        self._recalc_odds()
        self.state = "BETTING"
        self.state_t = 0.0
        self.commentary = "PARI-MUTUEL OPEN · [↑/↓] RUNNER · [Space] BET & RACE!"
        self.commentary_rgb = (130, 225, 250)
        if auto_start:
            self.sel_idx = random.randint(0, 4)
            self._place_bet_and_start(from_user=False)

    def _sparks(self, x, y, count, rgb0, rgb1=(255, 110, 45)):
        for _ in range(count):
            ttl = random.uniform(0.18, 0.50)
            self.particles.append([
                x + random.uniform(-0.8, 0.8),
                y + random.uniform(-0.3, 0.3),
                random.uniform(-14.0, 14.0),
                random.uniform(-4.8, 4.8),
                random.choice(["✦", "✧", "*", "·", "°"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _take_control(self):
        self.last_input_t = time.monotonic()
        if self.auto_mode:
            self.auto_mode = False
            self.ever_played = True
            self.bankroll = 1000
            self.best = 1000
            self._setup_heat(auto_start=False)

    def _place_bet_and_start(self, from_user=False):
        if self.state != "BETTING":
            return
        bet = self.bet_tiers[self.bet_idx]
        if self.bankroll < bet:
            self.bankroll = 1000
        self.active_bet = min(self.bankroll, bet)
        self.bankroll -= self.active_bet
        self.backed_idx = self.sel_idx
        self.pool[self.backed_idx] += self.active_bet
        self._recalc_odds()
        self.locked_odds = self.odds[self.backed_idx]
        self.state = "RACING"
        self.state_t = 0.0
        rname = self.runners[self.backed_idx]["name"]
        self.commentary = f"GATES OPEN! BACKING {rname} @ {self.locked_odds:.2f}x (POOL {sum(self.pool)} CR)"
        self.commentary_rgb = (255, 235, 105)
        if from_user:
            self.sfx.play("boost")

    def on_key(self, action):
        self._take_control()
        if self.state == "FINISH":
            if action in ("action", "slow"):
                self._setup_heat(auto_start=False)
                self.sfx.play("select")
            elif action == "jump":
                self.sel_idx = (self.sel_idx - 1) % 5
                self.sfx.play("select")
            elif action == "down":
                self.sel_idx = (self.sel_idx + 1) % 5
                self.sfx.play("select")
            return
        if self.state == "BETTING":
            if action == "jump":
                self.sel_idx = (self.sel_idx - 1) % 5
                self.sfx.play("select")
            elif action == "down":
                self.sel_idx = (self.sel_idx + 1) % 5
                self.sfx.play("select")
            elif action == "left":
                self.bet_idx = max(0, self.bet_idx - 1)
                self.sfx.play("select")
            elif action == "right":
                self.bet_idx = min(len(self.bet_tiers) - 1, self.bet_idx + 1)
                self.sfx.play("select")
            elif action in ("action", "slow"):
                self._place_bet_and_start(from_user=True)

    def _finish_heat(self, download_done):
        self.state = "FINISH"
        self.state_t = 0.0
        win_idx = self.finish_order[0]
        self.last_winner = win_idx
        w_run = self.runners[win_idx]
        win_odds = self.odds[win_idx]
        self.recent_winners.insert(0, (self.heat_num, w_run["name"], win_odds, w_run["rgb"]))
        self.recent_winners = self.recent_winners[:6]

        fx = max(20, self.w - 6)
        self._sparks(fx, self._lane_row(win_idx), 22, (255, 248, 155), w_run["rgb"])

        if self.backed_idx == win_idx:
            payout = int(round(self.active_bet * self.locked_odds))
            profit = payout - self.active_bet
            self.bankroll += payout
            self.score = float(self.bankroll)
            self.border_flash = 0.34
            self.border_flash_col = 226
            self.shake_t = 0.24
            self.shake_mag = 1.2
            self.commentary = f"PHOTO FINISH! {w_run['name']} WINS ({win_odds:.2f}x)! +{profit} CR · [Space] NEXT"
            self.commentary_rgb = (120, 255, 165)
            if not self.auto_mode:
                self.best = max(self.best, self.bankroll)
                self.sfx.play("win")
        else:
            self.score = float(self.bankroll)
            self.border_flash = 0.22
            self.border_flash_col = 196
            self.commentary = f"{w_run['name']} WINS HEAT #{self.heat_num} ({win_odds:.2f}x) · [Space] NEXT HEAT"
            self.commentary_rgb = (255, 115, 125)
            if not self.auto_mode:
                self.sfx.play("crash")
                if download_done and self.bankroll < self.bet_tiers[0]:
                    self.crashed_after_done = True

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.state_t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0.0:
            self.shake_mag = 0.0

        _, lane_top, _, _ = self._track_layout()
        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] < self.w and lane_top <= p[1] < self.h
        ]

        if self.state == "BETTING":
            # Live Pari-Mutuel crowd money trickle while betting window is open!
            self.bot_bet_cd -= dt
            if self.bot_bet_cd <= 0.0:
                self.bot_bet_cd = random.uniform(0.35, 0.70)
                bi = random.randint(0, 4)
                self.pool[bi] += random.choice((25, 50, 75))
                self._recalc_odds()
            if self.auto_mode and self.state_t >= 1.1:
                self.sel_idx = random.randint(0, 4)
                self._place_bet_and_start(from_user=False)
            return

        if self.state == "FINISH":
            if random.random() < dt * 4.5 and self.finish_order:
                w_idx = self.finish_order[0]
                self._sparks(
                    random.uniform(self.w * 0.45, self.w - 4),
                    self._lane_row(w_idx),
                    6,
                    (255, 245, 145),
                    self.runners[w_idx]["rgb"],
                )
            if self.auto_mode and self.state_t >= 2.0:
                self._setup_heat(auto_start=True)
            return

        # RACING simulation
        track_x0 = 14
        track_w = max(20, self.w - track_x0 - 4)
        for r in self.runners:
            if r["done_t"] is not None:
                continue
            spd = r["base_spd"] * random.uniform(0.76, 1.24)
            if r["pos"] > 50.0:
                spd *= r["stamina"]
            # Curve drag zone [50..68]
            if 50.0 <= r["pos"] <= 68.0:
                spd *= 0.92
            in_pud = any(abs(r["pos"] - p) < 4.0 for p in r["puddles"])
            r["in_puddle"] = in_pud
            lr = self._lane_row(r["idx"])
            if in_pud:
                spd *= r["puddle_aff"]
                if random.random() < dt * 7.5:
                    sx = track_x0 + (r["pos"] / 100.0) * track_w
                    self._sparks(sx, lr, 2, (95, 235, 255), (35, 115, 200))
            if r["stumble_t"] > 0.0:
                r["stumble_t"] = max(0.0, r["stumble_t"] - dt)
                spd *= 0.35
            elif random.random() < r["stumble_p"] * dt * 1.35:
                r["stumble_t"] = 0.38
                sx = track_x0 + (r["pos"] / 100.0) * track_w
                self._sparks(sx, lr, 4, (255, 195, 75), (165, 65, 35))
                self.commentary = f"{r['name']} STUMBLED ON LANE {r['idx'] + 1}!"
                self.commentary_rgb = (255, 175, 75)
            # Final stretch TURBO STRAIGHT [72..100]
            if r["pos"] >= 72.0 and r["stumble_t"] <= 0.0:
                if not r["bursting"]:
                    r["bursting"] = True
                    self.commentary = f"{r['name']} IGNITES FINISH-LINE TURBO!!"
                    self.commentary_rgb = r["rgb"]
                spd *= r["burst"]
                if random.random() < dt * 12.0:
                    sx = track_x0 + (r["pos"] / 100.0) * track_w - 2
                    self._sparks(sx, lr, 2, (255, 240, 125), r["rgb"])

            r["pos"] = min(100.0, r["pos"] + spd * dt)
            if r["pos"] >= 100.0:
                r["done_t"] = self.state_t
                self.finish_order.append(r["idx"])

        if self.finish_order:
            rem = sorted(
                [r for r in self.runners if r["idx"] not in self.finish_order],
                key=lambda x: -x["pos"],
            )
            for r in rem:
                self.finish_order.append(r["idx"])
            self._finish_heat(download_done)

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [[[9, 10, 20] if r == 0 else [7, 9, 16 + (r % 2) * 3] for _ in range(w)] for r in range(h)]

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0

        def add_glow(r0, c0, rgb, rad_r, rad_c, strength=1.0):
            if not use_color:
                return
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
                c += sh_x
            if 0 <= r < h and 0 <= c < w:
                chars[r][c] = ch
                fgs[r][c] = fg
                if bg_override is not None:
                    bgs[r][c] = list(bg_override)

        header_r, lane_top, lane_stride, tote_top = self._track_layout()
        track_x0 = 14
        fin_x = w - 3
        track_w = max(16, fin_x - track_x0)
        pulse = 0.5 + 0.5 * math.sin(self.t * 8.0)
        lead_idx = max(range(5), key=lambda i: self.runners[i]["pos"])

        # Track Surface Zone Header on tall viewports (height >= 12)
        if header_r is not None:
            for i, ch in enumerate("RUNNER  ODDS"):
                put(header_r, 1 + i, ch, (110, 130, 168), shake=False)
            put(header_r, 13, "┬", (48, 64, 98), shake=False)
            zones = (
                (0.0, "START", (120, 175, 220)),
                (0.22, "~ PUDDLES ~", (75, 210, 250)),
                (0.52, "CURVE", (210, 175, 110)),
                (0.73, "» TURBO »", (255, 220, 85)),
            )
            for frac, zlbl, zcol in zones:
                zx = track_x0 + int(round(frac * (track_w - 4)))
                for i, ch in enumerate(zlbl):
                    if zx + i < fin_x:
                        put(header_r, zx + i, ch, zcol, shake=False)
            put(header_r, fin_x, "F", (255, 240, 130), shake=False)
            put(header_r, fin_x + 1, "N", (255, 240, 130), shake=False)

        # 5 live ASCII race lanes (1-row compact or 2-row wide turf lanes!)
        turbo_x = track_x0 + int(round(0.72 * track_w))
        for i, r in enumerate(self.runners):
            rr = lane_top + i * lane_stride
            is_sel = (i == self.sel_idx and self.state == "BETTING")
            is_backed = (i == self.backed_idx)

            mark = "▸" if (is_sel or is_backed) else " "
            lbl = f"{mark}{r['name']:<5s} {self.odds[i]:4.1f}x"
            bg_lbl = (26, 36, 56) if (is_sel or is_backed) else None
            fg_lbl = _lerp_rgb(r["rgb"], (255, 255, 255), 0.35 * pulse) if (is_sel or is_backed) else r["rgb"]
            for ci, ch in enumerate(lbl[:13]):
                put(rr, ci, ch, fg_lbl, shake=False, bg_override=bg_lbl)
            put(rr, 13, "│", (42, 56, 86), shake=False)

            # Lane track dots, turbo straight tint & puddles
            for cx in range(track_x0, fin_x):
                if cx == turbo_x:
                    put(rr, cx, "┆", (125, 102, 42), shake=False)
                elif cx % 4 == 0:
                    put(rr, cx, "·", (48, 44, 34) if cx > turbo_x else (28, 36, 58), shake=False)
            for pud in r["puddles"]:
                px = track_x0 + int(round((pud / 100.0) * (track_w - 3)))
                for dx in range(3):
                    wave_c = (65, 195, 245) if ((int(self.t * 5) + dx) % 2 == 0) else (45, 145, 215)
                    put(rr, px + dx, "~", wave_c, shake=False, bg_override=(12, 26, 44))

            # Checkered finish line
            f_ch = "▓" if ((rr + int(self.t * 4)) % 2 == 0) else "▒"
            put(rr, fin_x, f_ch, (240, 245, 255), shake=False)
            put(rr, fin_x + 1, "░" if f_ch == "▓" else "▓", (145, 155, 180), shake=False)

            # Animated ASCII Turbo Roach sprite!
            wide_spr = w >= 74
            spr_w = 5 if wide_spr else 4
            rx = track_x0 + int(round((r["pos"] / 100.0) * (track_w - spr_w)))
            leg = int(self.t * 14 + i) % 2
            if r["stumble_t"] > 0.0:
                spr = "*!╬>" if wide_spr else "*!>"
                scol = (255, 185, 70)
            elif r["bursting"]:
                if wide_spr:
                    spr = "»═╬◉>" if leg == 0 else "≈═╬◉>"
                else:
                    spr = "»═╬>" if leg == 0 else "≈═╬>"
                scol = _lerp_rgb(r["rgb"], (255, 250, 155), 0.55)
            else:
                if wide_spr:
                    spr = " ═╬◉>" if leg == 0 else " ─╬◉>"
                else:
                    spr = "═╬>" if leg == 0 else "─╬>"
                scol = r["rgb"]

            if is_backed or (self.state == "RACING" and i == lead_idx):
                add_glow(rr, rx + 2, r["rgb"], 1, 4, 0.36 if is_backed else 0.24)
            for si, ch in enumerate(spr):
                if ch != " ":
                    put(rr, rx + si, ch, scol)

            # Wide 2-row lane divider + turbo tire-skid trail when lane_stride == 2!
            if lane_stride >= 2 and rr + 1 < h:
                sub_r = rr + 1
                put(sub_r, 13, "│", (34, 46, 74), shake=False)
                for cx in range(track_x0, fin_x):
                    if cx < rx and (rx - cx) <= (10 if r["bursting"] else 4) and self.state == "RACING":
                        put(sub_r, cx, "─" if r["bursting"] else "·", _lerp_rgb((30, 38, 60), r["rgb"], 0.45), shake=False)
                    elif cx % 3 == 0:
                        put(sub_r, cx, "─", (24, 30, 48), shake=False)
                put(sub_r, fin_x, "░" if f_ch == "▓" else "▓", (130, 140, 165), shake=False)

        # Live commentary / bet banner row
        if tote_top is not None:
            comm_r = tote_top - 1
        else:
            comm_r = h - 1
        if self.state == "BETTING":
            cur_bet = self.bet_tiers[self.bet_idx]
            sel_r = self.runners[self.sel_idx]
            c_txt = f"BACK {sel_r['name']} ({self.odds[self.sel_idx]:.2f}x) · BET {cur_bet} CR [←/→] · [Space] START RACE!"
            c_rgb = (255, 235, 105)
        else:
            c_txt = self.commentary
            c_rgb = self.commentary_rgb
        cx0 = max(1, (w - len(c_txt)) // 2)
        for i, ch in enumerate(c_txt[: w - 2]):
            put(comm_r, cx0 + i, ch, c_rgb, shake=False)

        # LIVE PARI-MUTUEL TOTE BOARD on tall viewports (height >= 12)!
        if tote_top is not None and tote_top + 1 < h:
            tot_p = float(max(1, sum(self.pool)))
            hdr_t = "PARI-MUTUEL TOTE BOARD  │  POOL    SHARE   ODDS   CROWD MONEY BAR"
            for i, ch in enumerate(hdr_t[: w - 2]):
                put(tote_top, 1 + i, ch, (110, 175, 225), shake=False)
            standings = sorted(range(5), key=lambda k: -self.runners[k]["pos"])
            rank_of = {r_i: pos_i + 1 for pos_i, r_i in enumerate(standings)}
            bar_w = max(8, min(28, w - 54))
            for idx, r in enumerate(self.runners):
                tr = tote_top + 1 + idx
                if tr >= h:
                    break
                share = (self.pool[idx] / tot_p) * 100.0
                bfill = int(round((self.pool[idx] / tot_p) * bar_w * 2.2))
                bfill = max(1, min(bar_w, bfill))
                bar_s = ("█" * bfill) + ("░" * (bar_w - bfill))
                is_hi = (idx == self.backed_idx) or (self.state == "BETTING" and idx == self.sel_idx)
                tag = f"#{rank_of[idx]}" if self.state != "BETTING" else ("▸ " if is_hi else "  ")
                row_s = f"{tag} {r['name']:<5s}  {self.pool[idx]:5d} CR  {share:4.1f}%  {self.odds[idx]:5.2f}x  {bar_s}"
                rcol = _lerp_rgb(r["rgb"], (255, 255, 255), 0.35) if is_hi else r["rgb"]
                rbg = (22, 30, 48) if is_hi else None
                for ci, ch in enumerate(row_s[: w - 2]):
                    put(tr, 1 + ci, ch, rcol, shake=False, bg_override=rbg)

            # Extra bottom row for recent heat winners if room exists
            hist_r = tote_top + 6
            if hist_r < h and self.recent_winners:
                hx = 1
                for ch in "RECENT WINNERS: ":
                    if hx < w - 1:
                        put(hist_r, hx, ch, (125, 145, 185), shake=False)
                        hx += 1
                for hno, hnm, hodds, hrgb in self.recent_winners:
                    tok = f"#{hno} {hnm}({hodds:.1f}x)  "
                    if hx + len(tok) >= w:
                        break
                    for ch in tok:
                        put(hist_r, hx, ch, hrgb, shake=False)
                        hx += 1

        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            put(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))

        # Top HUD
        tot_pool = sum(self.pool)
        left_h = f"POOL {tot_pool} CR · 5% RAKE · HEAT #{self.heat_num}" if not self.auto_mode else f"AUTO DEMO · POOL {tot_pool} CR"
        for i, ch in enumerate(left_h):
            put(0, 1 + i, ch, (115, 225, 250), shake=False)
        right_h = f"BANK {self.bankroll} CR · PEAK {self.best}"
        rhx = max(len(left_h) + 2, w - len(right_h) - 1)
        for i, ch in enumerate(right_h):
            put(0, rhx + i, ch, (255, 235, 110), shake=False)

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

        # Bottom proportional Pari-Mutuel betting pool distribution bar
        tot = float(max(1, sum(self.pool)))
        rail = []
        used = 0
        for idx in range(5):
            seg = w - used if idx == 4 else max(1, int(round((self.pool[idx] / tot) * w)))
            seg = min(seg, w - used)
            col = self.runners[idx]["rgb"]
            bg = (col[0] // 5, col[1] // 5, col[2] // 5)
            ch = "━" if idx == self.backed_idx or (self.state == "BETTING" and idx == self.sel_idx) else "▬"
            for _ in range(seg):
                rail.append((ch, col, bg))
            used += seg
        while len(rail) < w:
            rail.append(("─", (45, 58, 88), (10, 12, 22)))

        if not use_color:
            rows.append("".join(ch for ch, _, _ in rail))
            return rows
        out, cur_fg, cur_bg = [], None, None
        for ch, fg, bg in rail:
            if fg != cur_fg or bg != cur_bg:
                out.append(f"\x1b[38;2;{fg[0]};{fg[1]};{fg[2]};48;2;{bg[0]};{bg[1]};{bg[2]}m")
                cur_fg, cur_bg = fg, bg
            out.append(ch)
        out.append("\x1b[0m")
        rows.append("".join(out))
        return rows
