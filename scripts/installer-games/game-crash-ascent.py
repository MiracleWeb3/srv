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
        _clamp(c1[0] + (c2[0] - c1[0]) * t),
        _clamp(c1[1] + (c2[1] - c1[1]) * t),
        _clamp(c1[2] + (c2[2] - c1[2]) * t),
    )


# Braille dot bit-map for 2x4 sub-pixel canvas (U+2800..U+28FF)
_BRAILLE_BITS = (
    (0x01, 0x08),
    (0x02, 0x10),
    (0x04, 0x20),
    (0x40, 0x80),
)

# 5-row giant block digits for tall viewports (h >= 15)
_FONT_BIG = {
    "0": ("████", "█  █", "█  █", "█  █", "████"),
    "1": (" ▄█ ", "  █ ", "  █ ", "  █ ", " ███"),
    "2": ("████", "   █", "████", "█   ", "████"),
    "3": ("████", "   █", " ▀██", "   █", "████"),
    "4": ("█  █", "█  █", "████", "   █", "   █"),
    "5": ("████", "█   ", "████", "   █", "████"),
    "6": ("████", "█   ", "████", "█  █", "████"),
    "7": ("████", "   █", "  █ ", " █  ", " █  "),
    "8": ("████", "█  █", "████", "█  █", "████"),
    "9": ("████", "█  █", "████", "   █", "████"),
    ".": ("  ", "  ", "  ", "  ", "██"),
    "x": ("    ", "▀▄▄▀", " ██ ", "▄▀▀▄", "    "),
}

# 3-row crisp block digits for medium viewports (11 <= h < 15)
_FONT_MED = {
    "0": ("█▀█", "█ █", "█▄█"),
    "1": ("▄█ ", " █ ", "▄█▄"),
    "2": ("▀▀█", "▄▀ ", "█▄▄"),
    "3": ("▀▀█", " ▀█", "▄▄█"),
    "4": ("█ █", "▀▀█", "  █"),
    "5": ("█▀▀", "▀▀█", "▄▄█"),
    "6": ("█▀▀", "█▀█", "█▄█"),
    "7": ("▀▀█", "  █", "  █"),
    "8": ("█▀█", "█▄█", "█▄█"),
    "9": ("█▀█", "▀▀█", "▄▄█"),
    ".": (" ", " ", "▄"),
    "x": ("   ", "▀▄▀", "▄▀▄"),
}


