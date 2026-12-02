import math
import random
import time


def _clamp(v):
    return 0 if v < 0 else (255 if v > 255 else int(v))


def _rgb(c):
    return (_clamp(c[0]), _clamp(c[1]), _clamp(c[2]))


def _lerp(c1, c2, t):
    if t <= 0.0:
        return c1
    if t >= 1.0:
        return c2
    return (
        _clamp(c1[0] + (c2[0] - c1[0]) * t),
        _clamp(c1[1] + (c2[1] - c1[1]) * t),
        _clamp(c1[2] + (c2[2] - c1[2]) * t),
    )


def _encode_rows(ch_grid, fg_grid, bg_grid, use_color):
    if not use_color:
        return ["".join(row) for row in ch_grid]
    rows = []
    for ch_row, fg_row, bg_row in zip(ch_grid, fg_grid, bg_grid):
        out = []
        append = out.append
        cur_fg = None
        cur_bg = None
        for ch, fg, bg in zip(ch_row, fg_row, bg_row):
            if fg != cur_fg or bg != cur_bg:
                if bg != cur_bg and fg != cur_fg:
                    if fg is None:
                        append(f"\x1b[39;48;2;{bg[0]};{bg[1]};{bg[2]}m")
                    else:
                        append(f"\x1b[38;2;{fg[0]};{fg[1]};{fg[2]};48;2;{bg[0]};{bg[1]};{bg[2]}m")
                    cur_fg = fg
                    cur_bg = bg
                elif bg != cur_bg:
                    append(f"\x1b[48;2;{bg[0]};{bg[1]};{bg[2]}m")
                    cur_bg = bg
                else:
                    if fg is None:
                        append("\x1b[39m")
                    else:
                        append(f"\x1b[38;2;{fg[0]};{fg[1]};{fg[2]}m")
                    cur_fg = fg
            append(ch)
        append("\x1b[0m")
        rows.append("".join(out))
    return rows


_VOL_GLYPHS = " ▁▂▃▄▅▆▇█"
_LEVERAGES = (100, 250, 500, 1000)
_MARGIN_MODES = (
    (50,   "50 CR"),
    (100,  "100 CR"),
    (250,  "250 CR"),
    (None, "50% BK"),
)
_TPSL_PRESETS = (
    (None,  None, "OFF"),
    (60.0,  40.0, "+60/-40%"),
    (120.0, 50.0, "+120/-50%"),
    (250.0, 60.0, "+250/-60%"),
)
_OB_DEPTH = 32

DEFAULT_THEME = {
    "key": "quant",
    "name": "MIDNIGHT QUANT",
    "bg": (7, 9, 17),
    "bg2": (11, 14, 26),
    "panel": (15, 20, 35),
    "border": (46, 62, 104),
    "text": (232, 242, 255),
    "muted": (118, 138, 178),
    "accent": (56, 218, 255),
    "accent2": (192, 118, 255),
    "good": (64, 244, 152),
    "warn": (255, 212, 74),
    "bad": (255, 68, 96),
    "gold": (255, 228, 92),
}


