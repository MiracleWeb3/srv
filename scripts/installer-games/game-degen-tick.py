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


class Game:
    TITLE = "DEGEN TICK x1000"
    CONTROLS = "[↑] LONG · [↓] SHORT · [Space] Закрыть · [←/→] Плечо"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # 7 rows (0=HUD, 1..6=live candlestick chart)
        self.sfx = sfx
        self.bankroll = 1000
        self.margin = 100
        self.leverages = [100, 250, 500, 1000]
        self.lev_idx = 2  # default 500x!
        self.best = 1000
        self.score = 1000.0

        self.price = 100.0
        # candles: list of [open, high, low, close]
        self.candles = []
        self.cur_candle = [100.0, 100.0, 100.0, 100.0]
        self.candle_t = 0.0
        self.tick_t = 0.0

        # position: None | {"side": 1|-1, "entry": f, "liq": f, "lev": int, "margin": int}
        self.pos = None
        self.last_msg = "OPEN LONG [↑] OR SHORT [↓]"
        self.last_msg_rgb = (125, 215, 245)

        self.hitstop_t = 0.0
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

        # Pre-seed 24 realistic Jump-Diffusion candles
        p = 100.0
        for _ in range(24):
            o = p
            hi, lo = o, o
            for _ in range(6):
                p = self._next_price(p)
                hi, lo = max(hi, p), min(lo, p)
            self.candles.append([o, hi, lo, p])
        self.price = p
        self.cur_candle = [p, p, p, p]

    @staticmethod
    def _next_price(p):
        # Jump-Diffusion: dS/S = sigma * dW + J * dN
        step = random.gauss(0.0, 0.00075)
        if random.random() < 0.045:
            step += random.choice([-1.0, 1.0]) * random.uniform(0.0014, 0.0032)
        return max(50.0, min(200.0, p * (1.0 + step)))

    def _sparks(self, x, y, count, rgb0, rgb1=(135, 25, 45)):
        for _ in range(count):
            ttl = random.uniform(0.20, 0.48)
            self.particles.append([
                x + random.uniform(-1.0, 1.0),
                y + random.uniform(-0.4, 0.4),
                random.uniform(-14.0, 14.0),
                random.uniform(-5.0, 5.0),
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
            self.pos = None

    def _open_pos(self, side, from_user=False):
        if self.pos is not None:
            return
        if self.bankroll < self.margin:
            self.bankroll = 1000
        lev = self.leverages[self.lev_idx]
        self.bankroll -= self.margin
        # Real liquidation formula: entry * (1 - side * (0.92 / lev))
        liq = self.price * (1.0 - side * (0.92 / lev))
        self.pos = {
            "side": side,
            "entry": self.price,
            "liq": liq,
            "lev": lev,
            "margin": self.margin,
        }
        self.last_msg = f"{'LONG' if side > 0 else 'SHORT'} {lev}x @ {self.price:.3f} (LIQ {liq:.3f})"
        self.last_msg_rgb = (115, 255, 165) if side > 0 else (255, 110, 125)
        if from_user:
            self.sfx.play("select")

    def _unrealized_pnl(self):
        if not self.pos:
            return 0, 0.0
        pct = self.pos["side"] * ((self.price - self.pos["entry"]) / self.pos["entry"]) * self.pos["lev"]
        pnl = int(round(self.pos["margin"] * pct))
        return pnl, pct * 100.0

    def _close_pos(self, from_user=False):
        if not self.pos:
            return
        pnl, pct = self._unrealized_pnl()
        ret = max(0, self.pos["margin"] + pnl)
        self.bankroll += ret
        self.pos = None
        self.score = float(self.bankroll)
        if pnl >= 0:
            self.border_flash = 0.24
            self.border_flash_col = 82
            self.last_msg = f"CLOSED +{pnl} CR ({pct:+.0f}%)"
            self.last_msg_rgb = (120, 255, 165)
            self._sparks(self.w * 0.55, 3.0, 12, (150, 255, 185), (45, 200, 125))
            if from_user:
                self.sfx.play("win" if pnl >= 100 else "coin")
        else:
            self.last_msg = f"CLOSED {pnl} CR ({pct:+.0f}%)"
            self.last_msg_rgb = (255, 145, 95)
            if from_user:
                self.sfx.play("select")
        if not self.auto_mode:
            self.best = max(self.best, self.bankroll)

    def on_key(self, action):
        self._take_control()
        if action == "left":
            self.lev_idx = max(0, self.lev_idx - 1)
            self.sfx.play("select")
        elif action == "right":
            self.lev_idx = min(len(self.leverages) - 1, self.lev_idx + 1)
            self.sfx.play("select")
        elif action == "jump":
            if self.pos is None:
                self._open_pos(1, from_user=True)
            elif self.pos["side"] < 0:
                self._close_pos(from_user=True)
        elif action == "down":
            if self.pos is None:
                self._open_pos(-1, from_user=True)
            elif self.pos["side"] > 0:
                self._close_pos(from_user=True)
        elif action in ("action", "slow"):
            if self.pos is not None:
                self._close_pos(from_user=True)
            else:
                self._open_pos(1, from_user=True)

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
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

        # Advance price ticks at ~12 Hz & seal new candle every 0.45s
        self.tick_t += dt
        if self.tick_t >= 0.08:
            self.tick_t = 0.0
            self.price = self._next_price(self.price)
            self.cur_candle[1] = max(self.cur_candle[1], self.price)
            self.cur_candle[2] = min(self.cur_candle[2], self.price)
            self.cur_candle[3] = self.price

            # Liquidation wick check!
            if self.pos is not None:
                liq = self.pos["liq"]
                hit_liq = (self.pos["side"] > 0 and self.price <= liq) or (
                    self.pos["side"] < 0 and self.price >= liq
                )
                if hit_liq:
                    self.pos = None
                    self.hitstop_t = 0.055
                    self.shake_t = 0.30
                    self.shake_mag = 1.5
                    self.border_flash = 0.32
                    self.border_flash_col = 196
                    self.last_msg = f"LIQUIDATED! -{self.margin} CR"
                    self.last_msg_rgb = (255, 65, 90)
                    self._sparks(self.w * 0.55, 3.2, 20, (255, 235, 165), (245, 35, 70))
                    if not self.auto_mode:
                        self.sfx.play("crash")
                        self.crash_timer = 0.35

        self.candle_t += dt
        if self.candle_t >= 0.45:
            self.candle_t = 0.0
            self.candles.append(list(self.cur_candle))
            if len(self.candles) > 50:
                self.candles.pop(0)
            self.cur_candle = [self.price, self.price, self.price, self.price]

        if self.auto_mode:
            if self.pos is None:
                self._open_pos(random.choice([-1, 1]), False)
            else:
                _, pct = self._unrealized_pnl()
                if pct >= 65.0:
                    self._close_pos(False)

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [[[9, 10, 19] if r == 0 else [7, 9, 16 + r] for _ in range(w)] for r in range(h)]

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

        # Chart area: cols 1 .. w-20, rows 1 .. h-1 (6 rows = 12 half-block levels!)
        chart_r = max(24, w - 19)
        visible = (self.candles + [self.cur_candle])[-(chart_r // 2):]
        hi_all = max(c[1] for c in visible)
        lo_all = min(c[2] for c in visible)
        if self.pos:
            hi_all = max(hi_all, self.pos["entry"], self.pos["liq"])
            lo_all = min(lo_all, self.pos["entry"], self.pos["liq"])
        span = max(0.35, (hi_all - lo_all) * 1.18)
        mid_p = (hi_all + lo_all) * 0.5
        p_top = mid_p + span * 0.5
        p_bot = mid_p - span * 0.5

        def p_to_halfrow(val):
            frac = (p_top - val) / max(0.001, p_top - p_bot)
            return max(0, min(11, int(round(frac * 11))))

        # Horizontal ENTRY (green) & LIQ (red) guide lines across chart!
        if self.pos:
            er = 1 + p_to_halfrow(self.pos["entry"]) // 2
            lr = 1 + p_to_halfrow(self.pos["liq"]) // 2
            for c in range(1, chart_r):
                if c % 2 == 0:
                    put(er, c, "─", (45, 140, 95), shake=False)
                    put(lr, c, "╌" if c % 4 == 0 else "─", (175, 38, 62), shake=False)
            for i, ch in enumerate("ENTRY"):
                put(er, 1 + i, ch, (95, 245, 160), shake=False)
            for i, ch in enumerate("LIQ!"):
                put(lr, 1 + i, ch, (255, 75, 95), shake=False)

        # TrueColor Half-Block Candlesticks!
        for idx, (o, hi, lo, cl) in enumerate(visible):
            col_x = 1 + idx * 2
            if col_x >= chart_r:
                break
            bull = cl >= o
            body_rgb = (65, 245, 150) if bull else (255, 70, 95)
            wick_rgb = (40, 155, 95) if bull else (170, 45, 65)
            h_hi = p_to_halfrow(hi)
            h_lo = p_to_halfrow(lo)
            b_top = p_to_halfrow(max(o, cl))
            b_bot = p_to_halfrow(min(o, cl))
            for r in range(6):
                top_sub = r * 2
                bot_sub = r * 2 + 1
                in_b_top = b_top <= top_sub <= b_bot
                in_b_bot = b_top <= bot_sub <= b_bot
                in_w = h_hi <= bot_sub and top_sub <= h_lo
                if in_b_top and in_b_bot:
                    put(1 + r, col_x, "█", body_rgb)
                elif in_b_top:
                    put(1 + r, col_x, "▀", body_rgb)
                elif in_b_bot:
                    put(1 + r, col_x, "▄", body_rgb)
                elif in_w:
                    put(1 + r, col_x, "│", wick_rgb)

        # Right Live Position & P&L Panel
        px0 = chart_r + 1
        lev = self.leverages[self.lev_idx]
        if self.pos:
            pnl, pct = self._unrealized_pnl()
            pnl_c = (115, 255, 165) if pnl >= 0 else (255, 75, 100)
            side_s = f"{'LONG' if self.pos['side'] > 0 else 'SHORT'} {self.pos['lev']}x"
            panel = [
                (f"PX  {self.price:7.3f}", (230, 240, 255)),
                (side_s, (115, 255, 165) if self.pos["side"] > 0 else (255, 95, 115)),
                (f"PNL {pnl:+6d} CR", pnl_c),
                (f"ROE {pct:+6.1f}%", pnl_c),
                (f"LIQ {self.pos['liq']:7.3f}", (255, 80, 100)),
                ("[Space] CLOSE", (255, 225, 95)),
            ]
        else:
            panel = [
                (f"PX  {self.price:7.3f}", (230, 240, 255)),
                (f"LEV   {lev:4d}x", (255, 225, 95)),
                (f"BET   {self.margin:4d} CR", (120, 220, 250)),
                ("[↑] LONG", (115, 255, 165)),
                ("[↓] SHORT", (255, 95, 115)),
                ("[←/→] LEVERAGE", (135, 155, 195)),
            ]
        for pi, (ptxt, pcol) in enumerate(panel):
            if 1 + pi < h:
                for i, ch in enumerate(ptxt):
                    if px0 + i < w:
                        put(1 + pi, px0 + i, ch, pcol, shake=False)

        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            put(int(round(py)), int(round(px)), ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))

        # Top HUD
        left_h = f"BTC/PERP {self.price:.3f} · {lev}x" if not self.auto_mode else f"AUTO DEMO · {self.price:.3f}"
        for i, ch in enumerate(left_h):
            put(0, 1 + i, ch, (120, 225, 250), shake=False)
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

        # Bottom live ticker status rail
        txt = f" {self.last_msg}"[:w].ljust(w)
        if not use_color:
            rows.append(txt)
            return rows
        r, g, b = self.last_msg_rgb
        rows.append(f"\x1b[38;2;{r};{g};{b};48;2;12;14;24m{txt}\x1b[0m")
        return rows
