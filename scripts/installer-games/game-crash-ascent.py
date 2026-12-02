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


# Braille dot bit-map for 2x4 sub-pixel canvas (U+2800..U+28FF)
_BRAILLE_BITS = (
    (0x01, 0x08),
    (0x02, 0x10),
    (0x04, 0x20),
    (0x40, 0x80),
)


class Game:
    TITLE = "CRASH // ASCENT"
    CONTROLS = "[Space] Ставка/Cash Out · [↑/↓] Ставка · [m] Звук"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # 7 rows (0=HUD, 1..6=Braille curve)
        self.sfx = sfx
        self.server_seed = secrets.token_hex(16)
        self.client_seed = "srv-arcade"
        self.nonce = 0
        self.commit_short = hashlib.sha256(self.server_seed.encode()).hexdigest()[:6]

        self.bankroll = 1000
        self.bet_tiers = [50, 100, 250, 500]
        self.bet_idx = 1
        self.active_bet = 0
        self.cashed_out = False
        self.cashout_mult = 0.0
        self.best = 1000
        self.score = 1000.0

        self.state = "FLYING"  # WAITING | FLYING | CRASHED
        self.state_t = 0.0
        self.flight_t = 0.0
        self.mult = 1.00
        self.crash_point = 2.40
        self.curve_pts = []  # [(flight_t, mult)]
        self.history = [1.42, 3.18, 1.09, 6.40, 2.15]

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

    def _provably_fair_crash(self):
        self.nonce += 1
        msg = f"{self.client_seed}:{self.nonce}".encode()
        digest = hmac.new(self.server_seed.encode(), msg, hashlib.sha256).digest()
        bits52 = int.from_bytes(digest[:7], "big") >> 4
        u = bits52 / float(1 << 52)
        if u >= 0.9999:
            u = 0.9999
        raw = 0.99 / (1.0 - u)
        cp = max(1.00, math.floor(raw * 100.0) / 100.0)
        return min(50.0, cp)

    def _start_round(self, place_bet=False):
        self.state = "FLYING"
        self.state_t = 0.0
        self.flight_t = 0.0
        self.mult = 1.00
        self.crash_point = self._provably_fair_crash()
        self.curve_pts = [(0.0, 1.00)]
        self.cashed_out = False
        self.cashout_mult = 0.0
        self.active_bet = 0
        if place_bet:
            if self.bankroll < 50:
                self.bankroll = 1000  # Instant reload for installer fun
            bet = min(self.bankroll, self.bet_tiers[self.bet_idx])
            self.bankroll -= bet
            self.active_bet = bet

    def _sparks(self, x, y, count, rgb0, rgb1=(145, 25, 45)):
        for _ in range(count):
            ttl = random.uniform(0.22, 0.55)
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

    def _popup(self, x, row, txt, rgb):
        self.popups.append([float(x), float(row), txt, 1.15, rgb])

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
            self.active_bet = min(self.bankroll, self.bet_tiers[self.bet_idx])
            self.bankroll -= self.active_bet

    def on_key(self, action):
        self._take_control()
        if action == "jump":
            self.bet_idx = min(len(self.bet_tiers) - 1, self.bet_idx + 1)
            self.sfx.play("select")
        elif action == "down":
            self.bet_idx = max(0, self.bet_idx - 1)
            self.sfx.play("select")
        elif action in ("action", "slow"):
            if self.state == "FLYING":
                if self.active_bet > 0 and not self.cashed_out:
                    self._cash_out(from_user=True)
                elif self.active_bet == 0 and self.flight_t < 0.4:
                    bet = min(self.bankroll, self.bet_tiers[self.bet_idx])
                    if bet > 0:
                        self.bankroll -= bet
                        self.active_bet = bet
                        self.sfx.play("select")
            else:
                self._start_round(place_bet=True)
                self.sfx.play("jump")

    def _cash_out(self, from_user=False):
        if self.active_bet <= 0 or self.cashed_out or self.state != "FLYING":
            return
        self.cashed_out = True
        self.cashout_mult = self.mult
        payout = int(round(self.active_bet * self.mult))
        profit = payout - self.active_bet
        self.bankroll += payout
        self.score = float(self.bankroll)
        if not self.auto_mode:
            self.best = max(self.best, self.bankroll)
            self.border_flash = 0.28
            self.border_flash_col = 82
            self.sfx.play("win" if self.mult >= 2.0 else "coin")
            self._popup(self.w * 0.46, 2.5, f"CASHED {self.mult:.2f}x (+{profit} CR)!", (125, 255, 165))
        self._sparks(self.w * 0.55, 3.0, 14, (255, 245, 140), (75, 245, 145))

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
            [p[0], p[1] - dt * 0.8, p[2], p[3] - dt, p[4]]
            for p in self.popups if p[3] - dt > 0
        ]

        self.state_t += dt
        if self.state == "FLYING":
            self.flight_t += dt
            self.mult = round(math.exp(0.19 * self.flight_t), 2)
            if not self.curve_pts or (self.flight_t - self.curve_pts[-1][0]) >= 0.05:
                self.curve_pts.append((self.flight_t, self.mult))
            if self.auto_mode and self.active_bet > 0 and not self.cashed_out and self.mult >= 1.85:
                self._cash_out(False)
            if self.mult >= self.crash_point:
                self.mult = self.crash_point
                self.state = "CRASHED"
                self.state_t = 0.0
                self.history.insert(0, self.crash_point)
                self.history = self.history[:8]
                self._shake(0.28, 1.4)
                self._sparks(self.w * 0.58, 2.6, 18, (255, 235, 160), (245, 35, 70))
                if not self.cashed_out and self.active_bet > 0:
                    self.border_flash = 0.30
                    self.border_flash_col = 196
                    if not self.auto_mode:
                        self.sfx.play("crash")
                        self.crash_timer = 0.35
                        if download_done and self.bankroll < 50:
                            self.crashed_after_done = True
        elif self.state == "CRASHED":
            if self.state_t >= 1.55:
                self._start_round(place_bet=True)

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [[[9, 10, 20] if r == 0 else [7, 9, 17 + r] for _ in range(w)] for r in range(h)]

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

        # Sub-pixel Braille curve canvas (cols 6 .. w-18, rows 1 .. h-1)
        x_left = 6
        x_right = max(x_left + 18, w - 18)
        chart_w = x_right - x_left
        chart_h = h - 1  # 6 rows -> 24 vertical Braille dots!
        max_t = max(4.5, self.flight_t * 1.15)
        max_m = max(2.2, self.mult * 1.25)

        # Y-axis scale ticks
        for row_i, frac in [(1, 1.0), (3, 0.5), (h - 1, 0.0)]:
            val = 1.0 + (max_m - 1.0) * frac
            lbl = f"{val:4.1f}x"
            for i, ch in enumerate(lbl):
                put(row_i, i, ch, (72, 92, 132), shake=False)
            put(row_i, x_left - 1, "┤", (45, 58, 92), shake=False)
        for r in range(1, h):
            if chars[r][x_left - 1] == " ":
                put(r, x_left - 1, "│", (38, 48, 76), shake=False)

        # Plot exponential rocket curve on 2x4 Braille sub-pixel grid!
        b_bits = [[0] * chart_w for _ in range(chart_h)]
        tip_rc = (h - 1, x_left)
        samples = max(24, chart_w * 2)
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
            if s_i == samples:
                tip_rc = (1 + rr, x_left + cc)

        curve_col = (
            (255, 65, 90)
            if self.state == "CRASHED"
            else (_lerp_rgb((75, 245, 165), (255, 230, 85), min(1.0, (self.mult - 1.0) / 4.0)))
        )
        for rr in range(chart_h):
            for cc in range(chart_w):
                bits = b_bits[rr][cc]
                if bits:
                    put(1 + rr, x_left + cc, chr(0x2800 | bits), curve_col)

        # Glowing rocket tip / crash burst
        tr, tc = tip_rc
        if self.state == "CRASHED":
            add_glow(tr, tc, (255, 45, 75), 2, 6, 0.55)
            put(tr, tc, "✕", (255, 240, 180))
        else:
            add_glow(tr, tc, curve_col, 2, 5, 0.42)
            put(tr, tc, "▶", (255, 255, 255))

        # Big center multiplier readout + status
        mid_c = x_left + chart_w // 2
        if self.state == "CRASHED":
            mtxt = f"CRASHED @ {self.mult:.2f}x"
            mcol = (255, 80, 105)
        elif self.cashed_out:
            mtxt = f"{self.mult:.2f}x  [SAFE {self.cashout_mult:.2f}x]"
            mcol = (120, 255, 165)
        else:
            mtxt = f"{self.mult:.2f}x"
            mcol = _lerp_rgb((125, 255, 185), (255, 240, 105), min(1.0, (self.mult - 1.0) / 3.0))
        mx = max(x_left + 2, mid_c - len(mtxt) // 2)
        for i, ch in enumerate(mtxt):
            put(2, mx + i, ch, mcol, shake=False)

        # Right telemetry panel
        rx0 = x_right + 2
        if rx0 + 13 < w:
            cur_bet = self.active_bet if self.active_bet > 0 else self.bet_tiers[self.bet_idx]
            live_win = int(round(self.active_bet * self.mult)) if (self.active_bet > 0 and not self.cashed_out) else 0
            panel = [
                (f"CR  {self.bankroll:5d}", (255, 235, 110)),
                (f"BET {cur_bet:5d}", (110, 225, 255)),
                (
                    f"WIN +{max(0, live_win - self.active_bet):4d}" if live_win > 0 else f"PF#{self.commit_short}",
                    (120, 255, 165) if live_win > 0 else (120, 140, 180),
                ),
                (
                    "[Space] OUT!" if (self.state == "FLYING" and self.active_bet > 0 and not self.cashed_out) else "[Space] BET",
                    (255, 220, 85) if self.state == "FLYING" else (140, 175, 220),
                ),
            ]
            for pi, (ptxt, pcol) in enumerate(panel):
                for i, ch in enumerate(ptxt):
                    put(1 + pi, rx0 + i, ch, pcol, shake=False)

        # Sparks & Popups
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            put(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))
        for px, py, txt, ttl, rgb in self.popups:
            ri = max(1, min(h - 1, int(round(py))))
            ci = max(1, min(w - len(txt) - 1, int(round(px)) - len(txt) // 2))
            col = _lerp_rgb((35, 42, 68), rgb, min(1.0, ttl * 2.0))
            for i, ch in enumerate(txt):
                put(ri, ci + i, ch, col, shake=False)

        # Top HUD
        left_h = f"PROVABLY FAIR #{self.nonce}" if not self.auto_mode else "AUTO DEMO · PROVABLY FAIR"
        for i, ch in enumerate(left_h):
            put(0, 1 + i, ch, (115, 215, 245), shake=False)
        right_h = f"BANK {self.bankroll} CR · PEAK {self.best}"
        rhx = max(len(left_h) + 2, w - len(right_h) - 1)
        for i, ch in enumerate(right_h):
            put(0, rhx + i, ch, (255, 230, 105), shake=False)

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

        # Bottom recent-crash history strip
        hist_cells = [(" ", (45, 58, 92), (10, 12, 22)) for _ in range(w)]
        cx_h = 1
        lbl_h = "LAST: "
        for ch in lbl_h:
            if cx_h < w:
                hist_cells[cx_h] = (ch, (125, 145, 185), (10, 12, 22))
                cx_h += 1
        for hv in self.history:
            tok = f"{hv:.2f}x"
            if cx_h + len(tok) + 2 >= w:
                break
            hc = (255, 225, 85) if hv >= 5.0 else ((105, 245, 165) if hv >= 2.0 else (255, 85, 105))
            hb = (34, 28, 12) if hv >= 5.0 else ((14, 34, 24) if hv >= 2.0 else (36, 14, 20))
            for ch in tok:
                hist_cells[cx_h] = (ch, hc, hb)
                cx_h += 1
            cx_h += 2

        if not use_color:
            rows.append("".join(ch for ch, _, _ in hist_cells))
            return rows
        out, cur_fg, cur_bg = [], None, None
        for ch, fg, bg in hist_cells:
            if fg != cur_fg or bg != cur_bg:
                out.append(f"\x1b[38;2;{fg[0]};{fg[1]};{fg[2]};48;2;{bg[0]};{bg[1]};{bg[2]}m")
                cur_fg, cur_bg = fg, bg
            out.append(ch)
        out.append("\x1b[0m")
        rows.append("".join(out))
        return rows