class Game:
    V2_KEYS = True
    TITLE = "DEGEN TICK x1000"
    CONTROLS = "[↑] LONG · [↓] SHORT · [Space] Закрыть · [z] Флип · [←→] Плечо · [1-4] Маржа · [c] TP/SL · [r] Рестарт · [?]"

    def __init__(self, width, height, sfx):
        self.w = max(50, int(width))
        self.h = max(12, int(height))
        self.sfx = sfx
        self.theme = dict(DEFAULT_THEME)

        self.best = 1000
        self.score = 1000.0
        self.ever_played = False
        self.auto_mode = False
        self.last_input_t = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 82
        self.crashed_after_done = False
        self.crash_timer = 0.0
        self.show_help = False
        self.log_lines = []

        self.t = 0.0
        self._bg_ch = []
        self._bg_fg = []
        self._bg_bg = []
        self._lay = {}
        self._live_cx = 20.0
        self._live_cy = 10.0

        self._reset_session(silent=True)
        self._rebuild_bg()

    def _reset_session(self, silent=False):
        self.bankroll = 1000
        self.score = 1000.0
        self.best = max(self.best, 1000)
        self.lev_idx = 2     # 500x
        self.margin_idx = 1  # 100 CR
        self.tpsl_idx = 1    # +60/-40%

        self.price = 100.0
        self.prev_price = 100.0
        self.open_session_px = 100.0
        self.candles = []
        self.cur_candle = [100.0, 100.0, 100.0, 100.0, 12.0, False]
        self.candle_t = 0.0
        self.tick_t = 0.0

        # Real 32-level Orderbook (index 0 = closest to spread!)
        self.asks = [random.uniform(0.18, 0.72) for _ in range(_OB_DEPTH)]
        self.bids = [random.uniform(0.18, 0.72) for _ in range(_OB_DEPTH)]
        self.whale_dir = 0
        self.whale_charge = 0.0
        self.whale_cd = 2.4
        self.whale_flash_t = 0.0

        # Live order tape: [(price, is_buy, qty, is_whale)]
        self.order_tape = []

        self.pos = None
        self.trades_total = 0
        self.trades_won = 0
        self.best_roe = 0.0
        self.last_delta = 0
        self.delta_flash_t = 0.0
        self.trade_log = []
        self.log_lines = []

        self.last_msg = "TERMINAL ONLINE · [↑] LONG · [↓] SHORT · [←→] LEV · WATCH WHALE WALLS!"
        self.last_msg_rgb = self.theme["accent"]

        self.hitstop_t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.particles = []

        # Pre-seed 160 candles so even 240x56 wide charts are 100% full from frame 1!
        p = 100.0
        for _ in range(160):
            o = p
            hi, lo = o, o
            vol = random.uniform(10.0, 28.0)
            is_w = False
            for _ in range(6):
                p, jumped = self._next_price(p)
                hi = max(hi, p)
                lo = min(lo, p)
                if jumped:
                    vol += random.uniform(22.0, 48.0)
                    is_w = True
            self.candles.append([o, hi, lo, p, vol, is_w])
        self.price = p
        self.prev_price = p
        self.open_session_px = self.candles[-40][0]
        self.cur_candle = [p, p, p, p, 14.0, False]

        for _ in range(10):
            self.order_tape.append((
                p + random.uniform(-0.08, 0.08),
                random.random() < 0.5,
                round(random.uniform(0.8, 18.5), 1),
                False,
            ))

        self._push_log("BTC-PERP TERMINAL READY · 1000 CR", self.theme["accent"])
        self._push_log("TIP: FRONT-RUN WHALE WALLS OR SET TP/SL", self.theme["muted"])
        if not silent:
            self.sfx.play("select")

    def _push_log(self, msg, rgb=None):
        col = _rgb(rgb) if rgb is not None else self.theme["text"]
        self.log_lines.insert(0, (msg, col))
        if len(self.log_lines) > 14:
            self.log_lines.pop()

    def set_theme(self, theme):
        merged = dict(DEFAULT_THEME)
        for k, v in theme.items():
            if isinstance(v, (tuple, list)) and len(v) == 3:
                merged[k] = _rgb(v)
            else:
                merged[k] = v
        self.theme = merged
        self._rebuild_bg()

    def resize(self, width, height):
        self.w = max(50, int(width))
        self.h = max(12, int(height))
        self._rebuild_bg()

    def _rebuild_bg(self):
        w, h = self.w, self.h
        th = self.theme
        bg = th["bg"]
        bg2 = th["bg2"]
        panel = th["panel"]
        border = th["border"]

        wide = (w >= 110)
        show_axis = (w >= 68)
        show_ob = (w >= 72 and h >= 12)
        panel_w = max(26, min(44, w // 4)) if wide else (21 if w >= 80 else 18)
        ob_w = (19 if w >= 140 else 15) if wide else (8 if show_ob else 0)
        axis_w = 8 if show_axis else 0

        chart_l = 1
        # Layout: [chart] [right price axis] │ [orderbook] │ [quant deck]
        right_reserved = panel_w + 1 + (ob_w + 1 if show_ob else 0) + axis_w
        chart_r = max(chart_l + 18, w - right_reserved)
        chart_w = chart_r - chart_l
        axis_x = chart_r
        ob_x = axis_x + axis_w + 1
        px0 = (ob_x + ob_w + 1) if show_ob else (axis_x + axis_w + 1)

        vol_rows = max(2, min(7, h // 8)) if h >= 14 else 0
        div_row = (h - 2 - vol_rows) if vol_rows > 0 else (h - 1)
        candle_rows = max(6, div_row - 1)

        self._lay = {
            "wide": wide,
            "show_axis": show_axis,
            "show_ob": show_ob,
            "chart_l": chart_l,
            "chart_r": chart_r,
            "chart_w": chart_w,
            "axis_x": axis_x,
            "axis_w": axis_w,
            "ob_x": ob_x,
            "ob_w": ob_w,
            "px0": px0,
            "panel_w": w - px0,
            "vol_rows": vol_rows,
            "div_row": div_row,
            "candle_rows": candle_rows,
        }

        ch_grid = [[" "] * w for _ in range(h)]
        fg_grid = [[None] * w for _ in range(h)]
        bg_grid = [[bg] * w for _ in range(h)]

        bg_grid[0] = [panel] * w
        bg_grid[h - 1] = [bg2] * w

        chart_tint = _lerp(bg, bg2, 0.35)
        deck_bg = _lerp(bg2, panel, 0.35)
        for r in range(1, h - 1):
            row_bg = bg_grid[r]
            c_bg = bg if r < div_row else chart_tint
            for c in range(0, axis_x + axis_w):
                row_bg[c] = c_bg
            if show_ob:
                sep1 = axis_x + axis_w
                if sep1 < w:
                    ch_grid[r][sep1] = "│"
                    fg_grid[r][sep1] = border
                    row_bg[sep1] = bg2
                for c in range(ob_x, min(w, ob_x + ob_w)):
                    row_bg[c] = bg2
            sep2 = px0 - 1
            if 0 <= sep2 < w:
                ch_grid[r][sep2] = "│"
                fg_grid[r][sep2] = border
                row_bg[sep2] = bg2
            for c in range(px0, w):
                row_bg[c] = deck_bg

        if vol_rows > 0 and 1 < div_row < h - 1:
            for c in range(chart_l, min(w, axis_x + axis_w)):
                ch_grid[div_row][c] = "─"
                fg_grid[div_row][c] = border
            for i_ch, ch_v in enumerate(" VOL "):
                if chart_l + 1 + i_ch < chart_r:
                    ch_grid[div_row][chart_l + 1 + i_ch] = ch_v
                    fg_grid[div_row][chart_l + 1 + i_ch] = th["muted"]

        self._bg_ch = ch_grid
        self._bg_fg = fg_grid
        self._bg_bg = bg_grid

    @staticmethod
    def _next_price(p, impulse=0.0):
        step = random.gauss(0.0, 0.00072) + impulse
        jumped = abs(impulse) > 0.001
        if impulse == 0.0 and random.random() < 0.04:
            step += random.choice((-1.0, 1.0)) * random.uniform(0.0014, 0.0028)
            jumped = True
        return max(50.0, min(200.0, p * (1.0 + step))), jumped

    def _active_margin_amount(self):
        val, _ = _MARGIN_MODES[self.margin_idx]
        if val is None:
            return max(50, int((self.bankroll // 2) // 10) * 10)
        return val

    def _sparks(self, x, y, count, rgb0, rgb1=(135, 25, 45)):
        c0, c1 = _rgb(rgb0), _rgb(rgb1)
        for _ in range(count):
            ttl = random.uniform(0.22, 0.56)
            self.particles.append([
                x + random.uniform(-1.5, 1.5),
                y + random.uniform(-0.6, 0.6),
                random.uniform(-18.0, 18.0),
                random.uniform(-7.0, 7.0),
                random.choice(("✦", "✧", "*", "·", "°")),
                ttl,
                ttl,
                c0,
                c1,
            ])

    def _apply_tpsl(self, pos):
        tp_pct, sl_pct, _ = _TPSL_PRESETS[self.tpsl_idx]
        if tp_pct is not None:
            pos["tp"] = pos["entry"] * (1.0 + pos["side"] * ((tp_pct / 100.0) / pos["lev"]))
            pos["sl"] = pos["entry"] * (1.0 - pos["side"] * ((sl_pct / 100.0) / pos["lev"]))
        else:
            pos["tp"] = None
            pos["sl"] = None

    def _open_pos(self, side):
        if self.pos is not None:
            return
        if self.bankroll < 50:
            self.bankroll += 1000
            self.last_delta = 1000
            self.delta_flash_t = 1.6
            self.border_flash = 0.30
            self.border_flash_col = 226
            self._push_log("+1000 CR MARGIN REFILL!", self.theme["gold"])
            self.sfx.play("boost")

        wanted = self._active_margin_amount()
        margin = min(self.bankroll, max(50, wanted))
        if margin < wanted:
            self._push_log(f"MARGIN CLAMPED {wanted}->{margin} CR", self.theme["warn"])

        lev = _LEVERAGES[self.lev_idx]
        self.bankroll -= margin
        self.score = float(self.bankroll)
        liq = self.price * (1.0 - side * (0.92 / lev))
        self.pos = {
            "side": side,
            "entry": self.price,
            "liq": liq,
            "lev": lev,
            "margin": margin,
            "tp": None,
            "sl": None,
        }
        self._apply_tpsl(self.pos)
        s_lbl = "LONG" if side > 0 else "SHORT"
        self.last_msg = f"OPEN {s_lbl} {lev}x ({margin} CR) @ {self.price:.3f} · LIQ {liq:.3f}"
        self.last_msg_rgb = self.theme["good"] if side > 0 else self.theme["bad"]
        self._push_log(f"OPEN {s_lbl} {lev}x {margin}CR @ {self.price:.2f}", self.last_msg_rgb)
        self.sfx.play("select")

    def _unrealized_pnl(self):
        if not self.pos:
            return 0, 0.0
        pct = self.pos["side"] * ((self.price - self.pos["entry"]) / self.pos["entry"]) * self.pos["lev"]
        pnl = int(round(self.pos["margin"] * pct))
        roe = pct * 100.0
        if abs(roe) < 0.05:
            roe = 0.0
        return pnl, roe

    def _record_trade(self, pos, roe_pct, tag):
        clean_roe = 0.0 if abs(roe_pct) < 0.5 else roe_pct
        self.trades_total += 1
        if clean_roe > 0.0:
            self.trades_won += 1
        if clean_roe > self.best_roe:
            self.best_roe = clean_roe
        self.trade_log.insert(0, ("L" if pos["side"] > 0 else "S", pos["lev"], clean_roe, tag))
        if len(self.trade_log) > 12:
            self.trade_log.pop()

    def _close_pos(self, tag="CLOSE"):
        if not self.pos:
            return
        pos = self.pos
        pnl, pct = self._unrealized_pnl()
        clean_pct = 0.0 if abs(pct) < 0.5 else pct
        ret = max(0, pos["margin"] + pnl)
        self.bankroll += ret
        self.pos = None
        self.score = float(self.bankroll)
        self.last_delta = pnl
        self.delta_flash_t = 1.8
        self._record_trade(pos, clean_pct, tag)
        s_ch = "L" if pos["side"] > 0 else "S"
        if pnl >= 0:
            self.border_flash = 0.28
            self.border_flash_col = 226 if tag == "TP" else 82
            self.last_msg = f"{tag} {s_ch} {pos['lev']}x: +{pnl} CR ({clean_pct:+.0f}% ROE)!"
            self.last_msg_rgb = self.theme["gold"] if tag == "TP" else self.theme["good"]
            self._sparks(self._live_cx, self._live_cy, 18, self.theme["good"], self.theme["gold"])
            self._push_log(f"{tag} {s_ch} {pos['lev']}x +{pnl} CR ({clean_pct:+.0f}%)", self.last_msg_rgb)
            self.sfx.play("win" if pnl >= 80 else "coin")
        else:
            self.border_flash = 0.18
            self.border_flash_col = 208
            self.last_msg = f"{tag} {s_ch} {pos['lev']}x: {pnl} CR ({clean_pct:+.0f}% ROE)"
            self.last_msg_rgb = self.theme["warn"]
            self._push_log(f"{tag} {s_ch} {pos['lev']}x {pnl} CR ({clean_pct:+.0f}%)", self.theme["warn"])
            self.sfx.play("deflect" if tag == "SL" else "select")
        self.best = max(self.best, int(self.bankroll))

    def on_key(self, action):
        self.ever_played = True
        self.last_input_t = time.monotonic()

        if self.show_help:
            if action in ("help", "esc", "space", "enter"):
                self.show_help = False
                self.sfx.play("select")
            return

        if action == "help":
            self.show_help = True
            self.sfx.play("select")
            return
        if action == "restart":
            self._reset_session(silent=False)
            return

        if action == "left":
            if self.lev_idx > 0:
                self.lev_idx -= 1
                lv = _LEVERAGES[self.lev_idx]
                self.last_msg = f"NEXT ORDER LEVERAGE: {lv}x"
                self.last_msg_rgb = self.theme["gold"]
                self._push_log(f"LEVERAGE -> {lv}x", self.theme["gold"])
                self.sfx.play("select")
        elif action == "right":
            if self.lev_idx < len(_LEVERAGES) - 1:
                self.lev_idx += 1
                lv = _LEVERAGES[self.lev_idx]
                self.last_msg = f"NEXT ORDER LEVERAGE: {lv}x"
                self.last_msg_rgb = self.theme["gold"]
                self._push_log(f"LEVERAGE -> {lv}x", self.theme["gold"])
                self.sfx.play("select")
        elif action in ("1", "2", "3", "4"):
            ni = int(action) - 1
            if ni != self.margin_idx:
                self.margin_idx = ni
                _, mlbl = _MARGIN_MODES[ni]
                self.last_msg = f"ORDER MARGIN SET: {mlbl} ({self._active_margin_amount()} CR)"
                self.last_msg_rgb = self.theme["accent"]
                self._push_log(f"MARGIN -> {mlbl}", self.theme["accent"])
                self.sfx.play("select")
        elif action == "slow":
            self.tpsl_idx = (self.tpsl_idx + 1) % len(_TPSL_PRESETS)
            if self.pos is not None:
                self._apply_tpsl(self.pos)
            _, _, lbl = _TPSL_PRESETS[self.tpsl_idx]
            self.last_msg = f"TP/SL PROTECTION: {lbl}"
            self.last_msg_rgb = self.theme["gold"]
            self._push_log(f"TP/SL -> {lbl}", self.theme["gold"])
            self.sfx.play("select")
        elif action in ("up", "jump"):
            if self.pos is None:
                self._open_pos(1)
            elif self.pos["side"] < 0:
                self._close_pos(tag="CLOSE")
            else:
                self.last_msg = "ALREADY LONG · [Space] CLOSE · [z] FLIP SHORT"
                self.last_msg_rgb = self.theme["accent"]
        elif action == "down":
            if self.pos is None:
                self._open_pos(-1)
            elif self.pos["side"] > 0:
                self._close_pos(tag="CLOSE")
            else:
                self.last_msg = "ALREADY SHORT · [Space] CLOSE · [z] FLIP LONG"
                self.last_msg_rgb = self.theme["accent"]
        elif action in ("space", "enter"):
            # NEVER accidentally opens a LONG when flat!
            if self.pos is not None:
                self._close_pos(tag="CLOSE")
            else:
                self.last_msg = "FLAT — PRESS [↑] LONG OR [↓] SHORT TO ENTER!"
                self.last_msg_rgb = self.theme["accent"]
                self.sfx.play("select")
        elif action == "action":
            # Instant FLIP (reverse open position)!
            if self.pos is not None:
                new_side = -self.pos["side"]
                self._close_pos(tag="FLIP")
                self._open_pos(new_side)
            else:
                self.last_msg = "FLIP NEEDS OPEN POSITION · [↑] LONG OR [↓] SHORT"
                self.last_msg_rgb = self.theme["muted"]
                self.sfx.play("select")

    def _push_tape(self, px, is_buy, qty, is_whale=False):
        self.order_tape.insert(0, (px, is_buy, qty, is_whale))
        if len(self.order_tape) > 14:
            self.order_tape.pop()

    def _update_orderbook(self, dt):
        for i in range(_OB_DEPTH):
            self.asks[i] = max(0.12, min(0.80, self.asks[i] + random.uniform(-0.14, 0.14) * dt * 4.0))
            self.bids[i] = max(0.12, min(0.80, self.bids[i] + random.uniform(-0.14, 0.14) * dt * 4.0))

        if self.whale_dir == 0:
            self.whale_cd -= dt
            if self.whale_cd <= 0.0:
                if self.pos is not None and random.random() < 0.55:
                    self.whale_dir = -self.pos["side"]
                else:
                    self.whale_dir = random.choice((-1, 1))
                self.whale_charge = 0.08
        else:
            self.whale_charge += dt * 0.62
            # Index 0 and 1 are ALWAYS the 2 levels closest to the spread (100% synced with render!)
            if self.whale_dir < 0:
                self.asks[0] = min(1.0, 0.58 + 0.42 * self.whale_charge)
                self.asks[1] = min(1.0, 0.44 + 0.48 * self.whale_charge)
            else:
                self.bids[0] = min(1.0, 0.58 + 0.42 * self.whale_charge)
                self.bids[1] = min(1.0, 0.44 + 0.48 * self.whale_charge)
            if self.whale_charge >= 1.0:
                w_dir = self.whale_dir
                self.whale_dir = 0
                self.whale_charge = 0.0
                self.whale_cd = random.uniform(2.8, 5.2)
                self.whale_flash_t = 0.55
                imp = w_dir * random.uniform(0.0024, 0.0042)
                self.prev_price = self.price
                self.price, _ = self._next_price(self.price, impulse=imp)
                self.cur_candle[1] = max(self.cur_candle[1], self.price)
                self.cur_candle[2] = min(self.cur_candle[2], self.price)
                self.cur_candle[3] = self.price
                self.cur_candle[4] += random.uniform(55.0, 95.0)
                self.cur_candle[5] = True
                self.shake_t = max(self.shake_t, 0.28)
                self.shake_mag = max(self.shake_mag, 1.55)
                self._push_tape(self.price, w_dir > 0, round(random.uniform(62.0, 145.0), 1), is_whale=True)
                self._sparks(
                    self._live_cx,
                    self._live_cy,
                    18,
                    self.theme["good"] if w_dir > 0 else self.theme["bad"],
                    self.theme["gold"],
                )
                self.last_msg = "WHALE PUMP WICK! ▲▲" if w_dir > 0 else "WHALE STOP-HUNT DUMP! ▼▼"
                self.last_msg_rgb = self.theme["good"] if w_dir > 0 else self.theme["bad"]
                self._push_log(f"WHALE {'PUMP ▲▲' if w_dir > 0 else 'DUMP ▼▼'} @ {self.price:.2f}", self.last_msg_rgb)
                self.sfx.play("slash")

    def _check_position_triggers(self):
        if self.pos is None:
            return
        pos = self.pos
        liq = pos["liq"]
        hit_liq = (pos["side"] > 0 and self.price <= liq) or (pos["side"] < 0 and self.price >= liq)
        if hit_liq:
            self.pos = None
            self.last_delta = -pos["margin"]
            self.delta_flash_t = 2.0
            self._record_trade(pos, -100.0, "LIQ")
            self.hitstop_t = 0.055
            self.shake_t = 0.34
            self.shake_mag = 1.8
            self.border_flash = 0.38
            self.border_flash_col = 196
            self.crash_timer = 0.40
            self.last_msg = f"LIQUIDATED! -{pos['margin']} CR ({pos['lev']}x @ {self.price:.3f})"
            self.last_msg_rgb = self.theme["bad"]
            self._push_log(f"LIQ! -{pos['margin']} CR ({pos['lev']}x)", self.theme["bad"])
            self._sparks(self._live_cx, self._live_cy, 26, self.theme["gold"], self.theme["bad"])
            self.sfx.play("crash")
            return
        if pos["tp"] is not None:
            hit_tp = (pos["side"] > 0 and self.price >= pos["tp"]) or (pos["side"] < 0 and self.price <= pos["tp"])
            if hit_tp:
                self._close_pos(tag="TP")
                return
        if pos["sl"] is not None:
            hit_sl = (pos["side"] > 0 and self.price <= pos["sl"]) or (pos["side"] < 0 and self.price >= pos["sl"])
            if hit_sl:
                self._close_pos(tag="SL")
                return

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, dt))
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.whale_flash_t = max(0.0, self.whale_flash_t - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.delta_flash_t = max(0.0, self.delta_flash_t - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0.0:
            self.shake_mag = 0.0

        # Particles ALWAYS animate even during hitstop!
        w, h = self.w, self.h
        self.particles = [
            [p[0] + p[2] * dt, p[1] + p[3] * dt, p[2], p[3], p[4], p[5] - dt, p[6], p[7], p[8]]
            for p in self.particles if p[5] - dt > 0 and 0 <= p[0] < w and 1 <= p[1] < h - 1
        ]

        if self.show_help:
            return
        if self.hitstop_t > 0.0:
            self.hitstop_t = max(0.0, self.hitstop_t - dt)
            return

        self._update_orderbook(dt)
        self._check_position_triggers()

        self.tick_t += dt
        if self.tick_t >= 0.08:
            self.tick_t = 0.0
            self.prev_price = self.price
            self.price, jumped = self._next_price(self.price)
            self.cur_candle[1] = max(self.cur_candle[1], self.price)
            self.cur_candle[2] = min(self.cur_candle[2], self.price)
            self.cur_candle[3] = self.price
            qty = round(random.uniform(0.9, 14.0) + (32.0 if jumped else 0.0), 1)
            self.cur_candle[4] += qty
            self._push_tape(self.price, self.price >= self.prev_price, qty, is_whale=jumped)
            if jumped:
                self.cur_candle[5] = True
                self.shake_t = max(self.shake_t, 0.14)
                self.shake_mag = max(self.shake_mag, 0.85)
            self._check_position_triggers()

        self.candle_t += dt
        if self.candle_t >= 0.45:
            self.candle_t = 0.0
            self.candles.append(list(self.cur_candle))
            cap = max(160, (self._lay.get("chart_w", 80) // 2) + 24)
            if len(self.candles) > cap:
                del self.candles[: len(self.candles) - cap]
            self.cur_candle = [self.price, self.price, self.price, self.price, 8.0, False]

    def render(self, use_color):
        w, h = self.w, self.h
        th = self.theme
        lay = self._lay
        wide = lay["wide"]
        show_axis = lay["show_axis"]
        show_ob = lay["show_ob"]
        chart_l = lay["chart_l"]
        chart_r = lay["chart_r"]
        chart_w = lay["chart_w"]
        axis_x = lay["axis_x"]
        axis_w = lay["axis_w"]
        ob_x = lay["ob_x"]
        ob_w = lay["ob_w"]
        px0 = lay["px0"]
        panel_w = lay["panel_w"]
        vol_rows = lay["vol_rows"]
        div_row = lay["div_row"]
        candle_rows = lay["candle_rows"]

        ch_grid = [row[:] for row in self._bg_ch]
        fg_grid = [row[:] for row in self._bg_fg]
        bg_grid = [row[:] for row in self._bg_bg]

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0
        sh_y = int(round(random.uniform(-0.4 * self.shake_mag, 0.4 * self.shake_mag))) if self.shake_t > 0 else 0

        def put(r, c, ch, fg, bg=None, shake=False):
            if shake:
                r += sh_y
                c += sh_x
            if 0 <= r < h and 0 <= c < w:
                ch_grid[r][c] = ch
                fg_grid[r][c] = fg
                if bg is not None:
                    bg_grid[r][c] = bg

        def put_str(r, c, txt, fg, bg=None, max_x=None):
            if r < 0 or r >= h:
                return
            lim = w if max_x is None else min(w, max_x)
            rc = ch_grid[r]
            rf = fg_grid[r]
            rb = bg_grid[r]
            for i, ch in enumerate(txt):
                cc = c + i
                if cc >= lim:
                    break
                if cc >= 0:
                    rc[cc] = ch
                    rf[cc] = fg
                    if bg is not None:
                        rb[cc] = bg

        def draw_box(r0, c0, bw, bh, title, b_fg, f_bg, title_fg=None):
            if bw < 3 or bh < 2:
                return
            r1 = min(h - 1, r0 + bh - 1)
            c1 = min(w - 1, c0 + bw - 1)
            for rr in range(max(0, r0), r1 + 1):
                rc = ch_grid[rr]
                rf = fg_grid[rr]
                rb = bg_grid[rr]
                if rr == r0 or rr == r1:
                    for cc in range(max(0, c0), c1 + 1):
                        rc[cc] = "─"
                        rf[cc] = b_fg
                        rb[cc] = f_bg
                else:
                    for cc in range(max(0, c0), c1 + 1):
                        rc[cc] = "│" if (cc == c0 or cc == c1) else " "
                        rf[cc] = b_fg
                        rb[cc] = f_bg
            put(r0, c0, "╭", b_fg, f_bg)
            put(r0, c1, "╮", b_fg, f_bg)
            put(r1, c0, "╰", b_fg, f_bg)
            put(r1, c1, "╯", b_fg, f_bg)
            if title and bw > 6:
                put_str(r0, c0 + 2, f" {title} "[: bw - 4], title_fg or b_fg, f_bg, max_x=c1)

        pulse = 0.5 + 0.5 * math.sin(self.t * 10.0)
        max_sub = candle_rows * 2 - 1

        # Right-anchored full-width candle slice!
        max_candles = max(10, chart_w // 2)
        visible = (self.candles + [self.cur_candle])[-max_candles:]
        start_x = chart_r - len(visible) * 2
        if start_x < chart_l:
            start_x = chart_l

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
        inv_span = 1.0 / max(0.0005, p_top - p_bot)

        def p_to_sub(val):
            frac = (p_top - val) * inv_span
            return max(0, min(max_sub, int(round(frac * max_sub))))

        # Horizontal faint grid & RIGHT-SIDE PRICE AXIS (adjacent to live candle!)
        grid_col = _lerp(th["bg"], th["border"], 0.45)
        n_t = 7 if candle_rows >= 26 else (5 if candle_rows >= 14 else 3)
        for ti in range(n_t):
            rr = 1 + int(round(ti * (candle_rows - 1) / max(1, n_t - 1)))
            frac = (rr - 1) / max(1.0, float(candle_rows - 1))
            pv = p_top - frac * (p_top - p_bot)
            for cc in range(chart_l, chart_r, 4):
                ch_grid[rr][cc] = "·"
                fg_grid[rr][cc] = grid_col
            if show_axis:
                put(rr, axis_x, "├", th["border"])
                put_str(rr, axis_x + 1, f"{pv:7.3f}", th["muted"], max_x=axis_x + axis_w)
        if show_axis:
            for r in range(1, div_row):
                if ch_grid[r][axis_x] == " ":
                    put(r, axis_x, "│", th["border"])

        # Live horizontal price dotted line!
        live_r = 1 + p_to_sub(self.price) // 2
        self._live_cx = float(min(chart_r - 2, start_x + (len(visible) - 1) * 2))
        self._live_cy = float(live_r)
        is_up = self.price >= self.prev_price
        live_c = th["good"] if is_up else th["bad"]
        live_dot_c = _lerp(th["bg"], live_c, 0.45)
        for cc in range(chart_l, chart_r, 3):
            ch_grid[live_r][cc] = "·"
            fg_grid[live_r][cc] = live_dot_c

        # Position Guide Lines (under candlesticks): TP, SL, ENTRY, LIQ!
        badges = []
        if self.pos:
            er = 1 + p_to_sub(self.pos["entry"]) // 2
            lr = 1 + p_to_sub(self.pos["liq"]) // 2
            dist_liq = abs(self.price - self.pos["liq"]) / max(0.001, abs(self.pos["entry"] - self.pos["liq"]))
            danger = dist_liq < 0.38
            liq_col = _lerp((175, 36, 58), th["bad"], (0.5 + 0.5 * pulse) if danger else 0.35 * pulse)

            if self.pos["tp"] is not None:
                tpr = 1 + p_to_sub(self.pos["tp"]) // 2
                for c in range(chart_l, chart_r, 2):
                    ch_grid[tpr][c] = "╌"
                    fg_grid[tpr][c] = _lerp(th["bg"], th["gold"], 0.72)
                badges.append((tpr, " TP ", (16, 14, 18), th["gold"]))
            if self.pos["sl"] is not None:
                slr = 1 + p_to_sub(self.pos["sl"]) // 2
                for c in range(chart_l, chart_r, 2):
                    ch_grid[slr][c] = "╌"
                    fg_grid[slr][c] = _lerp(th["bg"], th["warn"], 0.72)
                badges.append((slr, " SL ", (16, 14, 18), th["warn"]))
            for c in range(chart_l, chart_r):
                if (c - chart_l) % 2 == 0:
                    ch_grid[er][c] = "─"
                    fg_grid[er][c] = _lerp(th["bg"], th["good"], 0.72)
                    ch_grid[lr][c] = "━" if (danger and c % 4 == 0) else "╌"
                    fg_grid[lr][c] = liq_col
            badges.append((er, " ENTRY ", (14, 18, 16), th["good"]))
            badges.append((lr, " LIQ! ", (255, 245, 220) if danger else (255, 240, 240), th["bad"] if danger else (120, 22, 38)))

        # TrueColor Half-Block OHLC Candlesticks + Synced Volume Histogram!
        max_vol = max(1.0, max(c[4] for c in visible))
        bull_body = th["good"]
        bear_body = th["bad"]
        bull_wick = _lerp(th["bg"], bull_body, 0.65)
        bear_wick = _lerp(th["bg"], bear_body, 0.65)
        whale_col = th["gold"]
        for idx, (o, hi, lo, cl, vol, is_w) in enumerate(visible):
            col_x = start_x + idx * 2
            if col_x >= chart_r:
                break
            bull = cl >= o
            body_rgb = bull_body if bull else bear_body
            wick_rgb = whale_col if is_w else (bull_wick if bull else bear_wick)
            h_hi = p_to_sub(hi)
            h_lo = p_to_sub(lo)
            b_top = p_to_sub(max(o, cl))
            b_bot = p_to_sub(min(o, cl))
            r_start = max(0, h_hi // 2)
            r_end = min(candle_rows - 1, h_lo // 2)
            for r in range(r_start, r_end + 1):
                top_sub = r * 2
                bot_sub = r * 2 + 1
                in_b_top = b_top <= top_sub <= b_bot
                in_b_bot = b_top <= bot_sub <= b_bot
                if in_b_top and in_b_bot:
                    put(1 + r, col_x, "█", body_rgb, shake=True)
                elif in_b_top:
                    put(1 + r, col_x, "▀", body_rgb, shake=True)
                elif in_b_bot:
                    put(1 + r, col_x, "▄", body_rgb, shake=True)
                else:
                    put(1 + r, col_x, "│", wick_rgb, shake=True)

            if vol_rows > 0:
                v_levels = min(1.0, vol / max_vol) * (vol_rows * 8)
                v_col = whale_col if is_w else (bull_wick if bull else bear_wick)
                for vr in range(vol_rows):
                    row_y = div_row + 1 + (vol_rows - 1 - vr)
                    rem = v_levels - vr * 8
                    if rem >= 8:
                        g = "█"
                    elif rem > 0.35:
                        g = _VOL_GLYPHS[max(1, min(8, int(round(rem))))]
                    else:
                        continue
                    if 0 <= row_y < h - 1 and chart_l <= col_x < chart_r:
                        ch_grid[row_y][col_x] = g
                        fg_grid[row_y][col_x] = v_col

        # Anti-collision badge placement (SL is NEVER overwritten by ENTRY or LIQ!)
        row_cursor = {}
        for br, btxt, bfg, bbg in badges:
            bx = row_cursor.get(br, chart_l)
            if bx + len(btxt) >= chart_r:
                # Try shifting 1 row up or down if row is crowded
                alt = br - 1 if br > 1 else br + 1
                bx = row_cursor.get(alt, chart_l)
                br = alt
            put_str(br, bx, btxt, bfg, bbg, max_x=chart_r)
            row_cursor[br] = bx + len(btxt) + 1

        # Highlighted Right-Axis Live Price Badge!
        if show_axis:
            put_str(live_r, axis_x, f"◄{self.price:7.3f}"[:axis_w], (14, 14, 18), live_c, max_x=axis_x + axis_w)

        # --- REAL MULTI-LEVEL ORDERBOOK DEPTH & HONEST WHALE WALL ---
        if show_ob:
            ob_hdr = "WHALE WALL!" if self.whale_dir != 0 else ("ORDERBOOK DEPTH" if ob_w >= 15 else "ASK/BID")
            ob_hc = th["gold"] if self.whale_dir != 0 else th["accent"]
            put_str(1, ob_x, ob_hdr[:ob_w], ob_hc, th["bg2"], max_x=ob_x + ob_w)
            ob_body_rows = max(4, (h - 2) - 2)
            half_ob = min(_OB_DEPTH, (ob_body_rows - 1) // 2)
            show_px = (ob_w >= 14)
            bar_max = (ob_w - 7) if show_px else (ob_w - 1)
            ask_sum = 0.0
            bid_sum = 0.0

            # ASKS (top to spread: dist = half_ob - 1 down to 0, so dist 0 & 1 are closest to spread!)
            for i in range(half_ob):
                dist = half_ob - 1 - i
                lvl = self.asks[dist]
                ask_sum += lvl
                is_wall = (self.whale_dir < 0 and dist < 2)
                bw = max(1, int(round(lvl * bar_max)))
                col = _lerp(th["bad"], th["gold"], pulse) if is_wall else _lerp(th["bg2"], th["bad"], 0.78)
                bar_s = ("█" * bw) + ("!" if is_wall and bw < bar_max else "")
                if show_px:
                    px_l = self.price + (dist + 1) * 0.04
                    put_str(2 + i, ob_x, f"{px_l:6.2f} ", th["gold"] if is_wall else th["muted"], th["bg2"], max_x=ob_x + ob_w)
                    put_str(2 + i, ob_x + 7, bar_s, col, th["bg2"], max_x=ob_x + ob_w)
                else:
                    put_str(2 + i, ob_x, bar_s, col, th["bg2"], max_x=ob_x + ob_w)

            # SPREAD LINE
            spr_r = 2 + half_ob
            spr_txt = f"─ SPR 0.04 ─".center(ob_w, "─") if show_px else ("─" * ob_w)
            put_str(spr_r, ob_x, spr_txt[:ob_w], th["accent"] if self.whale_dir == 0 else th["gold"], th["panel"], max_x=ob_x + ob_w)

            # BIDS (spread downward: dist = 0 up to bid_rows - 1)
            bid_rows = min(_OB_DEPTH, max(1, ob_body_rows - half_ob - 1))
            for i in range(bid_rows):
                lvl = self.bids[i]
                bid_sum += lvl
                is_wall = (self.whale_dir > 0 and i < 2)
                bw = max(1, int(round(lvl * bar_max)))
                col = _lerp(th["good"], th["gold"], pulse) if is_wall else _lerp(th["bg2"], th["good"], 0.78)
                bar_s = ("█" * bw) + ("!" if is_wall and bw < bar_max else "")
                if show_px:
                    px_l = self.price - (i + 1) * 0.04
                    put_str(spr_r + 1 + i, ob_x, f"{px_l:6.2f} ", th["gold"] if is_wall else th["muted"], th["bg2"], max_x=ob_x + ob_w)
                    put_str(spr_r + 1 + i, ob_x + 7, bar_s, col, th["bg2"], max_x=ob_x + ob_w)
                else:
                    put_str(spr_r + 1 + i, ob_x, bar_s, col, th["bg2"], max_x=ob_x + ob_w)

            # Orderbook Imbalance Footer
            tot_ab = max(0.01, ask_sum + bid_sum)
            bid_pct = int(round((bid_sum / tot_ab) * 100))
            if bid_pct >= 50:
                imb_s = f"IMB {bid_pct:2d}% BID ▲" if show_px else f"B{bid_pct:2d}%▲"
                imb_c = th["good"]
            else:
                imb_s = f"IMB {100 - bid_pct:2d}% ASK ▼" if show_px else f"A{100 - bid_pct:2d}%▼"
                imb_c = th["bad"]
            put_str(h - 2, ob_x, imb_s[:ob_w], imb_c, th["bg2"], max_x=ob_x + ob_w)

        # --- RIGHT MIDNIGHT QUANT COMMAND DECK ---
        lev = _LEVERAGES[self.lev_idx]
        _, _, tpsl_lbl = _TPSL_PRESETS[self.tpsl_idx]
        m_amt = self._active_margin_amount()
        _, m_lbl = _MARGIN_MODES[self.margin_idx]
        deck_bg = _lerp(th["bg2"], th["panel"], 0.35)
        cur_r = 1

        if wide and h >= 22:
            # 1. LIVE x1000 PnL & LIQ DANGER GAUGE BOX
            g_h = 9
            if self.pos:
                pnl, roe = self._unrealized_pnl()
                side_s = "LONG" if self.pos["side"] > 0 else "SHORT"
                side_c = th["good"] if self.pos["side"] > 0 else th["bad"]
                pnl_c = th["good"] if pnl >= 0 else th["bad"]
                dist_liq_pct = max(0.0, (abs(self.price - self.pos["liq"]) / max(0.001, abs(self.pos["entry"] - self.pos["liq"]))) * 100.0)
                draw_box(cur_r, px0, panel_w, g_h, f"LIVE {side_s} {self.pos['lev']}x", side_c, th["panel"], title_fg=side_c)
                put_str(cur_r + 1, px0 + 2, f"PNL: {pnl:+6d} CR   ROE: {roe:+6.1f}%"[: panel_w - 4], pnl_c, th["panel"])
                # Horizontal Gauge: [-100% LIQ ... 0% ... +200% TP]
                gw = max(10, panel_w - 6)
                zero_pos = gw // 3  # 1/3 for -100..0, 2/3 for 0..+200
                norm = max(-100.0, min(200.0, roe))
                mark_i = int(round((norm + 100.0) / 300.0 * (gw - 1)))
                for gi in range(gw):
                    if gi == zero_pos:
                        put(cur_r + 2, px0 + 3 + gi, "│", th["text"], th["bg2"])
                    elif norm < 0 and mark_i <= gi < zero_pos:
                        put(cur_r + 2, px0 + 3 + gi, "█", th["bad"], th["bg2"])
                    elif norm >= 0 and zero_pos < gi <= mark_i:
                        put(cur_r + 2, px0 + 3 + gi, "█", th["gold"] if roe >= 100 else th["good"], th["bg2"])
                    else:
                        put(cur_r + 2, px0 + 3 + gi, "░", th["border"], th["bg2"])
                put_str(cur_r + 3, px0 + 2, f"LIQ -100%".ljust(max(10, gw // 2)) + f"DIST: {dist_liq_pct:4.0f}%", th["bad"] if dist_liq_pct < 38 else th["muted"], th["panel"], max_x=w - 1)
                put_str(cur_r + 4, px0 + 2, f"ENTRY {self.pos['entry']:7.3f} · LIQ {self.pos['liq']:7.3f}"[: panel_w - 4], th["text"], th["panel"])
                put_str(cur_r + 5, px0 + 2, f"MARGIN {self.pos['margin']} CR · TP/SL {tpsl_lbl}"[: panel_w - 4], th["gold"] if self.pos["tp"] else th["muted"], th["panel"])
                nxt_s = f"NEXT ORDER: {lev}x · {m_lbl}" if lev != self.pos["lev"] else "[Space] CLOSE · [z] FLIP"
                put_str(cur_r + 6, px0 + 2, nxt_s[: panel_w - 4], th["accent"] if lev != self.pos["lev"] else th["muted"], th["panel"])
                put_str(cur_r + 7, px0 + 2, f"MARK  {self.price:7.3f} {'▲' if is_up else '▼'}"[: panel_w - 4], live_c, th["panel"])
            else:
                draw_box(cur_r, px0, panel_w, g_h, "ORDER TICKET (FLAT)", th["accent"], th["panel"], title_fg=th["accent"])
                put_str(cur_r + 1, px0 + 2, f"MARK: {self.price:7.3f} {'▲' if is_up else '▼'}"[: panel_w - 4], live_c, th["panel"])
                # Leverage chips
                put_str(cur_r + 2, px0 + 2, "LEV:", th["muted"], th["panel"])
                lx = px0 + 7
                for li, lv in enumerate(_LEVERAGES):
                    tok = f"[{lv}x]" if li == self.lev_idx else f" {lv}x"
                    if lx + len(tok) >= w - 1:
                        break
                    put_str(cur_r + 2, lx, tok, (14, 14, 20) if li == self.lev_idx else th["text"], th["gold"] if li == self.lev_idx else th["bg2"])
                    lx += len(tok) + 1
                # Margin chips
                put_str(cur_r + 3, px0 + 2, f"MARGIN [1-4]: {m_amt} CR ({m_lbl})"[: panel_w - 4], th["accent"], th["panel"])
                put_str(cur_r + 4, px0 + 2, f"TP/SL [c]: {tpsl_lbl}"[: panel_w - 4], th["gold"] if self.tpsl_idx > 0 else th["muted"], th["panel"])
                liq_d = (0.92 / lev) * 100.0
                put_str(cur_r + 5, px0 + 2, f"LIQ DIST: ±{liq_d:.3f}% MOVE"[: panel_w - 4], th["bad"], th["panel"])
                put_str(cur_r + 6, px0 + 2, "[↑] OPEN LONG  ·  [↓] OPEN SHORT"[: panel_w - 4], th["good"], th["panel"])
                put_str(cur_r + 7, px0 + 2, "[←→] LEVERAGE · [1-4] SIZE"[: panel_w - 4], th["muted"], th["panel"])
            cur_r += g_h

            # 2. WHALE RADAR BOX
            if cur_r + 4 < h - 1:
                wh_col = th["bad"] if self.whale_dir < 0 else (th["good"] if self.whale_dir > 0 else th["border"])
                draw_box(cur_r, px0, panel_w, 4, "WHALE RADAR", wh_col, th["bg2"], title_fg=th["gold"] if self.whale_dir != 0 else th["muted"])
                if self.whale_dir != 0:
                    w_lbl = "SELL WALL ▼▼" if self.whale_dir < 0 else "BUY WALL  ▲▲"
                    bw = max(6, panel_w - 22)
                    fill = int(round(self.whale_charge * bw))
                    wbar = "█" * fill + "░" * (bw - fill)
                    put_str(cur_r + 1, px0 + 2, f"{w_lbl} {int(self.whale_charge * 100):3d}%", th["bad"] if self.whale_dir < 0 else th["good"], th["bg2"], max_x=w - 1)
                    put_str(cur_r + 2, px0 + 2, f"[{wbar}] STOP-HUNT!"[: panel_w - 4], th["gold"], th["bg2"], max_x=w - 1)
                else:
                    put_str(cur_r + 1, px0 + 2, "CALM BOOK · NO WHALE WALL"[: panel_w - 4], th["muted"], th["bg2"])
                    put_str(cur_r + 2, px0 + 2, "Watch Orderbook for ▲/▼ spike!"[: panel_w - 4], th["muted"], th["bg2"])
                cur_r += 4

            # 3. LIVE ORDER TAPE (when vertical room allows)
            if h - 1 - cur_r >= 13:
                tape_h = min(9, (h - 1 - cur_r) // 2)
                draw_box(cur_r, px0, panel_w, tape_h, "LIVE ORDER TAPE", th["border"], th["bg2"], title_fg=th["accent"])
                for ti, (tpx, tbuy, tqty, twh) in enumerate(self.order_tape[: tape_h - 2]):
                    tside = "BUY " if tbuy else "SELL"
                    tcol = th["gold"] if twh else (th["good"] if tbuy else th["bad"])
                    tag = " WHL!" if twh else " BTC"
                    line = f"{tpx:7.3f} {tside} {tqty:5.1f}{tag}"
                    put_str(cur_r + 1 + ti, px0 + 2, line[: panel_w - 4], tcol, th["bg2"])
                cur_r += tape_h

            # 4. RECENT TRADES & PERSISTENT EVENT LOG
            rem_h = (h - 1) - cur_r
            if rem_h >= 4:
                wr = int(round((self.trades_won / max(1, self.trades_total)) * 100)) if self.trades_total else 0
                draw_box(cur_r, px0, panel_w, rem_h, f"LOG · WIN {wr}% · BEST +{self.best_roe:.0f}%", th["border"], th["panel"], title_fg=th["text"])
                for li, (lmsg, lcol) in enumerate(self.log_lines[: rem_h - 2]):
                    put_str(cur_r + 1 + li, px0 + 2, lmsg[: panel_w - 4], lcol, th["panel"])
        else:
            # COMPACT RIGHT PANEL (e.g. 80x20)
            dir_arr = "▲" if is_up else "▼"
            if self.pos:
                pnl, roe = self._unrealized_pnl()
                pnl_c = th["good"] if pnl >= 0 else th["bad"]
                side_s = f"{'LONG' if self.pos['side'] > 0 else 'SHORT'} {self.pos['lev']}x"
                items = [
                    (f"PX {self.price:7.3f} {dir_arr}", live_c),
                    (side_s, th["good"] if self.pos["side"] > 0 else th["bad"]),
                    (f"PNL {pnl:+5d} CR", pnl_c),
                    (f"ROE {roe:+5.1f}%", pnl_c),
                    (f"LIQ {self.pos['liq']:7.3f}", th["bad"]),
                    (f"TP/SL {tpsl_lbl}", th["gold"] if self.pos["tp"] else th["muted"]),
                ]
            else:
                items = [
                    (f"PX {self.price:7.3f} {dir_arr}", live_c),
                    (f"LEV {lev:4d}x [←→]", th["gold"]),
                    (f"SIZE {m_amt:4d} [1-4]", th["accent"]),
                    (f"TP/SL {tpsl_lbl}", th["gold"] if self.tpsl_idx > 0 else th["muted"]),
                    ("[↑] LONG [↓] SHRT", th["good"]),
                    ("[Space] CLOSE", th["muted"]),
                ]
            if self.whale_dir != 0:
                items.append((f"WHL {'▲▲' if self.whale_dir > 0 else '▼▼'} {int(self.whale_charge * 100)}%", th["gold"]))
            wr = int(round((self.trades_won / max(1, self.trades_total)) * 100)) if self.trades_total else 0
            items.append(("─" * max(4, panel_w - 2), th["border"]))
            items.append((f"WIN {wr:3d}% ({self.trades_won}/{self.trades_total})", th["good"] if wr >= 50 else th["warn"]))
            items.append((f"BEST +{self.best_roe:.0f}%", th["gold"]))
            for s_ch, t_lev, t_roe, t_tag in self.trade_log[: max(1, h - 13)]:
                t_col = th["good"] if t_roe > 0 else th["bad"]
                items.append((f"{s_ch} {t_lev:4d}x {t_roe:+4.0f}% {t_tag[:3]}", t_col))
            for pi, (ptxt, pcol) in enumerate(items):
                if 1 + pi < h - 1:
                    put_str(1 + pi, px0 + 1, ptxt[: max(1, panel_w - 2)], pcol, deck_bg)

        # Sparks (strictly inside chart!)
        for px, py, _, _, pch, ttl, mttl, rgb0, rgb1 in self.particles:
            pr = int(round(py))
            pc = int(round(px))
            if 1 <= pr < h - 1 and chart_l <= pc < chart_r:
                ch_grid[pr][pc] = pch
                fg_grid[pr][pc] = _lerp(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl))

        # --- ROW 0: TOP QUANT HUD ---
        sess_pct = ((self.price - self.open_session_px) / max(0.01, self.open_session_px)) * 100.0
        w_tag = f" │ WHALE {'BUY▲' if self.whale_dir > 0 else 'SELL▼'}!" if self.whale_dir != 0 else ""
        hdr_bg = _lerp(th["panel"], th["bad"], 0.35) if self.crash_timer > 0.0 else th["panel"]
        if self.crash_timer > 0.0:
            bg_grid[0] = [hdr_bg] * w
        pos_lev_tag = f"POS {self.pos['lev']}x / NEXT {lev}x" if (self.pos and self.pos["lev"] != lev) else f"LEV {lev}x"
        left_h = f" BTC-PERP ${self.price:.3f} {'▲' if is_up else '▼'} ({sess_pct:+.2f}%) │ {pos_lev_tag} │ MARGIN {m_amt} CR │ TP/SL {tpsl_lbl}{w_tag}"
        delta_s = f" ({'+' if self.last_delta > 0 else ''}{self.last_delta})" if (self.delta_flash_t > 0 and self.last_delta != 0) else ""
        right_h = f" BANK {self.bankroll} CR{delta_s} │ PEAK {self.best} "
        rhx = max(2, w - len(right_h))
        put_str(0, 0, left_h, th["gold"] if self.whale_dir != 0 else th["accent"], hdr_bg, max_x=rhx - 1)
        rc_hud = th["good"] if (self.delta_flash_t > 0 and self.last_delta > 0) else (th["bad"] if (self.delta_flash_t > 0 and self.last_delta < 0) else th["gold"])
        put_str(0, rhx, right_h, rc_hud, hdr_bg)

        # --- ROW h-1: LIVE EVENT TICKER & CONTROLS BAR (ALWAYS INSIDE h ROWS!) ---
        hint_r = " [↑] LONG [↓] SHORT [Space] CLOSE [z] FLIP [←→] LEV [1-4] SIZE [c] TP/SL [?] "
        msg_l = f" {self.last_msg}"
        if len(msg_l) + len(hint_r) < w:
            put_str(h - 1, 0, msg_l, self.last_msg_rgb, th["bg2"], max_x=w - len(hint_r))
            put_str(h - 1, w - len(hint_r), hint_r, th["muted"], th["bg2"])
        else:
            put_str(h - 1, 0, msg_l[:w], self.last_msg_rgb, th["bg2"])

        if self.show_help:
            self._render_help_overlay(ch_grid, fg_grid, bg_grid, draw_box, put_str)

        return _encode_rows(ch_grid, fg_grid, bg_grid, use_color)

    def _render_help_overlay(self, ch_grid, fg_grid, bg_grid, draw_box, put_str):
        w, h = self.w, self.h
        th = self.theme
        lines = [
            ("DEGEN TICK x1000 — MIDNIGHT QUANT PERP TERMINAL", th["gold"]),
            ("", th["text"]),
            ("HOW IT WORKS:", th["accent"]),
            ("  Trade hyper-volatile BTC-PERP at 100x / 250x / 500x / 1000x leverage!", th["text"]),
            ("  LIQ FORMULA: Liquidation hits at 0.92 / Leverage price move against you.", th["bad"]),
            ("    e.g. 500x = 0.184% move to LIQ · 1000x = 0.092% move to LIQ!", th["muted"]),
            ("  WHALE STOP-HUNT: Watch the Orderbook & Whale Radar for yellow !! walls:", th["gold"]),
            ("    SELL WALL (ASK !!) -> violent DUMP wick coming! SHORT or set SL!", th["bad"]),
            ("    BUY  WALL (BID !!) -> violent PUMP wick coming! LONG or front-run!", th["good"]),
            ("", th["text"]),
            ("CONTROLS:", th["accent"]),
            ("  [↑/w/k] Open LONG (or close SHORT)   [↓/s/j] Open SHORT (or close LONG)", th["good"]),
            ("  [Space/Enter] Close open position (safe when flat — never mis-opens!)", th["text"]),
            ("  [z/e/f] Instant FLIP (reverse pos)   [←/→] Leverage 100x..1000x", th["text"]),
            ("  [1-4] Margin 50/100/250/50% Bank     [c/x] TP/SL · [r] Reset · [?] Help", th["gold"]),
        ]
        mw = min(w - 4, 78)
        mh = min(h - 2, len(lines) + 4)
        r0 = max(1, (h - mh) // 2)
        c0 = max(2, (w - mw) // 2)
        draw_box(r0, c0, mw, mh, "QUANT TERMINAL LEGEND [?/Esc/Space to Close]", th["accent"], th["panel"], title_fg=th["gold"])
        for i, (txt, col) in enumerate(lines[: mh - 2]):
            put_str(r0 + 1 + i, c0 + 2, txt[: mw - 4], col, th["panel"])
