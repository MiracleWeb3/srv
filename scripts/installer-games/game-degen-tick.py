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


_VOL_GLYPHS = " ▁▂▃▄▅▆▇█"
_TPSL_PRESETS = [
    (None, None, "OFF"),
    (60.0, 40.0, "+60/-40%"),
    (120.0, 50.0, "+120/-50%"),
    (250.0, 60.0, "+250/-60%"),
]


class Game:
    TITLE = "DEGEN TICK x1000"
    CONTROLS = "[↑] LONG · [↓] SHORT · [Space] Закрыть · [←/→] Плечо · [c] TP/SL"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height  # 7..20 rows
        self.sfx = sfx
        self.bankroll = 1000
        self.margin = 100
        self.leverages = [100, 250, 500, 1000]
        self.lev_idx = 2  # default 500x
        self.tpsl_idx = 1  # default +60/-40% TP/SL active!
        self.best = 1000
        self.score = 1000.0

        self.price = 100.0
        self.prev_price = 100.0
        # candles: list of [open, high, low, close, volume, is_whale]
        self.candles = []
        self.cur_candle = [100.0, 100.0, 100.0, 100.0, 12.0, False]
        self.candle_t = 0.0
        self.tick_t = 0.0

        # Orderbook & Whale Stop-Hunt Microstructure
        self.asks = [random.uniform(0.25, 0.75) for _ in range(6)]
        self.bids = [random.uniform(0.25, 0.75) for _ in range(6)]
        self.whale_dir = 0       # -1 (sell wall -> dump), 0 (calm), +1 (buy wall -> pump)
        self.whale_charge = 0.0  # 0..1 builds visibly before whale wick!
        self.whale_cd = 2.6
        self.whale_flash_t = 0.0

        # Position & Trade Telemetry
        self.pos = None
        self.trades_total = 0
        self.trades_won = 0
        self.best_roe = 0.0
        self.trade_log = []  # recent closed trades: [(side_ch, lev, roe_pct, tag)]
        self.last_msg = "OPEN LONG [↑] OR SHORT [↓] · WATCH WHALE WALLS!"
        self.last_msg_rgb = (125, 220, 250)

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

        # Pre-seed 42 realistic Jump-Diffusion candles so wide charts are full immediately
        p = 100.0
        for _ in range(42):
            o = p
            hi, lo = o, o
            vol = random.uniform(10.0, 28.0)
            is_w = False
            for _ in range(6):
                p, jumped = self._next_price(p)
                hi, lo = max(hi, p), min(lo, p)
                if jumped:
                    vol += random.uniform(22.0, 45.0)
                    is_w = True
            self.candles.append([o, hi, lo, p, vol, is_w])
        self.price = p
        self.prev_price = p
        self.cur_candle = [p, p, p, p, 14.0, False]

    @staticmethod
    def _next_price(p, impulse=0.0):
        step = random.gauss(0.0, 0.00072) + impulse
        jumped = abs(impulse) > 0.001
        if impulse == 0.0 and random.random() < 0.04:
            step += random.choice([-1.0, 1.0]) * random.uniform(0.0014, 0.0028)
            jumped = True
        return max(50.0, min(200.0, p * (1.0 + step))), jumped

    def _sparks(self, x, y, count, rgb0, rgb1=(135, 25, 45)):
        for _ in range(count):
            ttl = random.uniform(0.20, 0.50)
            self.particles.append([
                x + random.uniform(-1.0, 1.0),
                y + random.uniform(-0.5, 0.5),
                random.uniform(-16.0, 16.0),
                random.uniform(-6.0, 6.0),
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
            self.pos = None
            self.trades_total = 0
            self.trades_won = 0
            self.best_roe = 0.0
            self.trade_log = []

    def _apply_tpsl(self, pos):
        tp_pct, sl_pct, _ = _TPSL_PRESETS[self.tpsl_idx]
        if tp_pct is not None:
            pos["tp"] = pos["entry"] * (1.0 + pos["side"] * ((tp_pct / 100.0) / pos["lev"]))
            pos["sl"] = pos["entry"] * (1.0 - pos["side"] * ((sl_pct / 100.0) / pos["lev"]))
        else:
            pos["tp"] = None
            pos["sl"] = None

    def _open_pos(self, side, from_user=False):
        if self.pos is not None:
            return
        if self.bankroll < self.margin:
            self.bankroll = 1000
        lev = self.leverages[self.lev_idx]
        self.bankroll -= self.margin
        liq = self.price * (1.0 - side * (0.92 / lev))
        self.pos = {
            "side": side,
            "entry": self.price,
            "liq": liq,
            "lev": lev,
            "margin": self.margin,
            "tp": None,
            "sl": None,
        }
        self._apply_tpsl(self.pos)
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

    def _record_trade(self, pos, roe_pct, tag):
        self.trades_total += 1
        if roe_pct > 0:
            self.trades_won += 1
        if roe_pct > self.best_roe:
            self.best_roe = roe_pct
        self.trade_log.insert(0, ("L" if pos["side"] > 0 else "S", pos["lev"], roe_pct, tag))
        self.trade_log = self.trade_log[:6]

    def _close_pos(self, from_user=False, tag="CLOSE"):
        if not self.pos:
            return
        pos = self.pos
        pnl, pct = self._unrealized_pnl()
        ret = max(0, pos["margin"] + pnl)
        self.bankroll += ret
        self.pos = None
        self.score = float(self.bankroll)
        self._record_trade(pos, pct, tag)
        if pnl >= 0:
            self.border_flash = 0.26
            self.border_flash_col = 226 if tag == "TP" else 82
            self.last_msg = f"{tag} +{pnl} CR ({pct:+.0f}% ROE)!"
            self.last_msg_rgb = (255, 235, 95) if tag == "TP" else (120, 255, 165)
            self._sparks(self.w * 0.45, max(3.0, self.h * 0.42), 16, (150, 255, 185), (45, 200, 125))
            if from_user or (not self.auto_mode and tag == "TP"):
                self.sfx.play("win" if pnl >= 80 else "coin")
        else:
            self.border_flash = 0.18
            self.border_flash_col = 208
            self.last_msg = f"{tag} {pnl} CR ({pct:+.0f}% ROE)"
            self.last_msg_rgb = (255, 165, 85)
            if from_user or (not self.auto_mode and tag == "SL"):
                self.sfx.play("deflect" if tag == "SL" else "select")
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
        elif action == "slow":
            self.tpsl_idx = (self.tpsl_idx + 1) % len(_TPSL_PRESETS)
            if self.pos is not None:
                self._apply_tpsl(self.pos)
            _, _, lbl = _TPSL_PRESETS[self.tpsl_idx]
            self.last_msg = f"TP/SL PROTECTION: {lbl}"
            self.last_msg_rgb = (255, 222, 95)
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
        elif action == "action":
            if self.pos is not None:
                self._close_pos(from_user=True)
            else:
                self._open_pos(1, from_user=True)

    def _update_orderbook(self, dt):
        # Ambient liquidity shimmer
        for i in range(len(self.asks)):
            self.asks[i] = max(0.15, min(0.82, self.asks[i] + random.uniform(-0.14, 0.14) * dt * 4.0))
            self.bids[i] = max(0.15, min(0.82, self.bids[i] + random.uniform(-0.14, 0.14) * dt * 4.0))

        if self.whale_dir == 0:
            self.whale_cd -= dt
            if self.whale_cd <= 0:
                # Bias stop-hunt slightly toward liquidating active position (true degen perp exchange!),
                # or random direction if flat!
                if self.pos is not None and random.random() < 0.55:
                    self.whale_dir = -self.pos["side"]
                else:
                    self.whale_dir = random.choice([-1, 1])
                self.whale_charge = 0.08
        else:
            self.whale_charge += dt * 0.62
            if self.whale_dir < 0:
                self.asks[-1] = min(1.0, 0.55 + 0.45 * self.whale_charge)
                self.asks[-2] = min(1.0, 0.40 + 0.50 * self.whale_charge)
            else:
                self.bids[0] = min(1.0, 0.55 + 0.45 * self.whale_charge)
                self.bids[1] = min(1.0, 0.40 + 0.50 * self.whale_charge)
            if self.whale_charge >= 1.0:
                # Trigger VIOLENT WHALE WICK!
                w_dir = self.whale_dir
                self.whale_dir = 0
                self.whale_charge = 0.0
                self.whale_cd = random.uniform(2.8, 5.2)
                self.whale_flash_t = 0.45
                imp = w_dir * random.uniform(0.0024, 0.0042)
                self.prev_price = self.price
                self.price, _ = self._next_price(self.price, impulse=imp)
                self.cur_candle[1] = max(self.cur_candle[1], self.price)
                self.cur_candle[2] = min(self.cur_candle[2], self.price)
                self.cur_candle[3] = self.price
                self.cur_candle[4] += random.uniform(55.0, 95.0)
                self.cur_candle[5] = True
                self.shake_t = max(self.shake_t, 0.28)
                self.shake_mag = max(self.shake_mag, 1.65)
                self._sparks(
                    self.w * 0.50,
                    max(2.0, self.h * 0.40),
                    16,
                    (125, 255, 175) if w_dir > 0 else (255, 95, 115),
                    (255, 225, 90),
                )
                self.last_msg = "WHALE PUMP WICK! ▲▲" if w_dir > 0 else "WHALE STOP-HUNT DUMP! ▼▼"
                self.last_msg_rgb = (115, 255, 175) if w_dir > 0 else (255, 85, 110)
                if not self.auto_mode:
                    self.sfx.play("slash")

    def _check_position_triggers(self):
        if self.pos is None:
            return
        pos = self.pos
        # 1. Liquidation wick check!
        liq = pos["liq"]
        hit_liq = (pos["side"] > 0 and self.price <= liq) or (pos["side"] < 0 and self.price >= liq)
        if hit_liq:
            self.pos = None
            self._record_trade(pos, -100.0, "LIQ")
            self.hitstop_t = 0.055
            self.shake_t = 0.34
            self.shake_mag = 1.8
            self.border_flash = 0.34
            self.border_flash_col = 196
            self.last_msg = f"LIQUIDATED! -{pos['margin']} CR ({pos['lev']}x)"
            self.last_msg_rgb = (255, 65, 90)
            self._sparks(self.w * 0.48, max(3.0, self.h * 0.42), 24, (255, 235, 165), (245, 35, 70))
            if not self.auto_mode:
                self.sfx.play("crash")
                self.crash_timer = 0.35
            return
        # 2. Take-Profit / Stop-Loss check!
        if pos["tp"] is not None:
            hit_tp = (pos["side"] > 0 and self.price >= pos["tp"]) or (pos["side"] < 0 and self.price <= pos["tp"])
            if hit_tp:
                self._close_pos(from_user=False, tag="TP")
                return
        if pos["sl"] is not None:
            hit_sl = (pos["side"] > 0 and self.price <= pos["sl"]) or (pos["side"] < 0 and self.price >= pos["sl"])
            if hit_sl:
                self._close_pos(from_user=False, tag="SL")
                return

    def step(self, dt, download_done=False):
        dt = min(dt, 0.05)
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.whale_flash_t = max(0.0, self.whale_flash_t - dt)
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

        self._update_orderbook(dt)
        self._check_position_triggers()

        # Advance price ticks at ~12.5 Hz & seal candle every 0.45s
        self.tick_t += dt
        if self.tick_t >= 0.08:
            self.tick_t = 0.0
            self.prev_price = self.price
            self.price, jumped = self._next_price(self.price)
            self.cur_candle[1] = max(self.cur_candle[1], self.price)
            self.cur_candle[2] = min(self.cur_candle[2], self.price)
            self.cur_candle[3] = self.price
            self.cur_candle[4] += random.uniform(3.0, 9.0) + (28.0 if jumped else 0.0)
            if jumped:
                self.cur_candle[5] = True
                self.shake_t = max(self.shake_t, 0.14)
                self.shake_mag = max(self.shake_mag, 0.9)
            self._check_position_triggers()

        self.candle_t += dt
        if self.candle_t >= 0.45:
            self.candle_t = 0.0
            self.candles.append(list(self.cur_candle))
            if len(self.candles) > 80:
                self.candles.pop(0)
            self.cur_candle = [self.price, self.price, self.price, self.price, 8.0, False]

        if self.auto_mode:
            if self.pos is None:
                # Demo front-runs visible whale wall!
                side = self.whale_dir if self.whale_dir != 0 else random.choice([-1, 1])
                self._open_pos(side, False)
            else:
                _, pct = self._unrealized_pnl()
                if pct >= 55.0:
                    self._close_pos(False, tag="CLOSE")

    def render(self, use_color):
        w, h = self.w, self.h
        chars = [[" "] * w for _ in range(h)]
        fgs = [[None] * w for _ in range(h)]
        bgs = [[[9, 10, 19] if r == 0 else [6, 8, 15 + min(12, r)] for _ in range(w)] for r in range(h)]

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
                    bgs[r][c] = [_clamp(bg_override[0]), _clamp(bg_override[1]), _clamp(bg_override[2])]

        def put_str(r, c, txt, fg, shake=False, bg_override=None, max_x=None):
            lim = w if max_x is None else min(w, max_x)
            for i, ch in enumerate(txt):
                if c + i >= lim:
                    break
                put(r, c + i, ch, fg, shake=shake, bg_override=bg_override)

        # Layout geometry: Y-axis + Candles/Volume + Orderbook Whale Wall + Right Telemetry Panel
        show_axis = w >= 68
        show_ob = w >= 72 and h >= 10
        panel_w = 22 if w >= 86 else (19 if w >= 72 else 17)
        ob_w = 8 if show_ob else 0
        chart_l = 7 if show_axis else 1
        chart_r = max(chart_l + 20, w - panel_w - ob_w - 2)
        chart_w = chart_r - chart_l

        if h >= 18:
            vol_rows = 3
        elif h >= 15:
            vol_rows = 2
        elif h >= 12:
            vol_rows = 1
        else:
            vol_rows = 0
        candle_rows = max(6, h - 1 - vol_rows)  # up to 16 rows = 32 half-block sub-pixels!
        max_sub = candle_rows * 2 - 1

        max_candles = max(10, chart_w // 2)
        visible = (self.candles + [self.cur_candle])[-max_candles:]
        hi_all = max(c[1] for c in visible)
        lo_all = min(c[2] for c in visible)
        if self.pos:
            hi_all = max(hi_all, self.pos["entry"], self.pos["liq"])
            lo_all = min(lo_all, self.pos["entry"], self.pos["liq"])
            if self.pos["tp"] is not None:
                hi_all = max(hi_all, self.pos["tp"])
                lo_all = min(lo_all, self.pos["tp"])
            if self.pos["sl"] is not None:
                hi_all = max(hi_all, self.pos["sl"])
                lo_all = min(lo_all, self.pos["sl"])
        span = max(0.32, (hi_all - lo_all) * 1.16)
        mid_p = (hi_all + lo_all) * 0.5
        p_top = mid_p + span * 0.5
        p_bot = mid_p - span * 0.5

        def p_to_sub(val):
            frac = (p_top - val) / max(0.0005, p_top - p_bot)
            return max(0, min(max_sub, int(round(frac * max_sub))))

        # Left Y-axis scale labels & faint grid
        if show_axis:
            n_t = 5 if candle_rows >= 13 else (4 if candle_rows >= 9 else 3)
            for ti in range(n_t):
                rr = 1 + int(round(ti * (candle_rows - 1) / max(1, n_t - 1)))
                frac = (rr - 1) / max(1.0, float(candle_rows - 1))
                pv = p_top - frac * (p_top - p_bot)
                put_str(rr, 0, f"{pv:6.2f}", (78, 96, 134), max_x=chart_l - 1)
                put(rr, chart_l - 1, "┤", (45, 58, 90), shake=False)
                if candle_rows >= 10:
                    for cc in range(chart_l, chart_r, 4):
                        put(rr, cc, "·", (22, 30, 50), shake=False)
            for r in range(1, h):
                if chars[r][chart_l - 1] == " ":
                    put(r, chart_l - 1, "│", (36, 46, 74), shake=False)

        # Guide lines first (under candlesticks): TP (gold), SL (amber), ENTRY (emerald), LIQ (pulsing crimson)!
        pulse = 0.5 + 0.5 * math.sin(self.t * 10.0)
        badges = []
        if self.pos:
            er = 1 + p_to_sub(self.pos["entry"]) // 2
            lr = 1 + p_to_sub(self.pos["liq"]) // 2
            dist_liq = abs(self.price - self.pos["liq"]) / max(0.001, abs(self.pos["entry"] - self.pos["liq"]))
            danger = dist_liq < 0.38
            liq_line_col = _lerp_rgb((165, 36, 58), (255, 78, 102), (0.5 + 0.5 * pulse) if danger else 0.35 * pulse)

            if self.pos["tp"] is not None:
                tpr = 1 + p_to_sub(self.pos["tp"]) // 2
                for c in range(chart_l, chart_r, 3):
                    put(tpr, c, "╌", (165, 140, 52), shake=False)
                badges.append((tpr, "TP", (255, 232, 95), (34, 28, 12)))
            if self.pos["sl"] is not None:
                slr = 1 + p_to_sub(self.pos["sl"]) // 2
                for c in range(chart_l, chart_r, 3):
                    put(slr, c, "╌", (175, 98, 42), shake=False)
                badges.append((slr, "SL", (255, 172, 78), (38, 22, 12)))

            for c in range(chart_l, chart_r):
                if (c - chart_l) % 2 == 0:
                    put(er, c, "─", (45, 148, 98), shake=False)
                    put(lr, c, "━" if (danger and c % 4 == 0) else "╌", liq_line_col, shake=False)
            badges.append((er, "ENTRY", (105, 250, 168), (14, 38, 26)))
            badges.append((lr, "LIQ!", (255, 240, 180) if danger else (255, 82, 104), (72, 14, 24) if danger else (42, 14, 22)))

        # TrueColor Half-Block Candlesticks + Volume Histogram!
        max_vol = max(1.0, max(c[4] for c in visible))
        for idx, (o, hi, lo, cl, vol, is_w) in enumerate(visible):
            col_x = chart_l + idx * 2
            if col_x >= chart_r:
                break
            bull = cl >= o
            body_rgb = (68, 248, 154) if bull else (255, 70, 96)
            wick_rgb = (255, 225, 95) if is_w else ((42, 158, 98) if bull else (172, 46, 68))
            h_hi = p_to_sub(hi)
            h_lo = p_to_sub(lo)
            b_top = p_to_sub(max(o, cl))
            b_bot = p_to_sub(min(o, cl))
            for r in range(candle_rows):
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

            # Synced Volume Histogram below candlesticks!
            if vol_rows > 0:
                v_frac = min(1.0, vol / max_vol)
                v_levels = v_frac * (vol_rows * 8)
                v_col = (255, 222, 92) if is_w else ((48, 185, 118) if bull else (195, 55, 78))
                for vr in range(vol_rows):
                    row_y = 1 + candle_rows + (vol_rows - 1 - vr)
                    rem = v_levels - vr * 8
                    if rem >= 8:
                        g = "█"
                    elif rem > 0.3:
                        g = _VOL_GLYPHS[max(1, min(8, int(round(rem))))]
                    else:
                        g = " "
                    if g != " ":
                        put(row_y, col_x, g, v_col, shake=False)

        # Draw guide badges ON TOP of candles so TP/SL/ENTRY/LIQ are always crisp!
        for br, btxt, bfg, bbg in badges:
            put_str(br, chart_l, btxt, bfg, bg_override=bbg, max_x=chart_r)

        if vol_rows > 0:
            vol_top = 1 + candle_rows
            put_str(vol_top, 1 if show_axis else chart_l, "VOL", (82, 102, 145), max_x=chart_l if show_axis else chart_r)

        # Orderbook / Whale Stop-Hunt Wall Panel (between chart and telemetry)
        ob_x = chart_r + 1
        if show_ob:
            for r in range(1, h):
                put(r, chart_r, "│", (34, 44, 72), shake=False)
            ob_hdr = "WHALE!" if self.whale_dir != 0 else "ASK/BID"
            ob_hc = (255, 225, 85) if self.whale_dir != 0 else (105, 128, 170)
            put_str(1, ob_x, ob_hdr, ob_hc, max_x=ob_x + ob_w)
            ob_rows = max(4, h - 2)
            half_ob = (ob_rows - 1) // 2
            for i in range(half_ob):
                lvl = self.asks[i % len(self.asks)]
                is_wall = self.whale_dir < 0 and i >= half_ob - 2
                bw = max(1, int(round(lvl * (ob_w - 1))))
                col = _lerp_rgb((225, 58, 82), (255, 215, 88), pulse) if is_wall else (175, 48, 72)
                bar = ("█" * bw) + ("!" if is_wall and bw < ob_w else "")
                put_str(2 + i, ob_x, bar, col, max_x=ob_x + ob_w)
            put_str(2 + half_ob, ob_x, "─" * ob_w, (62, 74, 110), max_x=ob_x + ob_w)
            for i in range(ob_rows - half_ob - 1):
                lvl = self.bids[i % len(self.bids)]
                is_wall = self.whale_dir > 0 and i < 2
                bw = max(1, int(round(lvl * (ob_w - 1))))
                col = _lerp_rgb((58, 225, 138), (255, 232, 95), pulse) if is_wall else (46, 158, 102)
                bar = ("█" * bw) + ("!" if is_wall and bw < ob_w else "")
                put_str(3 + half_ob + i, ob_x, bar, col, max_x=ob_x + ob_w)

        # Right Live Position, TP/SL, Win-Rate & Trade History Panel
        px0 = chart_r + ob_w + (2 if show_ob else 1)
        for r in range(1, h):
            put(r, px0 - 1, "│", (34, 44, 72), shake=False)
        lev = self.leverages[self.lev_idx]
        _, _, tpsl_lbl = _TPSL_PRESETS[self.tpsl_idx]
        dir_arr = "▲" if self.price >= self.prev_price else "▼"
        arr_c = (105, 250, 165) if self.price >= self.prev_price else (255, 80, 105)
        if self.pos:
            pnl, pct = self._unrealized_pnl()
            pnl_c = (115, 255, 165) if pnl >= 0 else (255, 75, 100)
            side_s = f"{'LONG' if self.pos['side'] > 0 else 'SHORT'} {self.pos['lev']}x"
            panel = [
                (f"PX {self.price:7.3f} {dir_arr}", arr_c),
                (side_s, (115, 255, 165) if self.pos["side"] > 0 else (255, 95, 115)),
                (f"PNL {pnl:+6d} CR", pnl_c),
                (f"ROE {pct:+6.1f}%", pnl_c),
                (f"LIQ {self.pos['liq']:7.3f}", (255, 80, 100)),
                (f"TP/SL {tpsl_lbl}", (255, 222, 95) if self.pos["tp"] else (120, 138, 175)),
            ]
        else:
            panel = [
                (f"PX {self.price:7.3f} {dir_arr}", arr_c),
                (f"LEV   {lev:4d}x", (255, 225, 95)),
                (f"BET   {self.margin:4d} CR", (120, 220, 250)),
                (f"TP/SL {tpsl_lbl}", (255, 220, 95) if self.tpsl_idx > 0 else (120, 138, 175)),
                ("[↑] LONG · [↓] SHRT", (115, 255, 165)),
                ("[←/→] LEV · [c] TPSL", (135, 160, 200)),
            ]

        if h >= 10:
            wr = int(round((self.trades_won / max(1, self.trades_total)) * 100)) if self.trades_total else 0
            panel.extend([
                ("─" * min(panel_w - 1, 18), (44, 58, 92)),
                (f"WIN {wr:3d}% ({self.trades_won}/{self.trades_total})", (120, 240, 175) if wr >= 50 else (210, 185, 120)),
                (f"BEST ROE +{self.best_roe:4.0f}%", (255, 228, 95)),
            ])
        if h >= 13:
            panel.append(("─" * min(panel_w - 1, 18), (44, 58, 92)))
            panel.append(("RECENT TRADES:", (125, 175, 225)))
            for s_ch, t_lev, t_roe, t_tag in self.trade_log[: max(1, h - 13)]:
                t_col = (115, 248, 165) if t_roe > 0 else (255, 85, 108)
                short_tag = "CLS" if t_tag == "CLOSE" else t_tag[:3]
                panel.append((f"{s_ch} {t_lev:4d}x {t_roe:+4.0f}% {short_tag}", t_col))

        for pi, (ptxt, pcol) in enumerate(panel):
            if 1 + pi < h:
                put_str(1 + pi, px0, ptxt, pcol, max_x=w - 1)

        # Sparks (clamped inside chart area)
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            cx_p = int(round(px))
            if chart_l <= cx_p < chart_r:
                put(int(round(py)), cx_p, ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))

        # Top HUD
        w_tag = " · WHALE!" if self.whale_dir != 0 else ""
        left_h = f"BTC/PERP {self.price:.3f} · {lev}x{w_tag}" if not self.auto_mode else f"AUTO · {self.price:.3f}{w_tag}"
        right_h = f"BANK {self.bankroll} CR · PEAK {self.best}"
        rhx = max(1, w - len(right_h) - 1)
        put_str(0, 1, left_h, (255, 220, 90) if self.whale_dir != 0 else (120, 225, 250), max_x=max(2, rhx - 1))
        put_str(0, rhx, right_h, (255, 235, 110), max_x=w)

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

        # Bottom live ticker status rail
        txt = f" {self.last_msg}"[:w].ljust(w)
        if not use_color:
            rows.append(txt)
            return rows
        rr, gg, bb = _clamp(self.last_msg_rgb[0]), _clamp(self.last_msg_rgb[1]), _clamp(self.last_msg_rgb[2])
        rows.append(f"\x1b[38;2;{rr};{gg};{bb};48;2;12;14;24m{txt}\x1b[0m")
        return rows
