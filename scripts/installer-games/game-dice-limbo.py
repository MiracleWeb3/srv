import hashlib
import hmac
import math
import random
import secrets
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


_BRAILLE_BITS = (
    (0x01, 0x08),
    (0x02, 0x10),
    (0x04, 0x20),
    (0x40, 0x80),
)

_LIMBO_TARGETS = (1.25, 1.50, 2.00, 3.00, 5.00, 10.0, 25.0, 50.0)


class Game:
    TITLE = "DICE // LIMBO LAB"
    CONTROLS = "[Space] Бросок · [←/→] Цель · [↑/↓] Режим · [c/x] SIM 10K · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # Dynamically scales for height 7..22, width 56..112!
        self.sfx = sfx
        self.server_seed = secrets.token_hex(16)
        self.client_seed = "srv-dice-lab"
        self.nonce = 0
        self.commit_short = hashlib.sha256(self.server_seed.encode()).hexdigest()[:6]

        self.bankroll = 1000
        self.bet = 100
        self.best = 1000
        self.score = 1000.0

        self.mode = "DICE"  # "DICE" | "LIMBO"
        self.dice_target = 50.0
        self.limbo_idx = 2  # 2.00x

        self.last_roll = 42.18
        self.disp_roll = 42.18
        self.last_limbo = 2.34
        self.disp_limbo = 2.34
        self.last_win = True
        self.roll_anim_t = 0.0
        self.last_banner = "[Space] ROLL  ·  [c/x] MARTINGALE 10K SIM"
        self.last_banner_rgb = (125, 225, 250)
        self.history = [(42.18, True, "DICE"), (71.04, False, "DICE"), (18.65, True, "DICE"), (63.40, False, "DICE")]

        # 10,000-round Martingale Backtester telemetry (20 sessions x 500 rounds)
        self.sim_curve = []
        self.sim_ruin_pct = 0.0
        self.sim_max_streak = 0
        self.sim_avg_end = 0
        self.sim_peak_bal = 1000
        self.sim_buckets = [0, 0, 0, 0]  # [Ruined, Loss<1K, Profit 1-2K, Moon 2K+]
        self.sim_flash = 0.0
        self.sim_reveal = 1.0
        self.sim_runs = 0

        self.auto_cd = 0.55
        self.auto_ticks = 0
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

        self._run_martingale_10k(from_user=False)

    def _pf_float(self, tag="roll"):
        self.nonce += 1
        msg = f"{self.client_seed}:{tag}:{self.nonce}".encode()
        dig = hmac.new(self.server_seed.encode(), msg, hashlib.sha256).digest()
        bits52 = int.from_bytes(dig[:7], "big") >> 4
        return bits52 / float(1 << 52)

    def _current_prob_mult(self):
        if self.mode == "DICE":
            prob = self.dice_target / 100.0
            mult = math.floor((99.0 / self.dice_target) * 100.0) / 100.0
            return prob, mult
        mult = _LIMBO_TARGETS[self.limbo_idx]
        prob = min(0.99, 0.99 / mult)
        return prob, mult

    def _run_martingale_10k(self, from_user=False):
        """Instant 10,000-round Martingale Strategy Backtester (20 sessions x 500 rounds)."""
        prob, mult = self._current_prob_mult()
        self.sim_runs += 1
        seed_int = int.from_bytes(
            hmac.new(
                self.server_seed.encode(),
                f"sim10k:{self.sim_runs}:{self.nonce}".encode(),
                hashlib.sha256,
            ).digest()[:8],
            "big",
        )
        rng = random.Random(seed_int)
        base_bet = 15.0
        table_cap = 640.0
        start_bal = 1000.0
        sessions = 20
        rds_per = 500

        ruins = 0
        max_streak = 0
        end_total = 0.0
        peak_bal = start_bal
        buckets = [0, 0, 0, 0]
        best_curve = None

        for _ in range(sessions):
            bal = start_bal
            bet = base_bet
            streak = 0
            trace = [bal]
            ruined = False
            for r_i in range(rds_per):
                if bal < base_bet:
                    ruined = True
                    bal = 0.0
                    if (r_i & 3) == 0:
                        trace.append(0.0)
                    continue
                wager = min(bet, bal, table_cap)
                if rng.random() < prob:
                    bal += wager * (mult - 1.0)
                    if bal > peak_bal:
                        peak_bal = bal
                    bet = base_bet
                    streak = 0
                else:
                    bal -= wager
                    streak += 1
                    if streak > max_streak:
                        max_streak = streak
                    bet = min(table_cap, bet * 2.0)
                if (r_i & 3) == 0:
                    trace.append(bal)
            if ruined or bal < base_bet:
                ruins += 1
                buckets[0] += 1
            elif bal < start_bal:
                buckets[1] += 1
            elif bal < start_bal * 2.0:
                buckets[2] += 1
            else:
                buckets[3] += 1
            end_total += bal
            # Pick a dramatic sawtooth-climb-into-cliff curve when available
            if best_curve is None or (ruined and best_curve[-1] > 0.0):
                best_curve = trace

        self.sim_curve = best_curve or [start_bal]
        self.sim_ruin_pct = (ruins / float(sessions)) * 100.0
        self.sim_max_streak = max_streak
        self.sim_avg_end = int(round(end_total / sessions))
        self.sim_peak_bal = int(round(peak_bal))
        self.sim_buckets = buckets
        self.sim_flash = 0.55
        self.sim_reveal = 0.08 if from_user else 0.35
        if from_user:
            self.border_flash = 0.26
            self.border_flash_col = 51
            self.sfx.play("laser")
            self.last_banner = f"SIM 10K DONE: RUIN {self.sim_ruin_pct:.0f}% · MAX {max_streak}L · AVG {self.sim_avg_end} CR"
            self.last_banner_rgb = (105, 240, 255)

    def _sparks(self, x, y, count, rgb0, rgb1=(145, 25, 45)):
        for _ in range(count):
            ttl = random.uniform(0.18, 0.45)
            self.particles.append([
                x + random.uniform(-0.8, 0.8),
                y + random.uniform(-0.3, 0.3),
                random.uniform(-14.0, 14.0),
                random.uniform(-4.5, 4.5),
                random.choice(["✦", "✧", "*", "·"]),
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

    def _do_roll(self, from_user=False, download_done=False):
        if self.bankroll < self.bet:
            self.bankroll = 1000
        self.bankroll -= self.bet
        u = self._pf_float("dice" if self.mode == "DICE" else "limbo")
        _, mult = self._current_prob_mult()
        self.roll_anim_t = 0.22

        if self.mode == "DICE":
            r_val = math.floor(u * 10000.0) / 100.0
            self.last_roll = r_val
            won = r_val < self.dice_target
            self.history.insert(0, (r_val, won, "DICE"))
        else:
            raw = 0.99 / max(1e-6, 1.0 - min(0.9999, u))
            c_val = min(999.99, max(1.00, math.floor(raw * 100.0) / 100.0))
            self.last_limbo = c_val
            won = c_val >= mult
            self.history.insert(0, (c_val, won, "LIMBO"))
        self.history = self.history[:12]
        self.last_win = won

        if won:
            payout = int(round(self.bet * mult))
            profit = payout - self.bet
            self.bankroll += payout
            self.score = float(self.bankroll)
            self.border_flash = 0.22
            self.border_flash_col = 226 if mult >= 3.0 else 82
            if self.mode == "DICE":
                sx = 2 + (self.last_roll / 100.0) * max(12, self.w - 18)
                self._sparks(sx, 2.0, 12, (145, 255, 190), (255, 235, 95))
                self.last_banner = f"ROLL {self.last_roll:05.2f} < {self.dice_target:.0f} · WIN +{profit} CR ({mult:.2f}x)!"
            else:
                self._sparks(self.w * 0.45, 2.0, 14, (255, 245, 140), (95, 245, 165))
                self.last_banner = f"LIMBO {self.last_limbo:.2f}x >= {mult:.2f}x · WIN +{profit} CR!"
            self.last_banner_rgb = (120, 255, 165)
            if from_user and not self.auto_mode:
                self.best = max(self.best, self.bankroll)
                self.sfx.play("win" if mult >= 3.0 else "coin")
        else:
            self.score = float(self.bankroll)
            self.shake_t = 0.16
            self.shake_mag = 1.0
            self.border_flash = 0.18
            self.border_flash_col = 196
            if self.mode == "DICE":
                sx = 2 + (self.last_roll / 100.0) * max(12, self.w - 18)
                self._sparks(sx, 2.0, 8, (255, 130, 130), (195, 28, 52))
                self.last_banner = f"ROLL {self.last_roll:05.2f} >= {self.dice_target:.0f} · MISS -{self.bet} CR"
            else:
                self._sparks(self.w * 0.45, 2.0, 10, (255, 125, 125), (195, 25, 50))
                self.last_banner = f"LIMBO {self.last_limbo:.2f}x < {mult:.2f}x · MISS -{self.bet} CR"
            self.last_banner_rgb = (255, 85, 105)
            if from_user and not self.auto_mode:
                self.sfx.play("crash")
                if download_done and self.bankroll < self.bet:
                    self.crashed_after_done = True

    def on_key(self, action):
        self._take_control()
        if action == "left":
            if self.mode == "DICE":
                self.dice_target = max(5.0, self.dice_target - 5.0)
            else:
                self.limbo_idx = max(0, self.limbo_idx - 1)
            self.sfx.play("select")
        elif action == "right":
            if self.mode == "DICE":
                self.dice_target = min(95.0, self.dice_target + 5.0)
            else:
                self.limbo_idx = min(len(_LIMBO_TARGETS) - 1, self.limbo_idx + 1)
            self.sfx.play("select")
        elif action in ("jump", "down"):
            self.mode = "LIMBO" if self.mode == "DICE" else "DICE"
            self.sfx.play("deflect")
            self._run_martingale_10k(from_user=False)
        elif action == "action":
            self._do_roll(from_user=True)
        elif action == "slow":
            self._run_martingale_10k(from_user=True)

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.sim_flash = max(0.0, self.sim_flash - dt)
        if self.sim_reveal < 1.0:
            self.sim_reveal = min(1.0, self.sim_reveal + dt * 2.2)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0.0:
            self.shake_mag = 0.0

        if self.roll_anim_t > 0.0:
            self.roll_anim_t = max(0.0, self.roll_anim_t - dt)
            self.disp_roll = random.uniform(0.0, 99.99) if self.roll_anim_t > 0.05 else self.last_roll
            self.disp_limbo = round(1.0 + random.random() * 9.0, 2) if self.roll_anim_t > 0.05 else self.last_limbo
        else:
            self.disp_roll = self.last_roll
            self.disp_limbo = self.last_limbo

        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] < self.w and 1 <= p[1] < self.h
        ]

        if self.auto_mode:
            self.auto_cd -= dt
            if self.auto_cd <= 0.0:
                self.auto_cd = 0.65
                self.auto_ticks += 1
                if self.auto_ticks % 6 == 0:
                    self._run_martingale_10k(from_user=False)
                elif self.auto_ticks % 9 == 0:
                    self.mode = "LIMBO" if self.mode == "DICE" else "DICE"
                    self._run_martingale_10k(from_user=False)
                else:
                    self._do_roll(from_user=False, download_done=download_done)

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [[[9, 10, 20] if r == 0 else [7, 9, 16 + min(10, r)] for _ in range(w)] for r in range(h)]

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

        prob, mult = self._current_prob_mult()
        tall = h >= 11

        # Row 1: Mode & target readout (compact-aware for w=52..62)
        if self.mode == "DICE":
            if w < 64:
                r1 = f"[DICE] <{self.dice_target:4.1f}  {mult:5.2f}x  {prob*100:4.1f}% WIN  1% EDGE"
            else:
                r1 = f"[DICE] UNDER {self.dice_target:4.1f}  ·  MULT {mult:5.2f}x  ·  WIN {prob*100:4.1f}%  ·  EDGE 1%"
            r1_c = (115, 240, 255)
        else:
            if w < 64:
                r1 = f"[LIMBO] >={mult:5.2f}x  {prob*100:4.1f}% WIN  BET {self.bet}"
            else:
                r1 = f"[LIMBO] TARGET {mult:5.2f}x  ·  WIN {prob*100:4.1f}%  ·  BET {self.bet} CR  ·  EDGE 1%"
            r1_c = (255, 210, 95)
        for i, ch in enumerate(r1):
            if 1 + i < w - 1:
                put(1, 1 + i, ch, r1_c, shake=False)

        # Row 2 (+ Row 3 ruler in tall mode): Dice slider OR Limbo ticker
        if self.mode == "DICE":
            bar_x0 = 2
            bar_w = max(24, w - 18)
            split_c = bar_x0 + int(round((self.dice_target / 100.0) * (bar_w - 1)))
            needle_c = bar_x0 + int(round((self.disp_roll / 100.0) * (bar_w - 1)))
            for i in range(bar_w):
                cx = bar_x0 + i
                if cx == split_c:
                    put(2, cx, "┃", (255, 235, 110), shake=False)
                elif cx < split_c:
                    put(2, cx, "━", (65, 235, 145), shake=False)
                else:
                    put(2, cx, "━", (235, 65, 92), shake=False)
            ncol = (135, 255, 185) if self.last_win else (255, 90, 110)
            add_glow(2, needle_c, ncol, 1, 4, 0.48)
            put(2, needle_c, "◆", (255, 255, 255))
            r_tag = f" {self.disp_roll:05.2f} {'WIN' if self.last_win else 'LOSE'}"
            for i, ch in enumerate(r_tag):
                put(2, bar_x0 + bar_w + 1 + i, ch, ncol, shake=False)
            if tall:
                for mark in (0, 25, 50, 75, 100):
                    mx = bar_x0 + int(round((mark / 100.0) * (bar_w - 1)))
                    ml = str(mark)
                    tx = min(bar_x0 + bar_w - len(ml), mx)
                    if abs(tx - split_c) >= 4:
                        for i, ch in enumerate(ml):
                            put(3, tx + i, ch, (72, 92, 130), shake=False)
                t_lbl = f"▲{int(round(self.dice_target))}"
                tx_t = max(bar_x0, min(bar_x0 + bar_w - len(t_lbl), split_c))
                for i, ch in enumerate(t_lbl):
                    put(3, tx_t + i, ch, (255, 235, 110), shake=False)
        else:
            l_col = (125, 255, 175) if self.last_win else (255, 80, 105)
            mid_x = w // 2
            add_glow(2, mid_x, l_col, 1, 12, 0.44)
            l_txt = f"<<<  LIMBO RESULT: {self.disp_limbo:6.2f}x  ({'HIT!' if self.last_win else 'MISS'})  >>>"
            lx0 = max(1, mid_x - len(l_txt) // 2)
            for i, ch in enumerate(l_txt):
                put(2, lx0 + i, ch, l_col)
            if tall:
                # Limbo log-scale progress meter on row 3
                bar_w = max(24, w - 6)
                ratio = min(1.0, math.log(max(1.0, self.disp_limbo)) / max(0.2, math.log(max(2.0, mult * 2.5))))
                tgt_x = 3 + int(round((math.log(max(1.0, mult)) / max(0.2, math.log(max(2.0, mult * 2.5)))) * (bar_w - 1)))
                fill_n = int(round(ratio * bar_w))
                for i in range(bar_w):
                    cx = 3 + i
                    if cx == tgt_x:
                        put(3, cx, "┃", (255, 235, 110), shake=False)
                    elif i < fill_n:
                        put(3, cx, "▓", l_col, shake=False)
                    else:
                        put(3, cx, "░", (42, 52, 78), shake=False)

        banner_r = 4 if tall else 3
        b_txt = self.last_banner[: w - 2]
        for i, ch in enumerate(b_txt):
            put(banner_r, 1 + i, ch, self.last_banner_rgb, shake=False)

        # Dynamic Tall Braille Martingale 10K Equity Curve!
        chart_top = (banner_r + 2) if h >= 13 else (banner_r + 1)
        if h >= 13:
            hdr_r = banner_r + 1
            hdr_s = f"─ MARTINGALE 10,000-ROUND BACKTESTER (BASE 15 · CAP 640 · RUN #{self.sim_runs}) ─"
            for i, ch in enumerate(hdr_s[: w - 2]):
                put(hdr_r, 1 + i, ch, (88, 122, 178), shake=False)

        panel_w = 24 if w >= 78 else 18
        y_axis_w = 6 if w >= 66 else 0
        chart_x0 = 2 + y_axis_w
        chart_w = max(20, w - chart_x0 - panel_w - 2)
        chart_h = max(2, h - chart_top)

        b_bits = [[0] * chart_w for _ in range(chart_h)]
        curve = self.sim_curve
        n_pts = len(curve)
        peak_v = max(1400.0, max(curve) if curve else 1400.0)

        # Y-axis scale ticks when wide enough
        if y_axis_w > 0:
            ticks = [(0, peak_v), (chart_h // 2, peak_v * 0.5), (chart_h - 1, 0.0)]
            for tr, tv in ticks:
                lbl = f"{int(round(tv)):4d}"
                for i, ch in enumerate(lbl):
                    put(chart_top + tr, 1 + i, ch, (72, 92, 132), shake=False)
                put(chart_top + tr, chart_x0 - 1, "┤", (45, 58, 92), shake=False)
            for rr in range(chart_h):
                if chars[chart_top + rr][chart_x0 - 1] == " ":
                    put(chart_top + rr, chart_x0 - 1, "│", (38, 48, 76), shake=False)

        # Plot Braille sub-pixel curve (2*chart_w x 4*chart_h dots!)
        if n_pts >= 2:
            total_px = max(2, int(round(chart_w * 2 * self.sim_reveal)))
            max_px = chart_w * 2
            prev_py = None
            for px in range(min(total_px, max_px)):
                idx_f = (px / float(max(1, max_px - 1))) * (n_pts - 1)
                i0 = int(idx_f)
                i1 = min(n_pts - 1, i0 + 1)
                val = curve[i0] + (curve[i1] - curve[i0]) * (idx_f - i0)
                ny = max(0.0, min(1.0, val / peak_v))
                py = int(round((1.0 - ny) * (chart_h * 4 - 1)))
                py = max(0, min(chart_h * 4 - 1, py))
                if prev_py is not None and abs(py - prev_py) > 1:
                    lo_y, hi_y = (py, prev_py) if py < prev_py else (prev_py, py)
                    for yy in range(lo_y, hi_y + 1):
                        b_bits[yy // 4][px // 2] |= _BRAILLE_BITS[yy % 4][px % 2]
                b_bits[py // 4][px // 2] |= _BRAILLE_BITS[py % 4][px % 2]
                prev_py = py

        # 1000 CR start reference line
        base_r = chart_top + max(0, min(chart_h - 1, int((1.0 - 1000.0 / peak_v) * chart_h)))
        for cc in range(chart_w):
            if b_bits[base_r - chart_top][cc] == 0 and cc % 2 == 0:
                put(base_r, chart_x0 + cc, "·", (42, 56, 86), shake=False)

        for rr in range(chart_h):
            for cc in range(chart_w):
                bits = b_bits[rr][cc]
                if bits:
                    idx_s = min(n_pts - 1, int((cc / float(max(1, chart_w - 1))) * n_pts))
                    v = curve[idx_s]
                    if v <= 20.0:
                        col = (255, 65, 90)
                    elif v < 900.0:
                        col = (255, 165, 75)
                    else:
                        col = _lerp_rgb((85, 240, 165), (255, 235, 95), min(1.0, (v - 900.0) / 800.0))
                    if self.sim_flash > 0.0:
                        col = _lerp_rgb(col, (255, 255, 255), min(0.65, self.sim_flash))
                    put(chart_top + rr, chart_x0 + cc, chr(0x2800 | bits), col, shake=False)

        # Right-hand 10K Martingale Telemetry & Outcome Histogram Panel
        sx0 = chart_x0 + chart_w + 2
        for r in range(chart_top, h):
            put(r, sx0 - 1, "│", (40, 52, 82), shake=False)
        ruin_c = (255, 75, 100) if self.sim_ruin_pct >= 40.0 else (255, 200, 80)
        sim_panel = [
            ("MARTINGALE 10K", (125, 215, 250)),
            (f"RUIN  {self.sim_ruin_pct:5.1f}%", ruin_c),
            (f"STREAK {self.sim_max_streak:2d}L [c]", (255, 185, 85)),
        ]
        if chart_h >= 7:
            if chart_h >= 11:
                sim_panel.extend([
                    (f"AVG   {self.sim_avg_end:4d} CR", (120, 245, 175) if self.sim_avg_end >= 1000 else (255, 120, 130)),
                    (f"PEAK  {self.sim_peak_bal:4d} CR", (255, 235, 105)),
                    ("─" * max(8, w - sx0 - 1), (40, 52, 82)),
                    ("20-RUN HISTOGRAM:", (135, 210, 245)),
                ])
            else:
                sim_panel.append((f"AVG {self.sim_avg_end:4d} · PK {self.sim_peak_bal:4d}", (160, 200, 235)))
            b_specs = (
                ("RUIN", self.sim_buckets[0], (255, 75, 100)),
                ("LOSS", self.sim_buckets[1], (255, 165, 75)),
                ("WIN ", self.sim_buckets[2], (115, 245, 165)),
                ("2x+ ", self.sim_buckets[3], (255, 235, 95)),
            )
            bar_max = max(5, w - sx0 - 10)
            for blbl, bcnt, bcol in b_specs:
                bfill = int(round((bcnt / 20.0) * bar_max))
                sim_panel.append((f"{blbl} {'█' * bfill}{'░' * (bar_max - bfill)} {bcnt:2d}", bcol))
        if chart_h >= 13:
            sim_panel.append(("─" * max(8, w - sx0 - 1), (40, 52, 82)))
            sim_panel.append(("MATH: EV = -1.0%", (165, 185, 220)))
            sim_panel.append(("CAP BREAKS DOUBLING", (255, 110, 125)))

        for si, (stxt, scol) in enumerate(sim_panel):
            if chart_top + si < h:
                for i, ch in enumerate(stxt):
                    if sx0 + i < w:
                        put(chart_top + si, sx0 + i, ch, scol, shake=False)

        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            put(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))

        # Top HUD
        left_h = f"{self.mode} PF#{self.commit_short} #{self.nonce}" if not self.auto_mode else f"AUTO DEMO · {self.mode} LAB"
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

        # Bottom recent-roll chips strip
        rail = [(" ", (45, 58, 92), (10, 12, 22)) for _ in range(w)]
        cx_h = 1
        for ch in "ROLLS: ":
            if cx_h < w:
                rail[cx_h] = (ch, (125, 145, 185), (10, 12, 22))
                cx_h += 1
        for val, won, rmode in self.history:
            tok = f"{val:05.2f}" if rmode == "DICE" else f"{val:.2f}x"
            if cx_h + len(tok) + 2 >= w:
                break
            hc = (110, 250, 165) if won else (255, 85, 105)
            hb = (14, 36, 26) if won else (38, 14, 22)
            for ch in tok:
                rail[cx_h] = (ch, hc, hb)
                cx_h += 1
            cx_h += 2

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
