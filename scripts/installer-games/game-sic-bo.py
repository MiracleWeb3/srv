import hashlib
import hmac
import math
import random
import secrets
import time


def _clamp(v):
    return 0 if v < 0 else (255 if v > 255 else int(v))


def _rgb(c):
    return (_clamp(c[0]), _clamp(c[1]), _clamp(c[2]))


def _lerp_rgb(c1, c2, t):
    if t <= 0.0:
        return _rgb(c1)
    if t >= 1.0:
        return _rgb(c2)
    return (
        _clamp(c1[0] + (c2[0] - c1[0]) * t),
        _clamp(c1[1] + (c2[1] - c1[1]) * t),
        _clamp(c1[2] + (c2[2] - c1[2]) * t),
    )


def _scale_rgb(c, f):
    return (_clamp(c[0] * f), _clamp(c[1] * f), _clamp(c[2] * f))


DIE_9x5 = {
    1: ("╭───────╮", "│       │", "│   ●   │", "│       │", "╰───────╯"),
    2: ("╭───────╮", "│ ●     │", "│       │", "│     ● │", "╰───────╯"),
    3: ("╭───────╮", "│ ●     │", "│   ●   │", "│     ● │", "╰───────╯"),
    4: ("╭───────╮", "│ ●   ● │", "│       │", "│ ●   ● │", "╰───────╯"),
    5: ("╭───────╮", "│ ●   ● │", "│   ●   │", "│ ●   ● │", "╰───────╯"),
    6: ("╭───────╮", "│ ●   ● │", "│ ●   ● │", "│ ●   ● │", "╰───────╯"),
}

DIE_5x3 = {
    1: ("╭   ╮", "│ ● │", "╰   ╯"),
    2: ("╭●  ╮", "│   │", "╰  ●╯"),
    3: ("╭●  ╮", "│ ● │", "╰  ●╯"),
    4: ("╭● ●╮", "│   │", "╰● ●╯"),
    5: ("╭● ●╮", "│ ● │", "╰● ●╯"),
    6: ("╭● ●╮", "│● ●│", "╰● ●╯"),
}

BET_SIZES = (25, 50, 100, 250, 500)

# Authentic Macau Total payouts (profit multiplier) & exact House Edge
TOTAL_PAY = {
    4: (60, "15.28%"), 5: (30, "13.89%"), 6: (18, "12.04%"), 7: (12, "9.72%"),
    8: (8, "12.50%"), 9: (6, "18.98%"), 10: (6, "12.50%"), 11: (6, "12.50%"),
    12: (6, "18.98%"), 13: (8, "12.50%"), 14: (12, "9.72%"), 15: (18, "12.04%"),
    16: (30, "13.89%"), 17: (60, "15.28%"),
}

# 6-row authentic Imperial Sic Bo 2D Betting Grid
GRID_ROWS = (
    ("SMALL", "ANY_TRIPLE", "BIG"),
    ("T1", "T2", "T3", "T4", "T5", "T6"),
    ("S4", "S5", "S6", "S7", "S8", "S9", "S10"),
    ("S11", "S12", "S13", "S14", "S15", "S16", "S17"),
    ("D1", "D2", "D3", "D4", "D5", "D6"),
    ("ONE1", "ONE2", "ONE3", "ONE4", "ONE5", "ONE6"),
)

DEFAULT_THEME = {
    "key": "dragon",
    "name": "IMPERIAL DRAGON",
    "bg": (22, 8, 13),
    "bg2": (34, 12, 19),
    "panel": (42, 16, 22),
    "border": (176, 126, 56),
    "text": (248, 240, 226),
    "muted": (196, 158, 146),
    "accent": (248, 204, 82),
    "accent2": (112, 226, 222),
    "good": (106, 238, 152),
    "warn": (252, 194, 72),
    "bad": (246, 86, 102),
    "gold": (255, 224, 92),
}

_SENTINEL = object()


def _tile_meta(tid):
    """Return (short_lbl, full_lbl, pay_str, he_str, rule_note)."""
    if tid == "SMALL":
        return "SMALL 4-10", "SMALL (SUM 4-10)", "1:1", "2.78%", "LOSES ON ANY TRIPLE!"
    if tid == "BIG":
        return "BIG 11-17", "BIG (SUM 11-17)", "1:1", "2.78%", "LOSES ON ANY TRIPLE!"
    if tid == "ANY_TRIPLE":
        return "ANY TRIPLE", "ANY TRIPLE (111..666)", "30:1", "13.89%", "All 3 dice identical"
    if tid.startswith("T"):
        f = int(tid[1:])
        return f"{f}-{f}-{f}", f"TRIPLE {f}-{f}-{f}", "180:1", "16.20%", f"All 3 dice are {f}"
    if tid.startswith("S"):
        s = int(tid[1:])
        pm, he = TOTAL_PAY[s]
        return f"SUM {s}", f"TOTAL {s}", f"{pm}:1", he, f"Sum of 3 dice = {s}"
    if tid.startswith("D"):
        f = int(tid[1:])
        return f"DBL {f}-{f}", f"DOUBLE {f}-{f}", "10:1", "18.52%", f"At least two {f}s"
    if tid.startswith("ONE"):
        f = int(tid[3:])
        return f"DIE {f}", f"SINGLE DIE {f}", "1/2/3:1", "7.87%", f"Pays 1:1 / 2:1 / 3:1 per {f}"
    return tid, tid, "1:1", "2.78%", ""


def _tile_return(tid, wager, dice):
    """Return total payout returned (0 if lost)."""
    d1, d2, d3 = dice
    tot = d1 + d2 + d3
    is_trip = (d1 == d2 == d3)
    if tid == "SMALL":
        return wager * 2 if (4 <= tot <= 10 and not is_trip) else 0
    if tid == "BIG":
        return wager * 2 if (11 <= tot <= 17 and not is_trip) else 0
    if tid == "ANY_TRIPLE":
        return wager * 31 if is_trip else 0
    if tid.startswith("T"):
        f = int(tid[1:])
        return wager * 181 if (is_trip and d1 == f) else 0
    if tid.startswith("S"):
        s = int(tid[1:])
        if tot == s:
            pm, _ = TOTAL_PAY[s]
            return wager * (pm + 1)
        return 0
    if tid.startswith("D"):
        f = int(tid[1:])
        return wager * 11 if dice.count(f) >= 2 else 0
    if tid.startswith("ONE"):
        f = int(tid[3:])
        cnt = dice.count(f)
        return wager * (cnt + 1) if cnt > 0 else 0
    return 0