class Game:
    TITLE = "CRASH // ASCENT"
    CONTROLS = "[Space] Cash Out · [↑/↓] Ставка · [←/→] Auto-Out · [c] Dual Bet"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # 7..20 rows (0=HUD, 1..h-1=Braille chart + PF/Odds panel)
        self.sfx = sfx
        self.server_seed = secrets.token_hex(16)
        self.client_seed = "srv-arcade"
        self.nonce = 0
        self.server_seed_hash = hashlib.sha256(self.server_seed.encode()).hexdigest()
        self.commit_short = self.server_seed_hash[:8]
        self.last_proof_digest = ""

        self.bankroll = 1000
        self.bet_tiers = [50, 100, 250, 500, 1000]
        self.bet_idx = 1
        self.auto_targets = [None, 1.5, 2.0, 3.0, 5.0, 10.0]
        self.auto_idx = 2  # Default 2.0x golden target line!
        self.dual_enabled = False

        # Dual bet slots: Bet A (main / auto-safe) & Bet B (manual moonbag when dual_enabled)
        self.bet_a = 0
        self.bet_b = 0
        self.cashed_a = False
        self.cashed_b = False
        self.cashout_mult_a = 0.0
        self.cashout_mult_b = 0.0
        self.round_profit = 0

        # Hot-streak multiplier bonus on consecutive winning rounds
        self.streak = 0
        self.best_streak = 0
        self.best = 1000
        self.score = 1000.0

        self.state = "FLYING"  # FLYING | CRASHED
        self.state_t = 0.0
        self.flight_t = 0.0
        self.mult = 1.00
        self.crash_point = 2.40
        self.curve_pts = []
        self.history = [1.42, 3.18, 1.09, 6.40, 2.15, 1.88, 11.20, 1.31]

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
        self.popups = []
        self._start_round(place_bet=True)

    @property
    def active_bet(self):
        return self.bet_a + self.bet_b

    @property
    def cashed_out(self):
        if self.bet_b > 0:
            return self.cashed_a and self.cashed_b
        return self.cashed_a

    def _streak_bonus_pct(self):
        if self.streak >= 5:
            return 20
        if self.streak >= 3:
            return 10
        if self.streak >= 2:
            return 5
        return 0

    def _provably_fair_crash(self):
        self.nonce += 1
        msg = f"{self.client_seed}:{self.nonce}".encode()
        digest = hmac.new(self.server_seed.encode(), msg, hashlib.sha256).digest()
        self.last_proof_digest = digest.hex()[:10]
        bits52 = int.from_bytes(digest[:7], "big") >> 4
        u = bits52 / float(1 << 52)
        if u >= 0.9999:
            u = 0.9999
        raw = 0.99 / (1.0 - u)
        cp = max(1.00, math.floor(raw * 100.0) / 100.0)
        return min(50.0, cp)

    def _place_bets(self):
        unit = self.bet_tiers[self.bet_idx]
        need = unit * 2 if self.dual_enabled else unit
        if self.bankroll < 50:
            self.bankroll = 1000
        if self.dual_enabled and self.bankroll >= 100:
            half = min(unit, self.bankroll // 2)
            self.bankroll -= half * 2
            self.bet_a = half
            self.bet_b = half
        else:
            bet = min(self.bankroll, need)
            self.bankroll -= bet
            self.bet_a = bet
            self.bet_b = 0

    def _start_round(self, place_bet=False):
        self.state = "FLYING"
        self.state_t = 0.0
        self.flight_t = 0.0
        self.mult = 1.00
        self.crash_point = self._provably_fair_crash()
        self.curve_pts = [(0.0, 1.00)]
        self.bet_a = 0
        self.bet_b = 0
        self.cashed_a = False
        self.cashed_b = False
        self.cashout_mult_a = 0.0
        self.cashout_mult_b = 0.0
        self.round_profit = 0
        if place_bet:
            self._place_bets()

    def _sparks(self, x, y, count, rgb0, rgb1=(145, 25, 45)):
        for _ in range(count):
            ttl = random.uniform(0.22, 0.58)
            self.particles.append([
                x + random.uniform(-1.0, 1.0),
                y + random.uniform(-0.5, 0.5),
                random.uniform(-16.0, 16.0),
                random.uniform(-6.5, 6.5),
                random.choice(["✦", "✧", "*", "·", "°"]),
                ttl,
                ttl,
                rgb0,
                rgb1,
            ])

    def _popup(self, x, row, txt, rgb):
        self.popups.append([float(x), float(row), txt, 1.25, rgb])

    def _shake(self, dur, mag=1.0):
        self.shake_t = max(self.shake_t, dur)
        self.shake_mag = max(self.shake_mag, mag)

    def _take_control(self):
        self.last_input_t = time.monotonic()
        if self.auto_mode:
            self.auto_mode = False
            self.ever_played = True
            self.bankroll = 1000
            self.best = 1000
            self.streak = 0
            self.best_streak = 0
            self._start_round(place_bet=True)

    def on_key(self, action):
        self._take_control()
        if action == "jump":
            self.bet_idx = min(len(self.bet_tiers) - 1, self.bet_idx + 1)
            self.sfx.play("select")
        elif action == "down":
            self.bet_idx = max(0, self.bet_idx - 1)
            self.sfx.play("select")
        elif action == "left":
            self.auto_idx = (self.auto_idx - 1) % len(self.auto_targets)
            tgt = self.auto_targets[self.auto_idx]
            self.sfx.play("select")
            self._popup(self.w * 0.42, max(2.0, self.h * 0.3), f"AUTO-OUT: {tgt:.1f}x" if tgt else "AUTO-OUT: OFF", (255, 225, 95))
        elif action == "right":
            self.auto_idx = (self.auto_idx + 1) % len(self.auto_targets)
            tgt = self.auto_targets[self.auto_idx]
            self.sfx.play("select")
            self._popup(self.w * 0.42, max(2.0, self.h * 0.3), f"AUTO-OUT: {tgt:.1f}x" if tgt else "AUTO-OUT: OFF", (255, 225, 95))
        elif action == "slow":
            # Toggle Dual Bet mode (or cash out Bet A half-lock mid-flight!)
            if self.state == "FLYING" and self.bet_a > 0 and self.bet_b > 0 and not self.cashed_a:
                self._cash_out(slot="A", from_user=True)
            else:
                self.dual_enabled = not self.dual_enabled
                self.sfx.play("boost" if self.dual_enabled else "select")
                self._popup(
                    self.w * 0.42,
                    max(2.0, self.h * 0.35),
                    "DUAL BET: ON (A+B)" if self.dual_enabled else "DUAL BET: OFF",
                    (115, 235, 255) if self.dual_enabled else (160, 175, 205),
                )
        elif action == "action":
            if self.state == "FLYING":
                if self.bet_a > 0 and not self.cashed_a:
                    if self.bet_b > 0 and not self.cashed_b:
                        self._cash_out(slot="A", from_user=True)
                    else:
                        self._cash_out(slot="ALL", from_user=True)
                elif self.bet_b > 0 and not self.cashed_b:
                    self._cash_out(slot="B", from_user=True)
                elif self.active_bet == 0 and self.flight_t < 0.45:
                    self._place_bets()
                    self.sfx.play("select")
            else:
                self._start_round(place_bet=True)
                self.sfx.play("jump")

    def _cash_out(self, slot="ALL", from_user=False, is_auto=False):
        if self.state != "FLYING":
            return
        bonus_pct = self._streak_bonus_pct()
        paid_any = False
        total_profit = 0
        mult_used = self.mult

        if slot in ("A", "ALL") and self.bet_a > 0 and not self.cashed_a:
            self.cashed_a = True
            self.cashout_mult_a = mult_used
            base_pay = int(round(self.bet_a * mult_used))
            profit = max(0, base_pay - self.bet_a)
            bonus = int(round(profit * (bonus_pct / 100.0)))
            self.bankroll += base_pay + bonus
            total_profit += profit + bonus
            self.round_profit += profit + bonus
            paid_any = True

        if slot in ("B", "ALL") and self.bet_b > 0 and not self.cashed_b:
            self.cashed_b = True
            self.cashout_mult_b = mult_used
            base_pay = int(round(self.bet_b * mult_used))
            profit = max(0, base_pay - self.bet_b)
            bonus = int(round(profit * (bonus_pct / 100.0)))
            self.bankroll += base_pay + bonus
            total_profit += profit + bonus
            self.round_profit += profit + bonus
            paid_any = True

        if not paid_any:
            return

        self.score = float(self.bankroll)
        # Increment streak when all bets are safely locked (or first win >= 1.25x)
        if self.cashed_out and mult_used >= 1.25:
            self.streak += 1
            self.best_streak = max(self.best_streak, self.streak)

        if not self.auto_mode:
            self.best = max(self.best, self.bankroll)
            self.border_flash = 0.28
            self.border_flash_col = 226 if is_auto else 82
            if from_user or is_auto:
                self.sfx.play("win" if mult_used >= 2.0 else "coin")
            tag = "AUTO OUT" if is_auto else ("LOCK A" if slot == "A" and self.bet_b > 0 and not self.cashed_b else "CASHED")
            b_str = f" +{bonus_pct}%STR" if bonus_pct > 0 else ""
            self._popup(
                self.w * 0.42,
                max(2.0, self.h * 0.35),
                f"{tag} {mult_used:.2f}x (+{total_profit} CR{b_str})!",
                (255, 235, 105) if is_auto else (125, 255, 165),
            )
        self._sparks(self.w * 0.48, max(2.0, self.h * 0.45), 16, (255, 245, 140), (75, 245, 145))

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0:
            self.shake_mag = 0.0

        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] < self.w and 1 <= p[1] < self.h
        ]
        self.popups = [
            [p[0], p[1] - dt * 0.85, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]

        self.state_t += dt
        if self.state == "FLYING":
            self.flight_t += dt
            self.mult = round(math.exp(0.19 * self.flight_t), 2)
            if not self.curve_pts or (self.flight_t - self.curve_pts[-1][0]) >= 0.04:
                self.curve_pts.append((self.flight_t, self.mult))

            # Auto-Cashout Target Line check (cashes Bet A if Dual enabled, else full bet!)
            tgt = self.auto_targets[self.auto_idx]
            if tgt is not None and self.mult >= tgt and self.mult < self.crash_point:
                if self.bet_a > 0 and not self.cashed_a:
                    self._cash_out(slot="A" if self.bet_b > 0 else "ALL", from_user=not self.auto_mode, is_auto=True)

            # Demo AI cashout for Bet B or when auto_target is OFF
            if self.auto_mode and self.active_bet > 0 and not self.cashed_out:
                demo_tgt = tgt if tgt is not None else 1.85
                if self.mult >= demo_tgt and self.mult < self.crash_point:
                    self._cash_out(slot="ALL", from_user=False, is_auto=True)

            if self.mult >= self.crash_point:
                self.mult = self.crash_point
                self.state = "CRASHED"
                self.state_t = 0.0
                self.history.insert(0, self.crash_point)
                self.history = self.history[:14]
                self._shake(0.32, 1.5)
                self._sparks(self.w * 0.48, max(2.0, self.h * 0.4), 22, (255, 235, 160), (245, 35, 70))
                lost_any = (self.bet_a > 0 and not self.cashed_a) or (self.bet_b > 0 and not self.cashed_b)
                if lost_any:
                    if not (self.cashed_a or self.cashed_b):
                        self.streak = 0
                    self.border_flash = 0.30
                    self.border_flash_col = 196
                    if not self.auto_mode:
                        self.sfx.play("crash")
                        self.crash_timer = 0.35
                        if download_done and self.bankroll < 50:
                            self.crashed_after_done = True
        elif self.state == "CRASHED":
            if self.state_t >= 1.65:
                self._start_round(place_bet=True)

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [[[9, 10, 20] if r == 0 else [6, 8, 15 + min(14, r)] for _ in range(w)] for r in range(h)]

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

        def put(r, c, ch, fg, shake=True, bg_override=None):
            if shake:
                r += sh_y
                c += sh_x
            if 0 <= r < h and 0 <= c < w:
                chars[r][c] = ch
                fgs[r][c] = fg
                if bg_override is not None:
                    bgs[r][c] = [_clamp(bg_override[0]), _clamp(bg_override[1]), _clamp(bg_override[2])]

        def put_str(r, c, txt, fg, shake=False, bg_override=None, max_x=None):
            lim = w if max_x is None else min(w, max_x)
            for i, ch in enumerate(txt):
                if c + i >= lim:
                    break
                put(r, c + i, ch, fg, shake=shake, bg_override=bg_override)

        # Layout geometry scaled cleanly for w=56..112, h=7..20
        panel_w = 24 if w >= 86 else (20 if w >= 72 else 15)
        x_left = 6
        x_right = max(x_left + 18, w - panel_w - 2)
        chart_w = x_right - x_left
        chart_h = h - 1  # rows 1..h-1 -> up to 76 vertical Braille sub-pixels!

        auto_tgt = self.auto_targets[self.auto_idx]
        max_t = max(4.5, self.flight_t * 1.16)
        base_max_m = max(2.2, self.mult * 1.28)
        if auto_tgt is not None and auto_tgt <= base_max_m * 1.45:
            max_m = max(base_max_m, auto_tgt * 1.18)
        else:
            max_m = base_max_m

        # Dynamic Y-axis ticks & faint horizontal gridlines across full chart height
        n_ticks = 6 if chart_h >= 16 else (5 if chart_h >= 11 else 3)
        tick_rows = sorted(set(1 + int(round(i * (chart_h - 1) / max(1, n_ticks - 1))) for i in range(n_ticks)))
        for row_i in tick_rows:
            frac = 1.0 - (row_i - 1) / max(1.0, float(chart_h - 1))
            val = 1.0 + (max_m - 1.0) * frac
            lbl = f"{val:4.1f}x" if val < 10.0 else f"{val:4.0f}x"
            put_str(row_i, 0, lbl, (76, 98, 140), max_x=x_left - 1)
            put(row_i, x_left - 1, "┤", (52, 68, 108), shake=False)
            if chart_h >= 10 and row_i != h - 1:
                for cc in range(x_left, x_right, 4):
                    put(row_i, cc, "·", (24, 32, 54), shake=False)
        for r in range(1, h):
            if chars[r][x_left - 1] == " ":
                put(r, x_left - 1, "│", (40, 52, 82), shake=False)
            put(r, x_right, "│", (32, 42, 68), shake=False)

        # Plot exponential rocket curve on 2W x 4H Braille sub-pixel grid + under-curve gradient glow
        b_bits = [[0] * chart_w for _ in range(chart_h)]
        col_top_row = [chart_h] * chart_w
        tip_rc = (h - 1, x_left)
        samples = max(48, chart_w * 3)
        for s_i in range(samples + 1):
            ft = (self.flight_t * s_i) / samples
            mv = min(self.mult, math.exp(0.19 * ft))
            nx = ft / max_t
            ny = (mv - 1.0) / max(0.01, max_m - 1.0)
            px = int(round(nx * (chart_w * 2 - 1)))
            py = int(round((1.0 - ny) * (chart_h * 4 - 1)))
            px = max(0, min(chart_w * 2 - 1, px))
            py = max(0, min(chart_h * 4 - 1, py))
            cc, rr = px // 2, py // 4
            b_bits[rr][cc] |= _BRAILLE_BITS[py % 4][px % 2]
            if rr < col_top_row[cc]:
                col_top_row[cc] = rr
            if s_i == samples:
                tip_rc = (1 + rr, x_left + cc)

        curve_col = (
            (255, 65, 92)
            if self.state == "CRASHED"
            else _lerp_rgb((75, 245, 165), (255, 225, 78), min(1.0, (self.mult - 1.0) / 4.2))
        )
        # Soft translucent TrueColor under-curve gradient fill
        if use_color:
            fill_rgb = (180, 32, 54) if self.state == "CRASHED" else curve_col
            for cc in range(chart_w):
                top_r = col_top_row[cc]
                if top_r < chart_h:
                    span_r = max(1, chart_h - top_r)
                    for rr in range(top_r, chart_h):
                        depth = 1.0 - (rr - top_r) / float(span_r)
                        a = 0.05 + 0.12 * depth
                        bg = bgs[1 + rr][x_left + cc]
                        bg[0] = _clamp(bg[0] + fill_rgb[0] * a)
                        bg[1] = _clamp(bg[1] + fill_rgb[1] * a)
                        bg[2] = _clamp(bg[2] + fill_rgb[2] * a)

        # Auto-Cashout Target Line (dashed golden horizontal line across the chart!)
        if auto_tgt is not None:
            ny_t = (auto_tgt - 1.0) / max(0.01, max_m - 1.0)
            if 0.0 <= ny_t <= 1.0:
                tr_auto = 1 + max(0, min(chart_h - 1, int(round((1.0 - ny_t) * (chart_h - 1)))))
                pulse = 0.5 + 0.5 * math.sin(self.t * 8.0)
                near = self.state == "FLYING" and self.mult >= auto_tgt * 0.82
                reached = self.mult >= auto_tgt
                line_col = (
                    (115, 255, 165)
                    if reached
                    else _lerp_rgb((175, 145, 58), (255, 238, 115), 0.35 + (0.65 * pulse if near else 0.25))
                )
                for cc in range(x_left, x_right):
                    if (cc - x_left) % 2 == 0:
                        put(tr_auto, cc, "╌", line_col, shake=False)
                badge = f"AUTO {auto_tgt:.1f}x"
                bx_a = max(x_left + 1, x_right - len(badge) - 1)
                if chart_h >= 10 or tr_auto != 2:
                    put_str(tr_auto, bx_a, badge, (255, 240, 125) if not reached else (130, 255, 175), bg_override=(28, 24, 12), max_x=x_right)
            elif ny_t > 1.0:
                badge = f"▲ AUTO {auto_tgt:.1f}x"
                put_str(1, max(x_left + 1, x_right - len(badge) - 1), badge, (235, 195, 85), bg_override=(26, 22, 12), max_x=x_right)

        # Draw Braille curve characters over the fill & guide lines
        for rr in range(chart_h):
            for cc in range(chart_w):
                bits = b_bits[rr][cc]
                if bits:
                    put(1 + rr, x_left + cc, chr(0x2800 | bits), curve_col)

        # Glowing rocket tip / crash burst
        tr, tc = tip_rc
        if self.state == "CRASHED":
            add_glow(tr, tc, (255, 45, 75), 3 if chart_h >= 12 else 2, 8 if chart_w >= 40 else 6, 0.58)
            put(tr, tc, "✕", (255, 245, 185))
        else:
            add_glow(tr, tc, curve_col, 2, 6, 0.44)
            put(tr, tc, "▲" if self.mult >= 4.0 else "▶", (255, 255, 255))

        # Giant ASCII-Art Multiplier Banner centered in the chart!
        mid_c = x_left + chart_w // 2
        if self.state == "CRASHED":
            mcol = (255, 80, 108)
            sub_txt = f"CRASHED @ {self.mult:.2f}x"
            sub_col = (255, 120, 140)
        elif self.cashed_out:
            mcol = (120, 255, 168)
            sub_txt = f"SAFE +{self.round_profit} CR @ {self.cashout_mult_a:.2f}x"
            sub_col = (135, 255, 185)
        elif self.bet_b > 0 and self.cashed_a and not self.cashed_b:
            mcol = (255, 232, 95)
            sub_txt = f"A LOCKED {self.cashout_mult_a:.2f}x · B RIDING!"
            sub_col = (115, 240, 255)
        else:
            mcol = _lerp_rgb((125, 255, 185), (255, 235, 95), min(1.0, (self.mult - 1.0) / 3.5))
            sub_txt = "DUAL BET A+B ACTIVE" if self.bet_b > 0 else (f"STREAK x{self.streak} (+{self._streak_bonus_pct()}%)" if self.streak >= 2 else "PRESS [Space] TO CASH OUT")
            sub_col = (120, 225, 250) if self.bet_b > 0 else (185, 205, 235)

        m_digits = f"{self.mult:.2f}x"
        if chart_h >= 14 and chart_w >= 34:
            font = _FONT_BIG
            f_h = 5
        elif chart_h >= 10 and chart_w >= 26:
            font = _FONT_MED
            f_h = 3
        else:
            font = None
            f_h = 1

        if font is not None:
            art_lines = [""] * f_h
            for gi, ch in enumerate(m_digits):
                glyph = font.get(ch, font["0"])
                sep = " " if gi > 0 else ""
                for lr in range(f_h):
                    art_lines[lr] += sep + glyph[lr]
            aw = len(art_lines[0])
            top_b = max(2, 1 + (chart_h - f_h - 2) // 2)
            left_b = max(x_left + 1, mid_c - aw // 2)
            # Soft dark backdrop pill so giant digits pop cleanly over Braille & grid
            pad_top, pad_bot = max(1, top_b - 1), min(h - 1, top_b + f_h + 1)
            pad_l, pad_r = max(x_left, left_b - 2), min(x_right - 1, left_b + aw + 1)
            for rr in range(pad_top, pad_bot + 1):
                for cc in range(pad_l, pad_r + 1):
                    if chars[rr][cc] in ("·", "╌"):
                        chars[rr][cc] = " "
                    if use_color:
                        bg = bgs[rr][cc]
                        bg[0] = _clamp(bg[0] * 0.42 + 6)
                        bg[1] = _clamp(bg[1] * 0.42 + 7)
                        bg[2] = _clamp(bg[2] * 0.42 + 14)
            for lr, line in enumerate(art_lines):
                row_col = _lerp_rgb(mcol, (255, 255, 255), 0.18 if lr == 0 else 0.0)
                for ci, ch in enumerate(line):
                    if ch != " " and left_b + ci < x_right:
                        put(top_b + lr, left_b + ci, ch, row_col, shake=False)
            if top_b + f_h < h:
                sx = max(x_left + 1, mid_c - len(sub_txt) // 2)
                put_str(top_b + f_h, sx, sub_txt, sub_col, max_x=x_right)
        else:
            mtxt = f" CRASHED @ {self.mult:.2f}x " if self.state == "CRASHED" else (f" {self.mult:.2f}x [SAFE] " if self.cashed_out else f" {self.mult:.2f}x ")
            mx = max(x_left + 1, mid_c - len(mtxt) // 2)
            put_str(2, mx, mtxt, mcol, bg_override=(12, 14, 26), max_x=x_right)
            if chart_h >= 6:
                compact_sub = "[Space] NEXT ROUND" if self.state == "CRASHED" else sub_txt
                sx = max(x_left + 1, mid_c - len(compact_sub) // 2)
                put_str(3, sx, compact_sub, sub_col, max_x=x_right)

        # Right Telemetry, Live EV/Crash Prob & Provably Fair Panel
        rx0 = x_right + 2
        if rx0 + 12 < w:
            unit = self.bet_tiers[self.bet_idx]
            cur_bet = self.active_bet if self.active_bet > 0 else (unit * 2 if self.dual_enabled else unit)
            live_a = int(round(self.bet_a * self.mult)) if (self.bet_a > 0 and not self.cashed_a and self.state == "FLYING") else 0
            live_b = int(round(self.bet_b * self.mult)) if (self.bet_b > 0 and not self.cashed_b and self.state == "FLYING") else 0
            live_profit = max(0, (live_a - (self.bet_a if live_a else 0)) + (live_b - (self.bet_b if live_b else 0)))
            auto_lbl = f"{auto_tgt:.1f}x" if auto_tgt is not None else "OFF"

            # Exact conditional crash probability math: P(crash >= T | alive @ M) = M / T
            surv_next = min(99.9, (self.mult / (self.mult + 0.5)) * 100.0)
            crash_next = max(0.1, 100.0 - surv_next)
            tgt_for_p = auto_tgt if (auto_tgt is not None and auto_tgt > self.mult) else max(2.0, math.ceil(self.mult) + 1.0)
            p_hit_tgt = min(99.0, (self.mult / max(self.mult + 0.01, tgt_for_p)) * 100.0)

            action_lbl = (
                "[Space] OUT!"
                if (self.state == "FLYING" and self.active_bet > 0 and not self.cashed_out)
                else ("[Space] NEW BET" if panel_w >= 18 else "[Space] BET")
            )
            panel = [
                (f"CR   {self.bankroll:6d}", (255, 235, 110)),
                (f"BET  {cur_bet:6d}" + (" 2x" if self.dual_enabled and panel_w >= 18 else ""), (115, 225, 255)),
                (f"AUTO {auto_lbl:>6s}", (255, 220, 95) if auto_tgt else (115, 130, 165)),
                (
                    f"LIVE +{live_profit:5d}" if live_profit > 0 else (f"SAFE +{self.round_profit:5d}" if self.round_profit > 0 else f"STRK x{self.streak:<2d} (+{self._streak_bonus_pct()}%)"),
                    (120, 255, 165) if (live_profit > 0 or self.round_profit > 0) else (255, 195, 85),
                ),
                (action_lbl, (255, 225, 90) if self.state == "FLYING" else (145, 180, 225)),
            ]

            if h >= 10:
                div = "─" * min(panel_w - 1, 20)
                panel.extend([
                    (div, (45, 58, 92)),
                    (f"DUAL [c]: {'ON A+B' if self.dual_enabled else 'OFF'}", (115, 240, 255) if self.dual_enabled else (110, 125, 160)),
                    (f"EV 99% · +0.5 {crash_next:4.1f}%", (255, 145, 110) if crash_next > 25 else (130, 220, 195)),
                    (f"HIT {tgt_for_p:.1f}x: {p_hit_tgt:4.1f}%", (135, 240, 175) if p_hit_tgt >= 50 else (255, 185, 95)),
                ])
            if h >= 13:
                div = "─" * min(panel_w - 1, 20)
                panel.extend([
                    (div, (45, 58, 92)),
                    ("PROVABLY FAIR HMAC", (130, 205, 245)),
                    (f"HASH {self.server_seed_hash[:min(12, panel_w - 6)]}", (145, 165, 205)),
                    (f"HMAC {self.last_proof_digest[:min(10, panel_w - 6)]}", (115, 225, 185)),
                    (f"NONCE #{self.nonce:<5d}", (165, 185, 220)),
                ])
            if h >= 17:
                a_st = f"A:{self.cashout_mult_a:.2f}x" if self.cashed_a else (f"A:{self.bet_a}" if self.bet_a else "A:--")
                b_st = f"B:{self.cashout_mult_b:.2f}x" if self.cashed_b else (f"B:{self.bet_b}" if self.bet_b else "B:--")
                panel.extend([
                    (f"{a_st}  {b_st}", (205, 220, 245)),
                    (f"BEST STRK: x{self.best_streak}", (255, 215, 95)),
                ])

            for pi, (ptxt, pcol) in enumerate(panel):
                if 1 + pi < h:
                    put_str(1 + pi, rx0, ptxt, pcol, max_x=w - 1)

        # Sparks (clamped to chart area) & Popups
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            cx_p = int(round(px))
            if x_left <= cx_p < x_right:
                put(int(round(py)), cx_p, ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))
        for px, py, txt, ttl, rgb in self.popups:
            ri = max(1, min(h - 1, int(round(py))))
            ci = max(1, min(w - len(txt) - 1, int(round(px)) - len(txt) // 2))
            col = _lerp_rgb((35, 42, 68), rgb, min(1.0, ttl * 2.0))
            put_str(ri, ci, txt, col, max_x=w - 1)

        # Top HUD
        strk_tag = f" · STRK x{self.streak}" if self.streak >= 2 else ""
        left_h = f"PF #{self.nonce}{strk_tag}" if not self.auto_mode else f"AUTO DEMO · PF #{self.nonce}"
        right_h = f"BANK {self.bankroll} CR · PEAK {self.best}"
        rhx = max(1, w - len(right_h) - 1)
        put_str(0, 1, left_h, (115, 220, 250), max_x=max(2, rhx - 1))
        put_str(0, rhx, right_h, (255, 232, 108), max_x=w)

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
                        codes.append(f"48;2;{_clamp(bg[0])};{_clamp(bg[1])};{_clamp(bg[2])}")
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

        # Bottom recent-crash history strip
        hist_cells = [(" ", (45, 58, 92), (10, 12, 22)) for _ in range(w)]
        cx_h = 1
        lbl_h = "LAST: "
        for ch in lbl_h:
            if cx_h < w:
                hist_cells[cx_h] = (ch, (130, 150, 195), (10, 12, 22))
                cx_h += 1
        for hv in self.history:
            tok = f" {hv:.2f}x "
            if cx_h + len(tok) + 1 >= w:
                break
            if hv >= 5.0:
                hc, hb = (255, 230, 90), (42, 34, 12)
            elif hv >= 2.0:
                hc, hb = (110, 248, 168), (14, 38, 26)
            elif hv >= 1.5:
                hc, hb = (105, 225, 250), (14, 30, 44)
            else:
                hc, hb = (255, 88, 108), (40, 14, 22)
            for ch in tok:
                hist_cells[cx_h] = (ch, hc, hb)
                cx_h += 1
            cx_h += 1

        if not use_color:
            rows.append("".join(ch for ch, _, _ in hist_cells))
            return rows
        out, cur_fg, cur_bg = [], None, None
        for ch, fg, bg in hist_cells:
            if fg != cur_fg or bg != cur_bg:
                out.append(
                    f"\x1b[38;2;{_clamp(fg[0])};{_clamp(fg[1])};{_clamp(fg[2])};"
                    f"48;2;{_clamp(bg[0])};{_clamp(bg[1])};{_clamp(bg[2])}m"
                )
                cur_fg, cur_bg = fg, bg
            out.append(ch)
        out.append("\x1b[0m")
        rows.append("".join(out))
        return rows