def _winning_tiles_for(dice):
    d1, d2, d3 = dice
    tot = d1 + d2 + d3
    is_trip = (d1 == d2 == d3)
    wz = set()
    if 4 <= tot <= 10 and not is_trip:
        wz.add("SMALL")
    if 11 <= tot <= 17 and not is_trip:
        wz.add("BIG")
    if is_trip:
        wz.add("ANY_TRIPLE")
        wz.add(f"T{d1}")
    if 4 <= tot <= 17:
        wz.add(f"S{tot}")
    for f in range(1, 7):
        cnt = dice.count(f)
        if cnt >= 2:
            wz.add(f"D{f}")
        if cnt >= 1:
            wz.add(f"ONE{f}")
    return wz


class Game:
    V2_KEYS = True
    TITLE = "IMPERIAL GOLDEN DRAGON SIC BO"
    CONTROLS = "[←→↑↓/WASD] Плитка · [Enter] Фишка · [Space] Трясти/Стоп · [1-5] Номинал · [c] Сброс/Rebet · [r] Рестарт · [?]"

    def __init__(self, width, height, sfx):
        self.w = width
        self.h = height
        self.sfx = sfx

        self.theme = dict(DEFAULT_THEME)
        self._ansi_cache = {}
        self._bg_ch = []
        self._bg_fg = []
        self._bg_bg = []

        self.server_seed = secrets.token_hex(16)
        self.nonce = 0
        self.commit_short = hashlib.sha256(self.server_seed.encode()).hexdigest()[:6]

        self.bankroll = 1000
        self.best = 1000
        self.score = 1000.0
        self.size_idx = 2  # 100 CR
        self.rebuy_count = 0

        # Interactive 2D cursor on velvet grid (starts on SMALL)
        self.cur_row = 0
        self.cur_col = 0
        self.bets = {}
        self.last_bets = {}

        self.dice = [3, 4, 5]
        self.disp_dice = [3, 4, 5]
        self.rolling = False
        self.roll_t = 0.0
        self.roll_dur = 0.90
        self.locked = [True, True, True]
        self.has_rolled = False
        self.winning_zones = set()
        self.won_user_zones = set()

        # Clean empty history (no fake double-triple start!)
        self.history = []
        self.rolls_done = 0
        self.delta_val = 0
        self.delta_t = 0.0

        self.banner = "IMPERIAL SHAKER READY · [←→↑↓] TILE · [Enter] STACK CHIP · [Space] SHAKE!"
        self.banner_rgb = self.theme["gold"]

        self.log_lines = []
        self.show_help = False
        self.ever_played = False
        self.auto_mode = False
        self.last_input_t = 0.0
        self.border_flash = 0.0
        self.border_flash_col = 220
        self.crashed_after_done = False
        self.crash_timer = 0.0

        self.t = 0.0
        self.shake_t = 0.0
        self.shake_mag = 0.0
        self.particles = []

        self._rebuild_bg()
        self._log(f"Dragon Table open · PF#{self.commit_short} · 1000 CR", self.c_gold)
        self._log("Rule: Any Triple beats SMALL & BIG!", self.c_warn)

    def _log(self, msg, rgb=None):
        col = _rgb(rgb) if rgb is not None else self.c_text
        self.log_lines.append((msg, col))
        if len(self.log_lines) > 16:
            self.log_lines = self.log_lines[-16:]

    def _flash_delta(self, amount):
        if amount != 0:
            self.delta_val = amount
            self.delta_t = 2.4

    def _cur_tid(self):
        row = GRID_ROWS[self.cur_row]
        return row[min(self.cur_col, len(row) - 1)]

    def _total_wager(self):
        return sum(self.bets.values())

    def _update_colors(self):
        th = self.theme
        self.c_bg = _rgb(th["bg"])
        self.c_bg2 = _rgb(th["bg2"])
        self.c_panel = _rgb(th["panel"])
        self.c_border = _rgb(th["border"])
        self.c_velvet = _lerp_rgb(th["bg"], (42, 10, 18), 0.36)
        self.c_velvet_hi = _lerp_rgb(th["bg2"], (58, 16, 24), 0.36)
        self.c_frame = _lerp_rgb(th["gold"], (228, 178, 68), 0.45)
        self.c_frame_bg = _lerp_rgb(th["bg"], (48, 22, 14), 0.40)
        self.c_text = _rgb(th["text"])
        self.c_muted = _rgb(th["muted"])
        self.c_accent = _rgb(th["accent"])
        self.c_accent2 = _rgb(th["accent2"])
        self.c_good = _rgb(th["good"])
        self.c_warn = _rgb(th["warn"])
        self.c_bad = _rgb(th["bad"])
        self.c_gold = _rgb(th["gold"])

    def set_theme(self, theme):
        merged = dict(DEFAULT_THEME)
        if isinstance(theme, dict):
            for k, v in theme.items():
                if isinstance(v, (tuple, list)) and len(v) == 3:
                    merged[k] = _rgb(v)
                else:
                    merged[k] = v
        self.theme = merged
        self._ansi_cache.clear()
        self._rebuild_bg()

    def resize(self, width, height):
        self.w = max(40, int(width))
        self.h = max(14, int(height))
        self.particles = [
            p for p in self.particles if 0 <= p[0] < self.w and 1 <= p[1] < self.h - 1
        ]
        self._rebuild_bg()

    def _layout_metrics(self):
        w, h = self.w, self.h
        wide = w >= 110
        hud_w = max(32, min(44, int(w * 0.28))) if wide else 0
        stage_w = (w - hud_w) if wide else w
        return wide, stage_w, hud_w

    def _rebuild_bg(self):
        self._update_colors()
        w, h = self.w, self.h
        wide, stage_w, hud_w = self._layout_metrics()

        bg_ch = [[" "] * w for _ in range(h)]
        bg_fg = [[self.c_muted] * w for _ in range(h)]
        bg_bg = [[self.c_bg] * w for _ in range(h)]

        for c in range(w):
            bg_bg[0][c] = self.c_panel
            bg_bg[h - 1][c] = self.c_panel

        # Ornate crimson velvet stage with imperial golden dragon border
        tx0, ty0 = 1, 1
        tx1, ty1 = stage_w - 2, h - 2
        for r in range(ty0, ty1 + 1):
            rb, rc, rf = bg_bg[r], bg_ch[r], bg_fg[r]
            vbg = self.c_velvet if (r % 2 == 0) else self.c_velvet_hi
            for c in range(tx0, tx1 + 1):
                if r == ty0 or r == ty1 or c == tx0 or c == tx1:
                    rb[c] = self.c_frame_bg
                    rf[c] = self.c_frame
                    if r == ty0 and c == tx0:
                        rc[c] = "╔"
                    elif r == ty0 and c == tx1:
                        rc[c] = "╗"
                    elif r == ty1 and c == tx0:
                        rc[c] = "╚"
                    elif r == ty1 and c == tx1:
                        rc[c] = "╝"
                    elif r == ty0 or r == ty1:
                        rc[c] = "═"
                    else:
                        rc[c] = "║"
                else:
                    rb[c] = vbg

        title = "══◈ IMPERIAL GOLDEN DRAGON SIC BO ◈══"
        tx = max(3, (tx0 + tx1) // 2 - len(title) // 2)
        for i, ch in enumerate(title):
            if tx + i < tx1 - 1:
                bg_ch[ty0][tx + i] = ch
                bg_fg[ty0][tx + i] = self.c_gold

        # Corner filigree motifs
        if tx1 - tx0 > 30 and ty1 - ty0 > 12:
            for cr, cc in ((ty0 + 1, tx0 + 2), (ty0 + 1, tx1 - 2), (ty1 - 1, tx0 + 2), (ty1 - 1, tx1 - 2)):
                bg_ch[cr][cc] = "◈"
                bg_fg[cr][cc] = self.c_gold

        if wide and hud_w >= 26:
            px0, px1 = stage_w, w - 1
            for r in range(1, h - 1):
                for c in range(px0, px1 + 1):
                    bg_bg[r][c] = self.c_bg2
                bg_ch[r][px0], bg_fg[r][px0] = "│", self.c_border
                bg_ch[r][px1], bg_fg[r][px1] = "│", self.c_border
            for c in range(px0 + 1, px1):
                bg_ch[1][c], bg_fg[1][c] = "─", self.c_border
                bg_ch[h - 2][c], bg_fg[h - 2][c] = "─", self.c_border
            bg_ch[1][px0], bg_fg[1][px0] = "╭", self.c_border
            bg_ch[1][px1], bg_fg[1][px1] = "╮", self.c_border
            bg_ch[h - 2][px0], bg_fg[h - 2][px0] = "╰", self.c_border
            bg_ch[h - 2][px1], bg_fg[h - 2][px1] = "╯", self.c_border

        self._bg_ch = bg_ch
        self._bg_fg = bg_fg
        self._bg_bg = bg_bg

    def _pf_roll_3(self):
        self.nonce += 1
        out = []
        limit = (1 << 32) - ((1 << 32) % 6)
        for idx in range(3):
            cur = 0
            while True:
                msg = f"dragon-sicbo:{self.nonce}:{idx}:{cur}".encode()
                dig = hmac.new(self.server_seed.encode(), msg, hashlib.sha256).digest()
                v = int.from_bytes(dig[:4], "big")
                if v < limit:
                    out.append((v % 6) + 1)
                    break
                cur += 1
        return out

    def _sparks_dome(self, count, rgb0, rgb1):
        _, stage_w, _ = self._layout_metrics()
        cx = stage_w * 0.5
        cy = 6.0 if self.h >= 24 else 4.0
        for _ in range(count):
            ang = random.uniform(-math.pi, 0.2)
            ttl = random.uniform(0.24, 0.54)
            self.particles.append([
                cx + math.cos(ang) * random.uniform(16.0, 26.0),
                max(2.5, cy + math.sin(ang) * random.uniform(1.5, 4.0)),
                math.cos(ang) * random.uniform(6.0, 14.0),
                math.sin(ang) * random.uniform(2.0, 5.0),
                random.choice(("✦", "✧", "★", "◈", "·")),
                ttl, ttl, _rgb(rgb0), _rgb(rgb1),
            ])

    def _ensure_bankroll(self):
        if self.bankroll < BET_SIZES[0] and not self.bets:
            self.rebuy_count += 1
            self.bankroll += 1000
            self._flash_delta(1000)
            self._log(f"IMPERIAL CREDIT #{self.rebuy_count}: +1000 CR", self.c_warn)
            self.banner = f"IMPERIAL HOUSE CREDIT #{self.rebuy_count}: +1000 CR ADDED!"
            self.banner_rgb = self.c_warn

    def _place_chip(self):
        self._ensure_bankroll()
        chip = min(BET_SIZES[self.size_idx], self.bankroll)
        if chip <= 0:
            self.banner = "NO CREDITS LEFT · [Space] SHAKE DOME OR [c] CLEAR"
            self.banner_rgb = self.c_warn
            self.sfx.play("deflect")
            return False
        tid = self._cur_tid()
        self.bankroll -= chip
        self.bets[tid] = self.bets.get(tid, 0) + chip
        _, flbl, pay, _, _ = _tile_meta(tid)
        self.banner = f"CHIP +{chip} ON {flbl} ({pay}) · TABLE WAGER {self._total_wager()} CR · [Space] SHAKE!"
        self.banner_rgb = self.c_accent2
        self.score = float(self.bankroll + self._total_wager())
        self.sfx.play("select")
        return True

    def _clear_or_rebet(self):
        if self.bets:
            refund = self._total_wager()
            self.bankroll += refund
            self.bets.clear()
            self.banner = f"CLEARED ALL TILES (+{refund} CR REFUNDED)"
            self.banner_rgb = self.c_accent2
            self._log(f"Cleared table (+{refund} CR)", self.c_muted)
            self.sfx.play("deflect")
        elif self.last_bets:
            self._ensure_bankroll()
            need = sum(self.last_bets.values())
            if self.bankroll >= need:
                self.bankroll -= need
                self.bets = dict(self.last_bets)
                self.banner = f"REBET {need} CR ({len(self.bets)} TILES) · [Space] SHAKE DOME!"
                self.banner_rgb = self.c_gold
                self._log(f"Rebet {need} CR on {len(self.bets)} tiles", self.c_accent)
                self.sfx.play("select")
            else:
                self.banner = f"NEED {need} CR TO REBET (BANK {self.bankroll})"
                self.banner_rgb = self.c_warn
                self.sfx.play("deflect")
        else:
            self.banner = "TABLE EMPTY · [Enter] PLACE CHIP ON CURSOR"
            self.banner_rgb = self.c_muted
            self.sfx.play("select")

    def _start_roll(self):
        if self.rolling:
            self._resolve_roll()
            return

        if not self.bets:
            if not self._place_chip():
                return

        self.last_bets = dict(self.bets)
        self.dice = self._pf_roll_3()
        self.rolling = True
        self.roll_t = 0.0
        self.roll_dur = 0.88
        self.locked = [False, False, False]
        self.winning_zones = set()
        self.won_user_zones = set()
        self.banner = f"SHAKING GLASS DOME... WAGER {self._total_wager()} CR · [Space] QUICK STOP"
        self.banner_rgb = self.c_gold
        self.sfx.play("jump")

    def _resolve_roll(self):
        self.rolling = False
        self.has_rolled = True
        self.locked = [True, True, True]
        self.disp_dice = list(self.dice)
        d1, d2, d3 = self.dice
        tot = d1 + d2 + d3
        is_trip = (d1 == d2 == d3)
        self.rolls_done += 1

        tag = "T" if is_trip else ("S" if tot <= 10 else "B")
        self.history.insert(0, ((d1, d2, d3), tag))
        if len(self.history) > 12:
            self.history.pop()

        self.winning_zones = _winning_tiles_for(self.dice)

        total_wager = self._total_wager()
        total_ret = 0
        hit_tags = []
        triple_killed_sb = False
        for tid, w_amt in self.bets.items():
            ret = _tile_return(tid, w_amt, self.dice)
            if ret > 0:
                total_ret += ret
                self.won_user_zones.add(tid)
                hit_tags.append(_tile_meta(tid)[0])
            elif is_trip and tid in ("SMALL", "BIG"):
                triple_killed_sb = True

        self.bets.clear()
        self.bankroll += total_ret
        self.best = max(self.best, int(self.bankroll))
        self.score = float(self.bankroll)
        net = total_ret - total_wager

        dice_s = f"{d1}-{d2}-{d3} (SUM {tot})"
        if net > 0:
            big = total_ret >= total_wager * 6 or is_trip
            hits_s = ", ".join(hit_tags[:3])
            self.banner = f"★ {dice_s} · HIT [{hits_s}]! NET +{net} CR (RET {total_ret}) ★"
            self.banner_rgb = self.c_gold if big else self.c_good
            self.border_flash = 0.42 if big else 0.24
            self.border_flash_col = 226 if big else 82
            self.shake_t = 0.22 if big else 0.10
            self.shake_mag = 1.4 if big else 0.6
            self._flash_delta(net)
            self._log(f"#{self.rolls_done} [{d1}{d2}{d3}={tot:2d}] {hits_s} +{net} CR", self.c_gold if big else self.c_good)
            self._sparks_dome(24 if big else 14, self.c_gold, self.c_good)
            self.sfx.play("win" if big else "coin")
        elif total_ret > 0:
            self.banner = f"{dice_s} · PARTIAL RET {total_ret}/{total_wager} (NET {net} CR)"
            self.banner_rgb = self.c_warn
            self._flash_delta(net)
            self._log(f"#{self.rolls_done} [{d1}{d2}{d3}={tot:2d}] partial {net} CR", self.c_warn)
            self.sfx.play("deflect")
        else:
            if triple_killed_sb:
                self.banner = f"TRIPLE {d1}-{d2}-{d3}! HOUSE RULE: TRIPLES BEAT SMALL & BIG (-{total_wager} CR)"
            else:
                kind = "TRIPLE!" if is_trip else ("SMALL" if tot <= 10 else "BIG")
                self.banner = f"ROLLED {d1}-{d2}-{d3} ({tot} {kind}) · -{total_wager} CR · [c] REBET"
            self.banner_rgb = self.c_bad
            self.border_flash = 0.20
            self.border_flash_col = 196
            self.crash_timer = 0.22
            if is_trip:
                self.shake_t = 0.22
                self.shake_mag = 1.1
            self._flash_delta(-total_wager)
            self._log(f"#{self.rolls_done} [{d1}{d2}{d3}={tot:2d} {tag}] -{total_wager} CR", self.c_bad)
            self.sfx.play("crash")

    def _move_cursor(self, dr, dc):
        if dr != 0:
            old_len = len(GRID_ROWS[self.cur_row])
            frac = self.cur_col / float(max(1, old_len - 1)) if old_len > 1 else 0.0
            self.cur_row = (self.cur_row + dr) % len(GRID_ROWS)
            new_len = len(GRID_ROWS[self.cur_row])
            if old_len == new_len:
                self.cur_col = min(self.cur_col, new_len - 1)
            else:
                self.cur_col = int(round(frac * (new_len - 1)))
        if dc != 0:
            rlen = len(GRID_ROWS[self.cur_row])
            self.cur_col = (self.cur_col + dc) % rlen
        tid = self._cur_tid()
        _, flbl, pay, he, note = _tile_meta(tid)
        staked = self.bets.get(tid, 0)
        st_s = f" · STAKED {staked}" if staked else ""
        self.banner = f"{flbl} ({pay} · HE {he}) — {note}{st_s}"
        self.banner_rgb = self.c_accent2
        self.sfx.play("select")

    def _reset_session(self):
        self.server_seed = secrets.token_hex(16)
        self.nonce = 0
        self.commit_short = hashlib.sha256(self.server_seed.encode()).hexdigest()[:6]
        self.bankroll = 1000
        self.best = 1000
        self.score = 1000.0
        self.rebuy_count = 0
        self.bets.clear()
        self.last_bets.clear()
        self.history.clear()
        self.rolls_done = 0
        self.rolling = False
        self.has_rolled = False
        self.winning_zones = set()
        self.won_user_zones = set()
        self.delta_val = 0
        self.delta_t = 0.0
        self.particles.clear()
        self.log_lines.clear()
        self.banner = "FRESH DRAGON SIC BO TABLE · [Enter] BET · [Space] SHAKE DOME!"
        self.banner_rgb = self.c_gold
        self._log(f"Fresh Dragon Table · PF#{self.commit_short} · 1000 CR", self.c_gold)

    def on_key(self, action):
        self.ever_played = True
        self.last_input_t = time.monotonic()

        if action == "help":
            self.show_help = not self.show_help
            self.sfx.play("select")
            return
        if self.show_help:
            if action in ("esc", "space", "enter"):
                self.show_help = False
                self.sfx.play("select")
            return

        if action == "restart":
            self.sfx.play("select")
            self._reset_session()
            return

        if action == "space":
            self._start_roll()
            return

        if self.rolling:
            if action in ("slow", "enter", "action"):
                self._resolve_roll()
            return

        if action in ("1", "2", "3", "4", "5"):
            self.size_idx = int(action) - 1
            self.banner = f"CHIP SIZE: {BET_SIZES[self.size_idx]} CR · [Enter] STACK ON TILE"
            self.banner_rgb = self.c_gold
            self.sfx.play("select")
        elif action == "left":
            self._move_cursor(0, -1)
        elif action == "right":
            self._move_cursor(0, 1)
        elif action in ("up", "jump"):
            self._move_cursor(-1, 0)
        elif action == "down":
            self._move_cursor(1, 0)
        elif action in ("enter", "action"):
            self._place_chip()
        elif action == "slow":
            self._clear_or_rebet()

    def step(self, dt, download_done=False):
        dt = min(0.05, max(0.0, dt))
        self.t += dt
        self.border_flash = max(0.0, self.border_flash - dt)
        self.crash_timer = max(0.0, self.crash_timer - dt)
        self.delta_t = max(0.0, self.delta_t - dt)
        self.shake_t = max(0.0, self.shake_t - dt)
        if self.shake_t == 0.0:
            self.shake_mag = 0.0

        if self.particles:
            nxt = []
            for p in self.particles:
                ttl = p[5] - dt
                if ttl > 0.0:
                    nx = p[0] + p[2] * dt
                    ny = p[1] + p[3] * dt
                    if 1.0 <= nx < self.w - 1 and 1.0 <= ny < self.h - 1:
                        p[0], p[1], p[5] = nx, ny, ttl
                        nxt.append(p)
            self.particles = nxt

        if self.rolling:
            prev_t = self.roll_t
            self.roll_t += dt
            u = self.roll_t / max(0.01, self.roll_dur)
            lock_pts = (0.48, 0.74, 1.00)
            tick_now = int(self.roll_t * 26.0)
            tick_prev = int(prev_t * 26.0)
            for i in range(3):
                if not self.locked[i]:
                    if u >= lock_pts[i]:
                        self.locked[i] = True
                        self.disp_dice[i] = self.dice[i]
                        if i < 2:
                            self.sfx.play("deflect")
                    elif tick_now != tick_prev:
                        self.disp_dice[i] = random.randint(1, 6)
            if u >= 1.0:
                self._resolve_roll()

    def render(self, use_color):
        w, h = self.w, self.h
        wide, stage_w, hud_w = self._layout_metrics()

        chars = [row[:] for row in self._bg_ch]
        fgs = [row[:] for row in self._bg_fg]
        bgs = [row[:] for row in self._bg_bg]

        sh_x = int(round(random.uniform(-self.shake_mag, self.shake_mag))) if self.shake_t > 0 else 0

        def put(r, c, ch, fg, bg=None, shake=False):
            if shake:
                c += sh_x
            if 0 <= r < h and 0 <= c < w:
                chars[r][c] = ch
                fgs[r][c] = fg
                if bg is not None:
                    bgs[r][c] = bg

        def put_str(r, c, txt, fg, bg=None, max_x=None):
            if r < 0 or r >= h:
                return
            lim = w if max_x is None else min(w, max_x)
            rc, rf, rb = chars[r], fgs[r], bgs[r]
            for i, ch in enumerate(txt):
                cc = c + i
                if cc < 0:
                    continue
                if cc >= lim:
                    break
                rc[cc] = ch
                rf[cc] = fg
                if bg is not None:
                    rb[cc] = bg

        def draw_box(r0, c0, bw, bh, title, b_fg, fill_bg):
            if bw < 3 or bh < 2:
                return
            r1 = min(h - 1, r0 + bh - 1)
            c1 = min(w - 1, c0 + bw - 1)
            for rr in range(max(0, r0 + 1), r1):
                rc, rf, rb = chars[rr], fgs[rr], bgs[rr]
                for cc in range(max(0, c0 + 1), c1):
                    rc[cc] = " "
                    rf[cc] = self.c_text
                    rb[cc] = fill_bg
                put(rr, c0, "│", b_fg, fill_bg)
                put(rr, c1, "│", b_fg, fill_bg)
            put_str(r0, c0, "╭" + "─" * max(0, c1 - c0 - 1) + "╮", b_fg, fill_bg)
            put_str(r1, c0, "╰" + "─" * max(0, c1 - c0 - 1) + "╯", b_fg, fill_bg)
            if title and bw > 6:
                t = f" {title} "[: bw - 4]
                put_str(r0, c0 + 2, t, b_fg, fill_bg)

        inner_l = 3
        inner_r = stage_w - 3
        inner_w = max(20, inner_r - inner_l)
        scx = inner_l + inner_w // 2
        is_trip_now = self.has_rolled and (not self.rolling) and (self.disp_dice[0] == self.disp_dice[1] == self.disp_dice[2])
        tot = sum(self.disp_dice)
        cur_tid = self._cur_tid()

        # --- TOP HEADER (Row 0) ---
        if w >= 100:
            lh = f" ◈ IMPERIAL GOLDEN DRAGON SIC BO · MACAU 3-DICE · PF#{self.commit_short} "
            rh = f" BANK {self.bankroll} CR · WAGER {self._total_wager()} CR · PEAK {self.best} CR · [?] "
        else:
            lh = f" ◈ DRAGON SIC BO · PF#{self.commit_short} "
            rh = f" BANK {self.bankroll} · BET {self._total_wager()} · [?] "
        put_str(0, 1, lh, self.c_gold, self.c_panel, max_x=w - 2)
        put_str(0, max(len(lh) + 1, w - len(rh) - 1), rh, self.c_accent, self.c_panel)

        # --- 1. ORNATE GLASS SHAKER DOME WITH 3 HUGE 9x5 3D PIPPED DICE ---
        use_big = (h >= 28 and inner_w >= 52)
        dw, dh = (9, 5) if use_big else (5, 3)
        dgap = 4 if use_big else 2
        art = DIE_9x5 if use_big else DIE_5x3

        dome_inner_w = 3 * dw + 2 * dgap + 6
        dome_w = min(inner_w - 4, dome_inner_w + 2)
        dome_c0 = max(inner_l + 1, scx - dome_w // 2)
        dome_r0 = 2
        dome_glass_bg = _lerp_rgb(self.c_velvet, (24, 34, 48), 0.42)
        dome_rim = self.c_gold if is_trip_now else self.c_accent2

        if use_big:
            # Arched glass dome crown (2 curved glass glint rows)
            crown_w = max(12, dome_w - 8)
            put_str(dome_r0, dome_c0 + 4, "╭" + "─" * (crown_w - 2) + "╮", dome_rim, dome_glass_bg)
            put_str(dome_r0, scx - 8, " ✦ GLASS DOME ✦ ", self.c_gold, dome_glass_bg)
            put_str(dome_r0 + 1, dome_c0 + 2, "╱" + " " * (dome_w - 6) + "╲", dome_rim, dome_glass_bg)
            # Subtle specular glass highlight slash
            put_str(dome_r0 + 1, dome_c0 + 5, "╱╱", (220, 246, 255), dome_glass_bg)
            body_r0 = dome_r0 + 2
            body_h = dh + 2
            for rr in range(body_r0, body_r0 + body_h):
                put(rr, dome_c0, "║", dome_rim, dome_glass_bg)
                put_str(rr, dome_c0 + 1, " " * (dome_w - 2), self.c_text, dome_glass_bg)
                put(rr, dome_c0 + dome_w - 1, "║", dome_rim, dome_glass_bg)
            # Golden Dragon Pedestal Base
            base_r = body_r0 + body_h
            put_str(base_r, dome_c0, "╠" + "═" * (dome_w - 2) + "╣", self.c_gold, self.c_frame_bg)
            if self.rolling:
                plaque = " ✦ SHAKING DOME... [ ? + ? + ? ] ✦ "
            elif self.has_rolled:
                kind = "★ TRIPLE! ★" if is_trip_now else ("SMALL 4-10" if tot <= 10 else "BIG 11-17")
                plaque = f" ◆ {self.disp_dice[0]} + {self.disp_dice[1]} + {self.disp_dice[2]} = {tot:2d}  ({kind}) ◆ "
            else:
                plaque = " ◆ PLACE CHIPS · [Space] SHAKE ◆ "
            put_str(base_r, max(dome_c0 + 2, scx - len(plaque) // 2), plaque[: dome_w - 4],
                    self.c_gold if is_trip_now else self.c_text, self.c_frame_bg)

            # Golden dragon wing ornaments flanking the glass dome on wide screens
            if dome_c0 - inner_l >= 14:
                wing_l = "═══◈ DRAGON ◈═══"
                wx_l = max(inner_l + 1, dome_c0 - len(wing_l) - 1)
                put_str(body_r0 + 2, wx_l, wing_l[: dome_c0 - wx_l - 1], self.c_frame)
                wx_r = dome_c0 + dome_w + 2
                put_str(body_r0 + 2, wx_r, wing_l[: max(0, inner_r - wx_r)], self.c_frame)
            dice_r = body_r0 + 1
            grid_top = base_r + (2 if h >= 38 else 1)
        else:
            # Compact dome for 80x20
            dome_h = dh + 2
            draw_box(dome_r0, dome_c0, dome_w, dome_h, "GLASS DOME", dome_rim, dome_glass_bg)
            dice_r = dome_r0 + 1
            if self.has_rolled and not self.rolling:
                kind = "TRIPLE!" if is_trip_now else ("SMALL" if tot <= 10 else "BIG")
                plaque = f" {self.disp_dice[0]}+{self.disp_dice[1]}+{self.disp_dice[2]}={tot:2d} ({kind}) "
                put_str(dome_r0 + dome_h - 1, max(dome_c0 + 2, scx - len(plaque) // 2),
                        plaque[: dome_w - 4], self.c_gold, dome_glass_bg)
            grid_top = dome_r0 + dome_h + 1

        # Draw 3 HUGE 3D pipped dice inside glass dome (red pips on 1 & 4, dark ink on others!)
        tot_dw = 3 * dw + 2 * dgap
        d_start_c = scx - tot_dw // 2
        die_side = (176, 162, 138)
        sh_bg = _scale_rgb(dome_glass_bg, 0.55)
        for i in range(3):
            val = self.disp_dice[i]
            bounce_r = 0
            if self.rolling and not self.locked[i]:
                bounce_r = -1 if int(self.t * (22.0 + i * 5.0)) % 2 == 0 else 0
            dc = d_start_c + i * (dw + dgap)
            dr = max(dome_r0 + 1, dice_r + bounce_r)
            d_bg = (255, 236, 128) if is_trip_now else ((250, 224, 152) if (self.rolling and not self.locked[i]) else (244, 238, 224))
            pip_fg = (206, 26, 42) if val in (1, 4) else (24, 22, 32)
            edge_fg = (172, 152, 122)
            for ri in range(dh):
                for ci, ch in enumerate(art[val][ri]):
                    put(dr + ri, dc + ci, ch, pip_fg if ch == "●" else edge_fg, d_bg, shake=True)
                if use_big:
                    put(dr + ri, dc + dw, "▐", die_side, sh_bg, shake=True)
            if use_big and dr + dh < grid_top - 1:
                for ci in range(1, dw + 1):
                    put(dr + dh, dc + ci, "░", self.c_bg, sh_bg, shake=True)

        # --- 2. FULL 6-ROW IMPERIAL VELVET SIC BO GRID ---
        # CRITICAL FIX: When tile is BOTH selected AND won, show unmistakable WIN+CURSOR gold-emerald glow!
        grid_bot = h - 4
        avail_gh = max(6, grid_bot - grid_top)
        # Decide row heights dynamically across all 6 rows
        if avail_gh >= 24:
            row_heights = (4, 3, 3, 3, 3, 3)
            row_gap = 1
        elif avail_gh >= 19:
            row_heights = (4, 3, 3, 3, 3, 3)
            row_gap = 0
        elif avail_gh >= 18:
            row_heights = (3, 3, 3, 3, 3, 3)
            row_gap = 0
        else:
            row_heights = (2, 1, 1, 1, 1, 1)
            row_gap = 0

        grid_w = inner_w - 2
        gc0 = inner_l + 1
        cur_r_y = grid_top

        for row_i, row_ids in enumerate(GRID_ROWS):
            rh = row_heights[row_i]
            if cur_r_y + rh > grid_bot:
                break
            n_cols = len(row_ids)
            tile_gap = 1 if grid_w >= n_cols * 10 else 0
            tw = (grid_w - tile_gap * (n_cols - 1)) // n_cols
            extra = (grid_w - tile_gap * (n_cols - 1)) - tw * n_cols
            tx = gc0
            for col_i, tid in enumerate(row_ids):
                cw = tw + (1 if col_i < extra else 0)
                sel = (row_i == self.cur_row and col_i == self.cur_col)
                won_z = self.has_rolled and (not self.rolling) and (tid in self.winning_zones)
                user_won = self.has_rolled and (not self.rolling) and (tid in self.won_user_zones)
                amt = self.bets.get(tid, 0)
                slbl, _, pay_s, _, _ = _tile_meta(tid)

                # Priority styling: User Hit > Won+Cursor > Won > Cursor > Staked > Default
                if user_won or (sel and won_z):
                    b_fg = self.c_gold
                    f_bg = _lerp_rgb(self.c_good, self.c_gold, 0.35)
                    t_fg = (18, 16, 12)
                    p_fg = (24, 20, 14)
                elif won_z:
                    b_fg = self.c_good
                    f_bg = _lerp_rgb(self.c_velvet, self.c_good, 0.32)
                    t_fg = (252, 252, 236)
                    p_fg = self.c_gold
                elif sel:
                    b_fg = self.c_gold
                    f_bg = _lerp_rgb(self.c_velvet, self.c_gold, 0.28)
                    t_fg = self.c_gold
                    p_fg = self.c_text
                elif amt > 0:
                    b_fg = self.c_accent2
                    f_bg = _lerp_rgb(self.c_velvet, self.c_accent2, 0.20)
                    t_fg = self.c_gold
                    p_fg = self.c_accent2
                else:
                    b_fg = self.c_border
                    f_bg = self.c_panel
                    t_fg = self.c_text
                    p_fg = self.c_muted

                if rh >= 3:
                    draw_box(cur_r_y, tx, cw, rh, "", b_fg, f_bg)
                    if user_won:
                        l1 = f"★ {slbl} ★"
                    elif sel and won_z:
                        l1 = f"★▶{slbl}◀★"
                    elif sel:
                        l1 = f"▶ {slbl} ◀"
                    elif won_z:
                        l1 = f"★ {slbl} ★"
                    else:
                        l1 = slbl
                    put_str(cur_r_y + 1, tx + 1, l1.center(cw - 2)[: cw - 2], t_fg, f_bg)
                    if rh >= 4:
                        l2 = f"●{amt} CR ({pay_s})" if amt > 0 else (f"{pay_s} · LOSES ON TRIPLE" if tid in ("SMALL", "BIG") and cw >= 24 else f"PAY {pay_s}")
                        put_str(cur_r_y + 2, tx + 1, l2.center(cw - 2)[: cw - 2], p_fg, f_bg)
                    else:
                        # Put payout or chip badge right on bottom frame border!
                        bot_tag = f"●{amt}" if amt > 0 else pay_s
                        if cw >= len(bot_tag) + 4:
                            put_str(cur_r_y + 2, tx + (cw - len(bot_tag)) // 2, bot_tag, self.c_gold if amt > 0 else p_fg, f_bg)
                elif rh == 2:
                    l1 = f"★{slbl}★" if (won_z or user_won) else (f"▶{slbl}◀" if sel else slbl)
                    l2 = f"●{amt}" if amt > 0 else pay_s
                    put_str(cur_r_y, tx, l1.center(cw)[:cw], t_fg, f_bg)
                    put_str(cur_r_y + 1, tx, l2.center(cw)[:cw], p_fg, f_bg)
                else:
                    # 1-row super-compact (80x20)
                    short = tid[1:] if tid.startswith("S") and tid != "SMALL" else slbl.replace("DBL ", "D").replace("DIE ", "#")
                    tok = f"●{short}" if amt > 0 else short
                    if sel:
                        tok = f"[{tok}]"
                    elif won_z:
                        tok = f"★{tok}"
                    put_str(cur_r_y, tx, tok.center(cw)[:cw], t_fg, f_bg)
                tx += cw + tile_gap
            cur_r_y += rh + row_gap

        # Chip Denomination Rack below velvet grid (when room)
        chip_r = min(h - 4, cur_r_y + (1 if h - 4 - cur_r_y >= 2 else 0))
        if cur_r_y <= chip_r < h - 3:
            c_parts = []
            for ci, sz in enumerate(BET_SIZES):
                sel = (ci == self.size_idx)
                c_parts.append((f"[{ci+1}:{sz}]" if sel else f" {ci+1}:{sz} ", sel))
            tot_cl = 6 + sum(len(t) for t, _ in c_parts) + len(c_parts) - 1
            cx = max(inner_l, scx - tot_cl // 2)
            put_str(chip_r, cx, "CHIPS:", self.c_muted)
            cx += 6
            for tok, sel in c_parts:
                put_str(chip_r, cx, tok, (18, 16, 12) if sel else self.c_text,
                        self.c_gold if sel else self.c_panel, max_x=inner_r)
                cx += len(tok) + 1

        # Action / Outcome Banner inside bottom of stage (row h - 3)
        btxt = f" {self.banner} "[:inner_w]
        put_str(h - 3, max(inner_l, scx - len(btxt) // 2), btxt, self.banner_rgb, self.c_panel, max_x=inner_r)

        # --- 3. RIGHT COMMAND HUD & PERSISTENT EVENT LOG ---
        if wide and hud_w >= 26:
            hx = stage_w + 2
            hw = hud_w - 4
            put_str(2, hx, "★ IMPERIAL DRAGON SIC BO ★"[:hw], self.c_gold, self.c_bg2)
            put_str(3, hx, f"PF#{self.commit_short} · ROLLS #{self.rolls_done}"[:hw], self.c_muted, self.c_bg2)
            put_str(4, hx, "─" * hw, self.c_border, self.c_bg2)

            put_str(5, hx, "BANKROLL", self.c_muted, self.c_bg2)
            bs = f"{self.bankroll} CR"
            put_str(6, hx, bs, self.c_gold, self.c_bg2)
            if self.delta_t > 0.0 and self.delta_val != 0:
                sgn = "+" if self.delta_val > 0 else ""
                ds = f" {sgn}{self.delta_val}"
                put_str(6, hx + len(bs) + 1, ds[: max(0, hw - len(bs) - 1)],
                        self.c_good if self.delta_val > 0 else self.c_bad, self.c_bg2)

            put_str(8, hx, f"WAGER : {self._total_wager()} CR ({len(self.bets)} tiles)"[:hw], self.c_accent2, self.c_bg2)
            put_str(9, hx, f"PEAK  : {self.best} CR"[:hw], self.c_text, self.c_bg2)
            put_str(10, hx, f"CHIP  : {BET_SIZES[self.size_idx]} CR  [1-5]"[:hw], self.c_accent, self.c_bg2)

            # Hovered Tile Inspector Card
            put_str(12, hx, "─" * hw, self.c_border, self.c_bg2)
            _, flbl, pay_s, he_s, note = _tile_meta(cur_tid)
            put_str(13, hx, f"TILE  : {flbl}"[:hw], self.c_gold, self.c_bg2)
            put_str(14, hx, f"PAYOUT: {pay_s} · HE {he_s}"[:hw], self.c_accent2, self.c_bg2)
            put_str(15, hx, note[:hw], self.c_warn if "TRIPLE" in note else self.c_muted, self.c_bg2)
            staked_c = self.bets.get(cur_tid, 0)
            put_str(16, hx, f"ON TILE: {staked_c} CR"[:hw], self.c_good if staked_c else self.c_muted, self.c_bg2)

            # Recent 3-Dice Strip
            put_str(18, hx, "─" * hw, self.c_border, self.c_bg2)
            put_str(19, hx, "RECENT SHAKES (S/B/T)", self.c_gold, self.c_bg2)
            if self.history:
                rx = hx
                r_hi = 20
                for (a, b, c), tag in self.history[:8]:
                    tok = f"{a}{b}{c}:{tag}"
                    if rx + len(tok) + 1 > hx + hw:
                        r_hi += 1
                        rx = hx
                        if r_hi > 21:
                            break
                    tbg = (176, 128, 22) if tag == "T" else ((28, 92, 138) if tag == "S" else (148, 32, 46))
                    put_str(r_hi, rx, tok, (252, 248, 240), tbg)
                    rx += len(tok) + 1
            else:
                put_str(20, hx, "(No shakes yet — clean dome)"[:hw], self.c_muted, self.c_bg2)

            # Persistent Event Log
            log_r = 23
            if log_r + 3 < h - 2:
                put_str(log_r, hx, "─" * hw, self.c_border, self.c_bg2)
                put_str(log_r + 1, hx, "DRAGON TABLE LOG", self.c_accent2, self.c_bg2)
                avail_log = max(1, (h - 2) - (log_r + 2))
                for li, (ltxt, lcol) in enumerate(self.log_lines[-avail_log:]):
                    put_str(log_r + 2 + li, hx, ("▸ " + ltxt)[:hw], lcol, self.c_bg2)

        # --- SAFE CELEBRATION PARTICLES (strictly empty cells only — NEVER corrupt text!) ---
        for px, py, _, _, ch, ttl, mttl, rgb0, rgb1 in self.particles:
            pr, pc = int(round(py)), int(round(px))
            if 2 <= pr < h - 3 and 2 <= pc < stage_w - 2 and chars[pr][pc] == " ":
                put(pr, pc, ch, _lerp_rgb(rgb0, rgb1, 1.0 - ttl / max(0.01, mttl)))

        # --- BOTTOM CONTROLS BAR (Row h - 1) ---
        c_act = "Clear" if self.bets else ("Rebet" if self.last_bets else "Clear")
        if w >= 100:
            ctrl = f" [←→↑↓] Плитка · [Enter] +{BET_SIZES[self.size_idx]} CR · [Space] Трясти/Стоп · [1-5] Фишки · [c] {c_act} · [r] Рестарт · [?] "
        else:
            ctrl = f" [←→↑↓]Плитка · [Enter]+{BET_SIZES[self.size_idx]} · [Space]Бросок · [1-5] · [c]{c_act} · [?] "
        put_str(h - 1, max(1, (w - len(ctrl)) // 2), ctrl[: w - 2], self.c_text, self.c_panel)

        # --- HELP & LEGEND OVERLAY ([?]) ---
        if self.show_help:
            mw = min(w - 6, 76)
            mh = min(h - 4, 19)
            mr = max(1, (h - mh) // 2)
            mc = max(2, (w - mw) // 2)
            draw_box(mr, mc, mw, mh, "★ IMPERIAL GOLDEN DRAGON SIC BO — RULES & KEYS [?] ★", self.c_gold, self.c_panel)
            help_rows = (
                ("MACAU 3-DICE PAYOUTS:", self.c_gold),
                ("  SMALL (4-10) & BIG (11-17): Pay 1:1 (HE 2.78%). IMPORTANT: ANY TRIPLE LOSES!", self.c_warn),
                ("  ANY TRIPLE (111..666): Pays 30:1  |  SPECIFIC TRIPLE (e.g. 6-6-6): 180:1!", self.c_gold),
                ("  TOTALS 4..17: 4/17=60:1, 5/16=30:1, 6/15=18:1, 7/14=12:1, 8/13=8:1, 9..12=6:1", self.c_text),
                ("  SPECIFIC DOUBLE (e.g. 5-5): Pays 10:1 if 2+ dice match that face.", self.c_text),
                ("  SINGLE DIE (1..6): Pays 1:1 (1 match), 2:1 (2 matches), 3:1 (3 matches).", self.c_text),
                ("  PROVABLY FAIR: Unbiased HMAC-SHA256 3-dice draw (PF# hash in HUD).", self.c_muted),
                ("CONTROLS:", self.c_accent2),
                ("  [←→↑↓ / WASD] Move 2D cursor across all 6 rows (35 betting tiles!)", self.c_text),
                ("  [Enter / f]   Stack chip on hovered tile (multi-betting supported!)", self.c_text),
                ("  [Space]       Shake Glass Dome (press again while shaking for Quick Stop)", self.c_text),
                ("  [1-5]         Chip size: 25 / 50 / 100 / 250 / 500 CR", self.c_text),
                ("  [c / x]       Clear table (or Rebet previous shake if empty) | [r] Restart", self.c_text),
                ("  Press [?], [Space], or [Esc] to return to the Dragon Table.", self.c_good),
            )
            for idx_h, (htxt, hcol) in enumerate(help_rows):
                if mr + 2 + idx_h < mr + mh - 1:
                    put_str(mr + 2 + idx_h, mc + 2, htxt[: mw - 4], hcol, self.c_panel)

        # --- FAST RLE TRUECOLOR ANSI ENCODER (EXACTLY h ROWS) ---
        if not use_color:
            return ["".join(chars[r]) for r in range(h)]

        cache = self._ansi_cache
        if len(cache) > 4096:
            cache.clear()

        rows = []
        for r in range(h):
            rc = chars[r]
            rf = fgs[r]
            rb = bgs[r]
            out = []
            cur_fg = _SENTINEL
            cur_bg = _SENTINEL
            run_start = 0
            for c in range(w):
                fg = rf[c]
                bg = rb[c]
                if fg != cur_fg or bg != cur_bg:
                    if c > run_start:
                        out.append("".join(rc[run_start:c]))
                    run_start = c
                    key = (fg, bg)
                    esc = cache.get(key)
                    if esc is None:
                        if fg is None:
                            esc = f"\x1b[39;48;2;{bg[0]};{bg[1]};{bg[2]}m"
                        else:
                            esc = f"\x1b[38;2;{fg[0]};{fg[1]};{fg[2]};48;2;{bg[0]};{bg[1]};{bg[2]}m"
                        cache[key] = esc
                    out.append(esc)
                    cur_fg = fg
                    cur_bg = bg
            if w > run_start:
                out.append("".join(rc[run_start:w]))
            out.append("\x1b[0m")
            rows.append("".join(out))
        return rows
